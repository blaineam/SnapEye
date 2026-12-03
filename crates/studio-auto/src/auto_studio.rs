//! The studio with its automatic parts attached: microphone levels feed voice-activity detectors,
//! which feed the director; spoken phrases feed the standby state machine. It is still driven
//! through the same state/press [`Surface`] as the plain studio, with a few more controls.
//!
//! Timing: microphone levels are stamped with the *live* clock, which runs `delay_us` ahead of the
//! program (the program is deliberately delayed). The director reads the live record at program
//! time, so it sees `delay_us` of the future; `delay_us` must be at least the director's block.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use studio_core::edit::Origin;
use studio_core::scene::Id;
use studio_core::studio::{Studio, StudioError};
use studio_core::time::Micros;
use studio_core::ui::{Control, OptionView, PressError, StateView, Surface};

use crate::activity::Activity;
use crate::director::{Director, DirectorConfig};
use crate::keyword::{Grammar, Hypothesis, VoiceAction};
use crate::layout_auto::{AutoLayout, LayoutInputs, LayoutRules};
use crate::vad::{Vad, VadConfig};
use crate::voice::{Effect, Phase, VoiceControl};

/// The automatic parts without the studio they drive: voice-activity detectors, the director and
/// the spoken-command state machine. Every call that acts takes the [`Studio`] to act on, so the
/// same autopilot can drive a studio owned by something else (the video engine, a shared lock).
pub struct Autopilot {
    director: Director,
    activity: Activity,
    vads: BTreeMap<Id, Vad>,
    vad_cfg: VadConfig,
    voice: VoiceControl,
    auto: bool,
    delay_us: Micros,
    note: String,
    layout: AutoLayout,
    layout_inputs: LayoutInputs,
    slot_for_mic: BTreeMap<Id, Id>,
    last_now: Micros,
}

impl Autopilot {
    pub fn new(director: DirectorConfig, grammar: Grammar, delay_us: Micros) -> Self {
        Autopilot {
            director: Director::new(director),
            activity: Activity::new(),
            vads: BTreeMap::new(),
            vad_cfg: VadConfig::default(),
            voice: VoiceControl::new(grammar),
            auto: false,
            delay_us,
            note: String::new(),
            layout: AutoLayout::default(),
            layout_inputs: LayoutInputs::default(),
            slot_for_mic: BTreeMap::new(),
            last_now: 0,
        }
    }

    /// Turn automatic layouts on by giving them rules (they start disarmed).
    pub fn set_layout_rules(&mut self, rules: Option<LayoutRules>) {
        self.layout.set_rules(rules);
    }

    /// What the host knows now: is content playing, how many feeds there are.
    pub fn set_layout_inputs(&mut self, inputs: LayoutInputs) {
        self.layout_inputs = inputs;
    }

    /// Which layout slot each microphone's person appears in, so the speaking highlight follows
    /// the voice-activity detectors (at program time, matching what viewers see).
    pub fn set_speaker_slots(&mut self, map: BTreeMap<Id, Id>) {
        self.slot_for_mic = map;
    }

    pub fn auto_layout(&self) -> &AutoLayout {
        &self.layout
    }

    pub fn director(&self) -> &Director {
        &self.director
    }
    pub fn voice(&self) -> &VoiceControl {
        &self.voice
    }
    pub fn auto(&self) -> bool {
        self.auto
    }
    pub fn set_auto(&mut self, on: bool) {
        self.auto = on;
    }

    /// Things that will not work as configured.
    pub fn warnings(&self) -> Vec<String> {
        let mut w = self.director.config().problems();
        if self.delay_us < self.director.config().block_us {
            w.push("the program delay is shorter than the director's look-ahead".into());
        }
        w.extend(self.voice.grammar().problems());
        w
    }

    /// A microphone level in dBFS at live time `live_now`.
    pub fn mic_level(&mut self, live_now: Micros, mic: &str, level_db: f32) {
        let vad = self
            .vads
            .entry(mic.into())
            .or_insert_with(|| Vad::new(self.vad_cfg));
        if let Some(c) = vad.update(live_now, level_db) {
            self.activity.set(mic, c.speaking, c.at);
        }
    }

    /// Text from the speech recogniser.
    pub fn hear(&mut self, studio: &mut Studio, now: Micros, h: &Hypothesis) {
        let e = self.voice.hear(now, h);
        self.apply(studio, now, e);
    }

    fn apply(&mut self, studio: &mut Studio, now: Micros, effects: Vec<Effect>) {
        for e in effects {
            match e {
                Effect::Confirm { action, .. } => {
                    self.note = match action {
                        VoiceAction::Standby => "Going to standby (press Cancel to stop it)".into(),
                        _ => "Resuming (press Cancel to stop it)".into(),
                    }
                }
                Effect::Cancelled => self.note = "Cancelled".into(),
                Effect::Execute(VoiceAction::Standby) => {
                    self.note.clear();
                    if let Err(err) = studio.standby(now, Origin::Voice) {
                        self.note = err.to_string();
                        self.voice.set_phase(Phase::Live);
                    }
                }
                Effect::Execute(VoiceAction::Resume) => {
                    self.note.clear();
                    match studio.resume(now, Origin::Voice) {
                        Ok(()) => {
                            if let Some(p) = studio.program().cloned() {
                                self.director.sync(now, &p);
                            }
                        }
                        Err(err) => {
                            self.note = err.to_string();
                            self.voice.set_phase(Phase::Standby);
                        }
                    }
                }
                Effect::Execute(_) => {}
            }
        }
    }

    /// Advance the program clock: timers, spoken commands that came due, and the director.
    pub fn tick(&mut self, studio: &mut Studio, now: Micros) -> Result<(), StudioError> {
        self.last_now = now;
        studio.tick(now)?;
        let e = self.voice.tick(now);
        self.apply(studio, now, e);
        // Anything that put a scene on air other than the director is the operator's will.
        let program = studio.program().cloned();
        if let Some(p) = &program {
            if self.director.current() != Some(p) {
                if studio.on_standby() || self.director.current().is_none() {
                    self.director.sync(now, p);
                } else {
                    self.director.manual(now, p);
                }
            }
        }
        for (mic, slot) in &self.slot_for_mic {
            studio.set_speaking(now, slot, self.activity.speaking_at(mic, now));
        }
        if !studio.on_standby() {
            if let Some(p) = studio.program().cloned() {
                let cur_layout = studio.current_layout(&p).cloned();
                let cur_slots = studio
                    .project()
                    .scene_layouts
                    .get(&p)
                    .map(|u| u.slots.clone());
                let cur = cur_layout.as_ref().zip(cur_slots.as_ref());
                if let Some(want) = self.layout.tick(now, &self.layout_inputs, cur) {
                    // A scene or layout that cannot take it is skipped, not an error for the show.
                    let _ = studio.set_layout_slots(
                        now,
                        &p,
                        &want.layout,
                        want.slots,
                        None,
                        Origin::Auto,
                    );
                }
            }
        }
        if self.auto && !studio.on_standby() {
            let look = self
                .activity
                .lookahead(now, self.director.config().block_us);
            if let Some(cut) = self.director.tick(now, &look) {
                studio.switch(now, &cut.to, None, Origin::Auto)?;
            }
        }
        Ok(())
    }

    /// Add the automatic controls to a state read from the studio (and the mixer, if merged).
    pub fn decorate(&self, s: &mut StateView, studio: &Studio) {
        s.controls
            .push(Control::new("auto", "Auto-director").active(self.auto));
        s.controls.push(
            Control::new("auto_resume", "Resume auto")
                .disabled(!self.auto || studio.program().is_none()),
        );
        s.controls
            .push(Control::new("voice_cancel", "Cancel").disabled(self.voice.pending().is_none()));
        s.options.push(OptionView::range(
            "pace",
            "Pace (calm to lively)",
            (self.director.config().pace * 100.0) as f64,
            0.0,
            100.0,
        ));
        if !self.note.is_empty() {
            s.status = self.note.clone();
        }
        if let Some(p) = s.preview.as_mut().and_then(Value::as_object_mut) {
            p.insert(
                "auto".into(),
                json!({"on": self.auto, "current": self.director.current()}),
            );
            p.insert("auto_layout".into(), json!({"armed": self.layout.armed(), "overridden": self.layout.overridden(self.last_now)}));
            p.insert("voice".into(), json!({"standby": self.voice.phase() == Phase::Standby, "pending": self.voice.pending().is_some()}));
        }
    }

    /// A press: the automatic controls here, anything else forwarded to the studio, with a
    /// change of program by the operator noted so the director holds off.
    pub fn press(
        &mut self,
        studio: &mut Studio,
        now: Micros,
        id: &str,
        arg: Option<&Value>,
    ) -> Result<(), PressError> {
        match id {
            "auto" => {
                self.auto = !self.auto;
                Ok(())
            }
            "auto_layout" => {
                if self.layout.rules().is_none() {
                    return Err(PressError::Refused(
                        "no automatic layout rules are set up".into(),
                    ));
                }
                self.layout.set_armed(!self.layout.armed());
                Ok(())
            }
            "auto_layout_resume" => {
                self.layout.resume();
                Ok(())
            }
            "auto_resume" => {
                self.director.resume();
                Ok(())
            }
            "voice_cancel" => {
                let e = self.voice.cancel();
                self.apply(studio, now, e);
                Ok(())
            }
            _ => {
                self.note.clear();
                self.last_now = now;
                if id.starts_with("layout:") {
                    self.layout.manual(now);
                }
                let before = studio.program().cloned();
                let standby_before = studio.on_standby();
                studio.press(now, id, arg)?;
                if studio.on_standby() != standby_before {
                    self.voice.set_phase(if studio.on_standby() {
                        Phase::Standby
                    } else {
                        Phase::Live
                    });
                }
                let after = studio.program().cloned();
                if after != before {
                    if let Some(p) = after {
                        if studio.on_standby() || standby_before {
                            self.director.sync(now, &p);
                        } else {
                            self.director.manual(now, &p);
                        }
                    }
                }
                Ok(())
            }
        }
    }

    pub fn set_option(
        &mut self,
        studio: &mut Studio,
        now: Micros,
        id: &str,
        value: &Value,
    ) -> Result<(), PressError> {
        if id == "pace" {
            let v = value
                .as_f64()
                .filter(|v| (0.0..=100.0).contains(v))
                .ok_or_else(|| PressError::Refused("pace is 0 to 100".into()))?;
            self.director.set_pace(v as f32 / 100.0);
            return Ok(());
        }
        studio.set_option(now, id, value)
    }
}

/// A studio with its automatic parts attached, owning both. Use [`Autopilot`] directly when the
/// studio is owned elsewhere (the video engine owns the one it renders).
pub struct AutoStudio {
    studio: Studio,
    pilot: Autopilot,
}

impl AutoStudio {
    pub fn new(
        studio: Studio,
        director: DirectorConfig,
        grammar: Grammar,
        delay_us: Micros,
    ) -> Self {
        AutoStudio {
            studio,
            pilot: Autopilot::new(director, grammar, delay_us),
        }
    }

    pub fn studio(&self) -> &Studio {
        &self.studio
    }
    pub fn studio_mut(&mut self) -> &mut Studio {
        &mut self.studio
    }
    pub fn pilot(&self) -> &Autopilot {
        &self.pilot
    }
    pub fn director(&self) -> &Director {
        self.pilot.director()
    }
    pub fn voice(&self) -> &VoiceControl {
        self.pilot.voice()
    }
    pub fn auto(&self) -> bool {
        self.pilot.auto()
    }
    pub fn set_auto(&mut self, on: bool) {
        self.pilot.set_auto(on);
    }
    pub fn warnings(&self) -> Vec<String> {
        self.pilot.warnings()
    }
    pub fn mic_level(&mut self, live_now: Micros, mic: &str, level_db: f32) {
        self.pilot.mic_level(live_now, mic, level_db);
    }
    pub fn hear(&mut self, now: Micros, h: &Hypothesis) {
        self.pilot.hear(&mut self.studio, now, h);
    }
    pub fn tick(&mut self, now: Micros) -> Result<(), StudioError> {
        self.pilot.tick(&mut self.studio, now)
    }
}

impl Surface for AutoStudio {
    fn state(&self) -> StateView {
        let mut s = self.studio.state();
        self.pilot.decorate(&mut s, &self.studio);
        s
    }
    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        self.pilot.press(&mut self.studio, now, id, arg)
    }
    fn set_option(&mut self, now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        self.pilot.set_option(&mut self.studio, now, id, value)
    }
}

/// The automatic parts and the studio they drive, both living inside an engine that something
/// else owns (the video engine owns the studio it renders; the app keeps the engine behind a
/// lock). `split` and `view` say where the autopilot and the studio are inside it.
pub struct PilotSurface<T> {
    inner: std::sync::Arc<std::sync::Mutex<T>>,
    view: fn(&T) -> (&Autopilot, &Studio),
    split: fn(&mut T) -> (&mut Autopilot, &mut Studio),
}

impl<T> PilotSurface<T> {
    pub fn new(
        inner: std::sync::Arc<std::sync::Mutex<T>>,
        view: fn(&T) -> (&Autopilot, &Studio),
        split: fn(&mut T) -> (&mut Autopilot, &mut Studio),
    ) -> Self {
        PilotSurface { inner, view, split }
    }
}

impl<T> Surface for PilotSurface<T> {
    fn state(&self) -> StateView {
        let Ok(g) = self.inner.lock() else {
            return StateView {
                status: "The engine stopped".into(),
                ..Default::default()
            };
        };
        let (pilot, studio) = (self.view)(&g);
        let mut s = studio.state();
        pilot.decorate(&mut s, studio);
        s
    }
    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| PressError::Refused("The engine stopped".into()))?;
        let (pilot, studio) = (self.split)(&mut g);
        pilot.press(studio, now, id, arg)
    }
    fn set_option(&mut self, now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| PressError::Refused("The engine stopped".into()))?;
        let (pilot, studio) = (self.split)(&mut g);
        pilot.set_option(studio, now, id, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::Camera;
    use serde_json::json;
    use studio_core::project::Project;
    use studio_core::scene::{Layer, Scene, Source, SourceKind};
    use studio_core::time::secs;
    use studio_core::ui::dispatch;

    fn rig() -> AutoStudio {
        let mut p = Project::new("Rig");
        for (id, scene) in [
            ("c1", "cam1"),
            ("c2", "cam2"),
            ("cw", "wide"),
            ("cs", "standby"),
        ] {
            p.sources.push(Source {
                id: id.into(),
                name: id.into(),
                kind: SourceKind::Camera { device: id.into() },
            });
            p.scenes.push(Scene {
                id: scene.into(),
                name: scene.into(),
                layers: vec![Layer::full(id)],
            });
        }
        let cams = vec![
            Camera {
                scene: "cam1".into(),
                mic: "m1".into(),
            },
            Camera {
                scene: "cam2".into(),
                mic: "m2".into(),
            },
        ];
        AutoStudio::new(
            Studio::new(p),
            DirectorConfig::new(cams, "wide"),
            Grammar::default(),
            secs(8),
        )
    }

    /// Speech at a mic for [from, to) seconds, fed at 100 ms steps on the live clock.
    fn speak(a: &mut AutoStudio, mic: &str, from: u64, to: u64) {
        let mut ms = from * 1000;
        while ms < to * 1000 {
            a.mic_level(ms * 1000, mic, -20.0);
            ms += 100;
        }
        // trailing silence so the detector closes the stretch
        for k in 0..12 {
            a.mic_level((to * 1000 + k * 100) * 1000, mic, -80.0);
        }
    }

    fn run_to(a: &mut AutoStudio, from: u64, to: u64) {
        for ms in (from * 10..=to * 10).map(|x| x * 100) {
            a.tick(ms * 1000).unwrap();
        }
    }

    #[test]
    fn warnings_cover_delay_and_config() {
        assert!(rig().warnings().is_empty());
        let mut a = rig();
        a.pilot.delay_us = secs(1);
        assert_eq!(a.warnings().len(), 1);
    }

    #[test]
    fn the_director_cuts_the_studio_and_the_edit_list_records_who_decided() {
        let mut a = rig();
        a.press(0, "record", None).unwrap();
        a.set_auto(true);
        speak(&mut a, "m1", 0, 30);
        run_to(&mut a, 0, 20);
        assert_eq!(a.studio().program().map(String::as_str), Some("cam1"));
        let l = a.studio().edit_list().unwrap();
        assert!(
            l.events
                .iter()
                .any(|e| e.scene == "cam1" && e.origin == Origin::Auto),
            "{:?}",
            l.events
        );
        assert_eq!(
            l.events[0].scene, "wide",
            "the director opens on the wide shot"
        );
    }

    #[test]
    fn a_manual_press_holds_the_director_off() {
        let mut a = rig();
        a.set_auto(true);
        speak(&mut a, "m1", 0, 60);
        run_to(&mut a, 0, 10);
        assert_eq!(a.studio().program().map(String::as_str), Some("cam1"));
        a.press(secs(10), "preview:cam2", None).unwrap();
        a.press(secs(10), "take", None).unwrap();
        run_to(&mut a, 10, 20);
        assert_eq!(
            a.studio().program().map(String::as_str),
            Some("cam2"),
            "held for the override time"
        );
        a.press(secs(20), "auto_resume", None).unwrap();
        run_to(&mut a, 20, 40);
        assert_eq!(a.studio().program().map(String::as_str), Some("cam1"));
    }

    #[test]
    fn spoken_standby_goes_through_the_cancel_window_and_back() {
        let mut a = rig();
        a.set_auto(true);
        a.studio_mut()
            .switch(0, "cam1", None, Origin::Manual)
            .unwrap();
        let h = |t: &str, at| Hypothesis {
            text: t.into(),
            confidence: 0.9,
            at,
        };
        a.hear(secs(10), &h("studio cut the feed", secs(10)));
        assert!(a.state().status.contains("Cancel"));
        a.tick(secs(11)).unwrap();
        assert_eq!(
            a.studio().program().map(String::as_str),
            Some("cam1"),
            "still waiting"
        );
        a.tick(secs(13)).unwrap();
        assert!(a.studio().on_standby());
        assert_eq!(a.studio().program().map(String::as_str), Some("standby"));
        speak(&mut a, "m2", 14, 40);
        run_to(&mut a, 14, 30);
        assert_eq!(
            a.studio().program().map(String::as_str),
            Some("standby"),
            "no auto cuts on standby"
        );
        a.hear(secs(30), &h("studio we're back", secs(30)));
        a.tick(secs(33)).unwrap();
        assert_eq!(a.studio().program().map(String::as_str), Some("cam1"));
        assert!(!a.studio().on_standby());
    }

    #[test]
    fn auto_layout_follows_content_and_a_manual_layout_holds_it_off() {
        use studio_core::layout::LayoutUse;
        let mut a = rig();
        let mut p = a.studio().project().clone();
        let slots = [("content", "c1"), ("cam1", "c2")]
            .iter()
            .map(|(x, y)| (x.to_string(), y.to_string()))
            .collect();
        p.scene_layouts.insert(
            "cam1".into(),
            LayoutUse {
                layout: "full-content".into(),
                slots,
            },
        );
        a.studio = Studio::new(p);
        a.studio_mut()
            .switch(0, "cam1", None, Origin::Manual)
            .unwrap();
        // not set up: the control refuses, with a reason
        assert!(a.press(0, "auto_layout", None).is_err());
        a.pilot.set_layout_rules(Some(LayoutRules {
            playing_layout: "pip-br".into(),
            idle_layout: "full-content".into(),
            gallery_when_idle: false,
            ..LayoutRules::default()
        }));
        a.press(0, "auto_layout", None).unwrap();
        a.pilot.set_layout_inputs(LayoutInputs {
            content_playing: true,
            feeds: vec!["c2".into()],
            ..Default::default()
        });
        a.tick(secs(5)).unwrap();
        assert_eq!(
            a.studio().current_layout("cam1").map(String::as_str),
            Some("pip-br")
        );
        // the operator picks another layout: automatic changes wait
        a.press(secs(6), "layout:side-by-side", None).unwrap();
        a.pilot.set_layout_inputs(LayoutInputs {
            content_playing: false,
            feeds: vec!["c2".into()],
            ..Default::default()
        });
        a.tick(secs(10)).unwrap();
        assert_eq!(
            a.studio().current_layout("cam1").map(String::as_str),
            Some("side-by-side")
        );
        assert_eq!(
            a.state().preview.unwrap()["auto_layout"]["overridden"],
            true
        );
        a.press(secs(11), "auto_layout_resume", None).unwrap();
        a.tick(secs(20)).unwrap();
        assert_eq!(
            a.studio().current_layout("cam1").map(String::as_str),
            Some("full-content")
        );
    }

    #[test]
    fn microphones_drive_the_speaking_highlight_at_program_time() {
        let mut a = rig();
        a.pilot
            .set_speaker_slots([("m1".to_string(), "cam1".to_string())].into());
        a.studio_mut().start_recording(0).unwrap();
        speak(&mut a, "m1", 2, 5);
        a.tick(secs(1)).unwrap();
        a.tick(secs(3)).unwrap();
        a.tick(secs(8)).unwrap();
        let (l, _) = a.studio_mut().stop_recording(secs(9)).unwrap();
        assert_eq!(
            l.speaking_events
                .iter()
                .map(|e| (e.slot.as_str(), e.speaking))
                .collect::<Vec<_>>(),
            [("cam1", true), ("cam1", false)]
        );
    }

    #[test]
    fn cancelling_by_button_stops_the_standby() {
        let mut a = rig();
        a.studio_mut()
            .switch(0, "cam1", None, Origin::Manual)
            .unwrap();
        a.hear(
            0,
            &Hypothesis {
                text: "studio cut the feed".into(),
                confidence: 0.9,
                at: 0,
            },
        );
        assert!(
            !a.state()
                .controls
                .iter()
                .find(|c| c.id == "voice_cancel")
                .unwrap()
                .disabled
        );
        a.press(secs(1), "voice_cancel", None).unwrap();
        a.tick(secs(10)).unwrap();
        assert!(!a.studio().on_standby());
    }

    #[test]
    fn standby_without_a_standby_scene_says_so_and_stays_live() {
        let a = rig();
        // rebuild without a standby scene
        let mut p = a.studio().project().clone();
        p.scenes.retain(|s| s.id != "standby");
        let mut b = AutoStudio::new(
            Studio::new(p),
            a.director().config().clone(),
            Grammar::default(),
            secs(8),
        );
        b.studio_mut()
            .switch(0, "cam1", None, Origin::Manual)
            .unwrap();
        b.hear(
            0,
            &Hypothesis {
                text: "studio cut the feed".into(),
                confidence: 0.9,
                at: 0,
            },
        );
        b.tick(secs(5)).unwrap();
        assert!(!b.studio().on_standby());
        assert!(b.state().status.contains("standby"));
        assert_eq!(b.voice().phase(), Phase::Live);
    }

    #[test]
    fn extra_controls_and_the_pace_option_over_the_wire() {
        let mut a = rig();
        let r = dispatch(&mut a, 0, &json!({"op": "press", "id": "auto"}));
        assert_eq!(r["state"]["preview"]["auto"]["on"], true);
        assert!(r["state"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "voice_cancel"));
        assert_eq!(
            dispatch(
                &mut a,
                0,
                &json!({"op": "set_option", "id": "pace", "value": 80})
            )["ok"],
            true
        );
        assert_eq!(a.director().config().pace, 0.8);
        assert_eq!(
            dispatch(
                &mut a,
                0,
                &json!({"op": "set_option", "id": "pace", "value": 800})
            )["ok"],
            false
        );
        assert_eq!(
            dispatch(
                &mut a,
                0,
                &json!({"op": "set_option", "id": "transition", "value": "cut"})
            )["ok"],
            true
        );
    }
}
