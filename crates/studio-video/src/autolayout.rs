//! Auto layout: the rules that pick a layout from what is happening, with the same armed and
//! override behaviour as the other autopilots. Pure: feed it the inputs each tick and it says
//! when the layout should change; the caller puts the result on air with `Engine::set_layout`.
//!
//! Rules, in order:
//! 1. Content (a video or a deck) is playing: picture-in-picture, content full, cameras in a
//!    corner. When it stops, the layout falls back to the camera rules below.
//! 2. One feed: full screen.
//! 3. Someone is speaking (2 to 9 feeds): speaker plus strip with that person large.
//! 4. Otherwise a gallery grid; more feeds than `gallery_page` rotate through pages.
//!
//! Joining and leaving, content starting and stopping change the layout at once; the speaker
//! changing waits `min_dwell_us` so the picture does not jump on every breath.

use std::collections::BTreeMap;

use studio_core::scene::Corner;
use studio_core::time::Micros;

use crate::layout::{auto_assign, LayoutAnim, LayoutSpec, Preset};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoConfig {
    pub pip_corner: Corner,
    pub pip_fraction: f32,
    pub min_dwell_us: Micros,
    pub speak_threshold: f32,
    pub gallery_page: usize,
    pub page_rotate_us: Micros,
    /// How long a manual layout change keeps the autopilot quiet.
    pub override_us: Micros,
    pub anim: LayoutAnim,
}

impl Default for AutoConfig {
    fn default() -> Self {
        AutoConfig {
            pip_corner: Corner::BottomRight,
            pip_fraction: 0.22,
            min_dwell_us: 3_000_000,
            speak_threshold: 0.4,
            gallery_page: 9,
            page_rotate_us: 8_000_000,
            override_us: 20_000_000,
            anim: LayoutAnim::glide(600),
        }
    }
}

/// What the rules look at.
#[derive(Clone, Debug, Default)]
pub struct AutoInputs {
    pub content: Option<String>,
    pub content_playing: bool,
    pub cameras: Vec<String>,
    /// Remote guests (browser or phone links), in the order they joined.
    pub guests: Vec<String>,
    /// How much each source is speaking, 0..1 (from the voice-activity detection).
    pub levels: BTreeMap<String, f32>,
    pub names: BTreeMap<String, String>,
}

pub struct AutoLayout {
    pub cfg: AutoConfig,
    armed: bool,
    current: Option<(String, BTreeMap<String, String>)>,
    last_change: Option<Micros>,
    quiet_until: Micros,
    page_started: Micros,
}

impl AutoLayout {
    pub fn new(cfg: AutoConfig) -> Self {
        AutoLayout {
            cfg,
            armed: false,
            current: None,
            last_change: None,
            quiet_until: 0,
            page_started: 0,
        }
    }

    pub fn armed(&self) -> bool {
        self.armed
    }

    pub fn arm(&mut self, on: bool) {
        self.armed = on;
        if !on {
            self.current = None;
        }
    }

    /// An operator changed the layout by hand: stay quiet for `override_us`.
    pub fn operator_changed(&mut self, now: Micros) {
        self.quiet_until = now + self.cfg.override_us;
        self.current = None;
    }

    pub fn quiet_until(&self) -> Micros {
        self.quiet_until
    }

    fn decide(&self, now: Micros, i: &AutoInputs) -> Option<LayoutSpec> {
        let feeds: Vec<&str> = i
            .cameras
            .iter()
            .chain(&i.guests)
            .map(String::as_str)
            .collect();
        let cams: Vec<&str> = i.cameras.iter().map(String::as_str).collect();
        let guests: Vec<&str> = i.guests.iter().map(String::as_str).collect();
        let (name, preset, assign) = if i.content_playing && i.content.is_some() {
            let n = feeds.len().min(3);
            if n == 0 {
                let l = Preset::Full {
                    slot: "content".into(),
                }
                .layout("content", 16.0 / 9.0);
                (
                    "content",
                    Preset::Full {
                        slot: "content".into(),
                    },
                    auto_assign(&l, i.content.as_deref(), &[], &[]),
                )
            } else {
                let p = Preset::Pip {
                    corner: self.cfg.pip_corner,
                    fraction: self.cfg.pip_fraction,
                    cams: n,
                };
                let l = p.layout("pip", 16.0 / 9.0);
                (
                    "pip",
                    p,
                    auto_assign(&l, i.content.as_deref(), &cams, &guests),
                )
            }
        } else {
            match feeds.len() {
                0 => return None,
                1 => {
                    let p = Preset::Full {
                        slot: "content".into(),
                    };
                    let a = BTreeMap::from([("content".to_string(), feeds[0].to_string())]);
                    ("full", p, a)
                }
                n => {
                    let speaker = feeds
                        .iter()
                        .copied()
                        .filter(|f| {
                            i.levels.get(*f).copied().unwrap_or(0.0) >= self.cfg.speak_threshold
                        })
                        .max_by(|a, b| i.levels[*a].total_cmp(&i.levels[*b]));
                    match speaker {
                        Some(sp) if n <= 9 => {
                            let mut a = BTreeMap::from([("speaker".to_string(), sp.to_string())]);
                            for (k, f) in feeds.iter().filter(|f| **f != sp).enumerate() {
                                a.insert(format!("strip{}", k + 1), f.to_string());
                            }
                            ("speaker", Preset::SpeakerStrip { strip: n - 1 }, a)
                        }
                        _ => {
                            let page = self.cfg.gallery_page.max(1);
                            let pages = n.div_ceil(page);
                            let idx = if pages > 1 {
                                (((now.saturating_sub(self.page_started))
                                    / self.cfg.page_rotate_us.max(1))
                                    as usize)
                                    % pages
                            } else {
                                0
                            };
                            let slice: Vec<&str> =
                                feeds.iter().copied().skip(idx * page).take(page).collect();
                            let a = slice
                                .iter()
                                .enumerate()
                                .map(|(k, f)| (format!("tile{}", k + 1), f.to_string()))
                                .collect();
                            ("grid", Preset::Grid { n: slice.len() }, a)
                        }
                    }
                }
            }
        };
        let mut spec = LayoutSpec::new(name, preset, &[], self.cfg.anim);
        spec.assign = assign;
        spec.names = i.names.clone();
        Some(spec)
    }

    /// The layout to put on air now, if it should change.
    pub fn tick(&mut self, now: Micros, inputs: &AutoInputs) -> Option<LayoutSpec> {
        if !self.armed || now < self.quiet_until {
            return None;
        }
        let spec = self.decide(now, inputs)?;
        let key = (spec.name.clone(), spec.assign.clone());
        if self.current.as_ref() == Some(&key) {
            return None;
        }
        // Only the speaker moved (same kind, same people): wait out the dwell.
        let same_people = |a: &BTreeMap<String, String>, b: &BTreeMap<String, String>| {
            let mut x: Vec<_> = a.values().collect();
            let mut y: Vec<_> = b.values().collect();
            x.sort();
            y.sort();
            x == y
        };
        if let (Some((cn, ca)), Some(last)) = (&self.current, self.last_change) {
            let speaker_only = (cn == "speaker" || cn == "grid")
                && (spec.name == "speaker" || spec.name == "grid")
                && same_people(ca, &spec.assign);
            if speaker_only && now.saturating_sub(last) < self.cfg.min_dwell_us {
                return None;
            }
        }
        if spec.name == "grid" && self.current.as_ref().is_none_or(|(n, _)| n != "grid") {
            self.page_started = now;
        }
        self.current = Some(key);
        self.last_change = Some(now);
        Some(spec)
    }
}
