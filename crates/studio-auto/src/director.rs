//! The auto-director: chooses the camera by who is speaking, without whiplash.
//!
//! It runs on the *live* side of a delayed program. At program time `t` it sees the next
//! `block_us` of speech (the look-ahead), decides which shot that block wants, and cuts only when
//! the rules allow it and at a natural pause.
//!
//! Rules, in order:
//! 1. A shot is never shorter than `min_shot_us` (a hard floor; pace only lengthens the target).
//! 2. A camera that was just left is not returned to within `cooldown_us` (the wide shot is
//!    exempt, so there is always somewhere safe to go).
//! 3. When several people talk, or nobody does, the wide shot is wanted.
//! 4. Between equal candidates, the one shown least recently wins.
//! 5. A manual cut always wins, and holds the director off for `override_hold_us`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use studio_core::scene::Id;
use studio_core::time::{secs, Micros};

use crate::activity::{Activity, Lookahead};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Camera {
    /// The scene to cut to for this person.
    pub scene: Id,
    /// Their microphone, as named in [`Activity`].
    pub mic: Id,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DirectorConfig {
    pub cameras: Vec<Camera>,
    /// The wide shot's scene.
    pub wide: Id,
    pub min_shot_us: Micros,
    pub cooldown_us: Micros,
    /// How far ahead the director looks; the program delay must be at least this long.
    pub block_us: Micros,
    /// Speech shorter than this in the block does not count as someone talking.
    pub speech_floor_us: Micros,
    /// One speaker is "dominant" when they have at least this share of all speech in the block.
    pub dominance: f32,
    pub override_hold_us: Micros,
    /// 0 is calm (longer shots), 1 is lively (shots as short as the minimum).
    pub pace: f32,
}

impl DirectorConfig {
    pub fn new(cameras: Vec<Camera>, wide: &str) -> Self {
        DirectorConfig {
            cameras,
            wide: wide.into(),
            min_shot_us: secs(4),
            cooldown_us: secs(8),
            block_us: secs(6),
            speech_floor_us: 400_000,
            dominance: 0.65,
            override_hold_us: secs(15),
            pace: 0.5,
        }
    }

    /// How long a shot is held before the director will consider leaving it. Never below the
    /// minimum: calm doubles it.
    pub fn hold_target_us(&self) -> Micros {
        let p = self.pace.clamp(0.0, 1.0);
        (self.min_shot_us as f64 * (2.0 - p as f64)) as Micros
    }

    pub fn problems(&self) -> Vec<String> {
        let mut out = vec![];
        if self.cameras.is_empty() {
            out.push("no cameras".into());
        }
        if self.min_shot_us == 0 {
            out.push("the minimum shot length is zero".into());
        }
        if self.cooldown_us < self.min_shot_us {
            out.push("the cool-down is shorter than the minimum shot".into());
        }
        if self.cameras.iter().any(|c| c.scene == self.wide) {
            out.push("the wide scene is also a camera".into());
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Speaker,
    /// Several people talking at once.
    Crosstalk,
    /// Nobody talking.
    Silence,
    /// The wanted camera was cooling down.
    Cooldown,
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub at: Micros,
    pub to: Id,
    pub reason: Reason,
}

#[derive(Clone, Debug)]
pub struct Director {
    cfg: DirectorConfig,
    current: Option<Id>,
    shot_start: Micros,
    last_left: BTreeMap<Id, Micros>,
    last_shown: BTreeMap<Id, Micros>,
    override_until: Option<Micros>,
}

impl Director {
    pub fn new(cfg: DirectorConfig) -> Self {
        Director {
            cfg,
            current: None,
            shot_start: 0,
            last_left: BTreeMap::new(),
            last_shown: BTreeMap::new(),
            override_until: None,
        }
    }

    pub fn config(&self) -> &DirectorConfig {
        &self.cfg
    }
    pub fn set_pace(&mut self, pace: f32) {
        self.cfg.pace = pace.clamp(0.0, 1.0);
    }
    pub fn current(&self) -> Option<&Id> {
        self.current.as_ref()
    }
    pub fn overridden(&self, now: Micros) -> bool {
        self.override_until.is_some_and(|u| now < u)
    }

    fn enter(&mut self, t: Micros, scene: &str) {
        if let Some(prev) = self.current.take() {
            self.last_left.insert(prev, t);
        }
        self.current = Some(scene.into());
        self.shot_start = t;
        self.last_shown.insert(scene.into(), t);
    }

    /// Tell the director what is on air when it did not cause it (the first shot, a standby, a
    /// scene the operator picked in a way that should not hold the director off).
    pub fn sync(&mut self, t: Micros, scene: &str) {
        if self.current.as_deref() != Some(scene) {
            self.enter(t, scene);
        }
    }

    /// A human cut. The director leaves things alone for `override_hold_us`, then resumes.
    pub fn manual(&mut self, t: Micros, scene: &str) -> Cut {
        self.sync(t, scene);
        self.override_until = Some(t.saturating_add(self.cfg.override_hold_us));
        Cut {
            at: t,
            to: scene.into(),
            reason: Reason::Manual,
        }
    }

    /// Hand control back to the director now.
    pub fn resume(&mut self) {
        self.override_until = None;
    }

    fn want(&self, t: Micros, look: &Lookahead) -> (Id, Reason) {
        let speech: Vec<(&Camera, Micros)> = self
            .cfg
            .cameras
            .iter()
            .map(|c| (c, look.speech_us.get(&c.mic).copied().unwrap_or(0)))
            .filter(|(_, s)| *s >= self.cfg.speech_floor_us)
            .collect();
        let wide = |r| (self.cfg.wide.clone(), r);
        match speech.len() {
            0 => wide(Reason::Silence),
            1 => self.pick(t, look, &speech),
            _ => {
                let total: Micros = speech.iter().map(|(_, s)| *s).sum();
                let top = speech.iter().map(|(_, s)| *s).max().unwrap_or(0);
                // People taking turns are not crosstalk; talking over each other is.
                let talking_over = look.overlap_us >= self.cfg.speech_floor_us;
                let dominant = (top as f64) >= self.cfg.dominance as f64 * total as f64;
                if talking_over && !dominant {
                    wide(Reason::Crosstalk)
                } else {
                    let strongest: Vec<_> = speech.into_iter().filter(|(_, s)| *s == top).collect();
                    self.pick(t, look, &strongest)
                }
            }
        }
    }

    /// Among candidates that are not cooling down: whoever is talking right now, then the least
    /// recently shown.
    fn pick(&self, t: Micros, look: &Lookahead, cands: &[(&Camera, Micros)]) -> (Id, Reason) {
        let ready = |c: &Camera| {
            self.last_left
                .get(&c.scene)
                .is_none_or(|&l| t.saturating_sub(l) >= self.cfg.cooldown_us)
        };
        let best = cands.iter().filter(|(c, _)| ready(c)).min_by_key(|(c, _)| {
            (
                !look.speaking_now.contains(&c.mic),
                self.last_shown.get(&c.scene).map_or((0, 0), |&s| (1, s)),
            )
        });
        match best {
            Some((c, _)) => (c.scene.clone(), Reason::Speaker),
            None => (self.cfg.wide.clone(), Reason::Cooldown),
        }
    }

    /// Decide at program time `t`. Returns a cut when one should happen now.
    pub fn tick(&mut self, t: Micros, look: &Lookahead) -> Option<Cut> {
        let Some(cur) = self.current.clone() else {
            // Nothing on air yet: start on the wide shot.
            let wide = self.cfg.wide.clone();
            self.enter(t, &wide);
            return Some(Cut {
                at: t,
                to: wide,
                reason: Reason::Silence,
            });
        };
        if self.overridden(t) {
            return None;
        }
        let held = t.saturating_sub(self.shot_start);
        if held < self.cfg.min_shot_us.max(self.cfg.hold_target_us()) {
            return None;
        }
        let (want, reason) = self.want(t, look);
        if want == cur {
            return None;
        }
        // Leave at a pause: the person on air is not talking at this instant, or we are on the
        // wide shot, or the shot has gone on twice as long as intended.
        let on_air_mic = self
            .cfg
            .cameras
            .iter()
            .find(|c| c.scene == cur)
            .map(|c| &c.mic);
        let at_pause = on_air_mic.is_none_or(|m| !look.speaking_now.contains(m));
        if !at_pause && held < self.cfg.hold_target_us().saturating_mul(2) {
            return None;
        }
        self.enter(t, &want);
        Some(Cut {
            at: t,
            to: want,
            reason,
        })
    }
}

/// Replay a recorded timeline through the director and return every cut, for tuning the rules on
/// a past service and for tests. `manual` are `(time, scene)` operator cuts.
pub fn replay(
    cfg: &DirectorConfig,
    activity: &Activity,
    until: Micros,
    step: Micros,
    manual: &[(Micros, &str)],
) -> Vec<Cut> {
    let mut d = Director::new(cfg.clone());
    let mut cuts = Vec::new();
    let mut t = 0;
    while t <= until {
        for (_, scene) in manual
            .iter()
            .filter(|(mt, _)| *mt > t.saturating_sub(step) && *mt <= t)
        {
            cuts.push(d.manual(t, scene));
        }
        if let Some(c) = d.tick(t, &activity.lookahead(t, cfg.block_us)) {
            cuts.push(c);
        }
        t += step.max(1);
    }
    cuts
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::time::ms;

    pub(crate) fn cfg() -> DirectorConfig {
        DirectorConfig::new(
            vec![
                Camera {
                    scene: "cam1".into(),
                    mic: "m1".into(),
                },
                Camera {
                    scene: "cam2".into(),
                    mic: "m2".into(),
                },
                Camera {
                    scene: "cam3".into(),
                    mic: "m3".into(),
                },
            ],
            "wide",
        )
    }

    fn act(spans: &[(&str, u64, u64)]) -> Activity {
        let mut a = Activity::new();
        let mut v: Vec<_> = spans.to_vec();
        v.sort_by_key(|s| s.1);
        for (m, s, e) in v {
            a.set(m, true, secs(s));
            a.set(m, false, secs(e));
        }
        a
    }

    fn cuts(spans: &[(&str, u64, u64)], until: u64) -> Vec<(u64, String, Reason)> {
        replay(&cfg(), &act(spans), secs(until), ms(100), &[])
            .into_iter()
            .map(|c| (c.at / 1_000_000, c.to, c.reason))
            .collect()
    }

    #[test]
    fn starts_wide_then_follows_a_lone_speaker() {
        let c = cuts(&[("m1", 10, 30)], 40);
        assert_eq!(c[0], (0, "wide".into(), Reason::Silence));
        // the first cut to cam1 comes once the look-ahead sees the speech coming
        let to1 = c.iter().find(|c| c.1 == "cam1").unwrap();
        assert!(to1.0 >= 4 && to1.0 <= 10, "{c:?}");
        assert_eq!(to1.2, Reason::Speaker);
    }

    #[test]
    fn goes_wide_when_nobody_talks_for_a_while() {
        let c = cuts(&[("m1", 0, 10)], 40);
        let last = c.last().unwrap();
        assert_eq!((last.1.as_str(), last.2), ("wide", Reason::Silence));
        assert!(last.0 >= 10, "{c:?}");
    }

    #[test]
    fn crosstalk_is_wide() {
        let c = cuts(&[("m1", 0, 60), ("m2", 12, 60)], 40);
        assert!(c.iter().any(|c| c.2 == Reason::Crosstalk), "{c:?}");
        assert_eq!(c.last().unwrap().1, "wide");
    }

    #[test]
    fn a_dominant_speaker_beats_a_brief_interjection() {
        let c = cuts(&[("m1", 0, 60), ("m2", 10, 11)], 40);
        assert!(c.iter().all(|c| c.1 != "cam2"), "{c:?}");
    }

    #[test]
    fn never_ping_pongs_faster_than_the_minimum() {
        // two people trading short lines every 2 seconds
        let spans: Vec<(&str, u64, u64)> = (0..30)
            .map(|i| (if i % 2 == 0 { "m1" } else { "m2" }, i * 2, i * 2 + 2))
            .collect();
        let c = cuts(&spans, 60);
        for w in c.windows(2) {
            assert!(w[1].0 - w[0].0 >= 4, "{c:?}");
        }
    }

    #[test]
    fn a_camera_that_was_just_left_cools_down() {
        let d_cfg = cfg();
        let a = act(&[("m1", 0, 12), ("m2", 12, 16), ("m1", 16, 40)]);
        let cuts = replay(&d_cfg, &a, secs(40), ms(100), &[]);
        let mut left: BTreeMap<&str, u64> = BTreeMap::new();
        let mut cur: Option<&str> = None;
        for c in &cuts {
            if c.to != "wide" {
                if let Some(l) = left.get(c.to.as_str()) {
                    assert!(c.at - l >= d_cfg.cooldown_us, "{cuts:?}");
                }
            }
            if let Some(p) = cur {
                left.insert(p, c.at);
            }
            cur = Some(c.to.as_str());
        }
    }

    #[test]
    fn a_cooling_camera_falls_back_to_wide_with_a_reason() {
        let mut d = Director::new(cfg());
        d.sync(0, "cam1");
        d.sync(secs(5), "cam2"); // left cam1 at 5 s
        let a = act(&[("m1", 0, 60)]);
        let cut = d.tick(secs(12), &a.lookahead(secs(12), secs(6)));
        assert_eq!(
            cut,
            Some(Cut {
                at: secs(12),
                to: "wide".into(),
                reason: Reason::Cooldown
            })
        );
    }

    #[test]
    fn least_recently_shown_wins_ties() {
        let mut d = Director::new(cfg());
        d.sync(0, "cam1");
        d.sync(secs(20), "cam2");
        d.sync(secs(40), "wide");
        // m1 and m2 speak equally alone? Make a tie between cam1 and cam3 (never shown)
        let a = act(&[("m1", 60, 70), ("m3", 60, 70)]);
        let look = a.lookahead(secs(60), secs(6));
        // equal speech: two candidates, neither dominant => crosstalk wide. Use dominance 0.5.
        let mut c = cfg();
        c.dominance = 0.5;
        let mut d2 = Director::new(c);
        d2.sync(0, "cam1");
        d2.sync(secs(20), "wide");
        let cut = d2.tick(secs(60), &look).unwrap();
        assert_eq!(cut.to, "cam3", "cam3 was never shown, cam1 was");
        let _ = d;
    }

    #[test]
    fn manual_cut_holds_the_director_off_then_it_resumes() {
        let mut d = Director::new(cfg());
        d.sync(0, "wide");
        let a = act(&[("m2", 0, 100)]);
        let m = d.manual(secs(20), "cam3");
        assert_eq!(m.reason, Reason::Manual);
        for t in (21..35).map(secs) {
            assert!(
                d.tick(t, &a.lookahead(t, secs(6))).is_none(),
                "held off at {t}"
            );
        }
        assert!(!d.overridden(secs(35)));
        assert_eq!(
            d.tick(secs(36), &a.lookahead(secs(36), secs(6)))
                .unwrap()
                .to,
            "cam2"
        );
    }

    #[test]
    fn resume_ends_the_override_early_but_not_the_minimum_shot() {
        let mut d = Director::new(cfg());
        d.sync(0, "wide");
        let a = act(&[("m2", 0, 100)]);
        d.manual(secs(20), "cam3");
        d.resume();
        assert!(
            d.tick(secs(21), &a.lookahead(secs(21), secs(6))).is_none(),
            "min shot still applies"
        );
        assert!(d.tick(secs(30), &a.lookahead(secs(30), secs(6))).is_some());
    }

    #[test]
    fn pace_lengthens_shots_but_never_below_the_minimum() {
        let mut c = cfg();
        c.pace = 1.0;
        assert_eq!(c.hold_target_us(), c.min_shot_us);
        c.pace = 0.0;
        assert_eq!(c.hold_target_us(), 2 * c.min_shot_us);
        c.pace = 5.0;
        assert_eq!(c.hold_target_us(), c.min_shot_us);
    }

    #[test]
    fn waits_for_a_pause_but_not_forever() {
        // cam1's speaker talks for 60 s while cam2's speaker talks over them more loudly
        let mut c = cfg();
        c.dominance = 0.4;
        let mut d = Director::new(c);
        d.sync(0, "cam1");
        let a = act(&[("m1", 0, 60), ("m2", 0, 60)]);
        // wide is wanted (crosstalk) but m1 is mid-sentence: no cut until twice the target
        assert!(d.tick(secs(9), &a.lookahead(secs(9), secs(6))).is_none());
        assert!(d.tick(secs(16), &a.lookahead(secs(16), secs(6))).is_some());
    }

    #[test]
    fn config_problems() {
        assert!(cfg().problems().is_empty());
        let mut c = cfg();
        c.cooldown_us = 1;
        c.cameras[0].scene = "wide".into();
        assert_eq!(c.problems().len(), 2);
        assert!(DirectorConfig::new(vec![], "w")
            .problems()
            .iter()
            .any(|p| p.contains("no cameras")));
    }
}
