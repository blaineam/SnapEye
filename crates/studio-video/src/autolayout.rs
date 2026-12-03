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

use studio_core::edit::Origin;
use studio_core::layout::{LayoutMove, LayoutUse};
use studio_core::scene::Corner;
use studio_core::studio::{Studio, StudioError};
use studio_core::time::Micros;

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
    pub anim: LayoutMove,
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
            anim: LayoutMove {
                duration_us: 600_000,
                ..LayoutMove::default()
            },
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

    fn decide(&self, now: Micros, i: &AutoInputs) -> Option<AutoChoice> {
        let feeds: Vec<&str> = i
            .cameras
            .iter()
            .chain(&i.guests)
            .map(String::as_str)
            .collect();
        let cams = |list: &[&str]| -> BTreeMap<String, String> {
            list.iter()
                .enumerate()
                .map(|(k, f)| (format!("cam{}", k + 1), f.to_string()))
                .collect()
        };
        let (layout, slots) = if i.content_playing && i.content.is_some() {
            let content = i.content.clone().unwrap_or_default();
            let n = feeds.len().min(3);
            let mut slots = cams(&feeds[..n]);
            slots.insert("content".into(), content);
            let layout = match n {
                0 => "full-content".to_string(),
                1 => format!("pip-{}", corner_code(self.cfg.pip_corner)),
                n => format!("content-sidebar-{n}"),
            };
            (layout, slots)
        } else {
            match feeds.len() {
                0 => return None,
                1 => ("full-cam1".to_string(), cams(&feeds)),
                n => {
                    let speaker = feeds
                        .iter()
                        .copied()
                        .filter(|f| {
                            i.levels.get(*f).copied().unwrap_or(0.0) >= self.cfg.speak_threshold
                        })
                        .max_by(|a, b| i.levels[*a].total_cmp(&i.levels[*b]));
                    match speaker {
                        // The speaker is cam1 (the big tile); the others follow in the strip.
                        Some(sp) if n <= 4 => {
                            let mut order = vec![sp];
                            order.extend(feeds.iter().copied().filter(|f| *f != sp));
                            (format!("speaker-strip-{n}"), cams(&order))
                        }
                        _ => {
                            let page = self.cfg.gallery_page.clamp(1, 16);
                            let pages = n.div_ceil(page);
                            let idx = if pages > 1 {
                                ((now.saturating_sub(self.page_started)
                                    / self.cfg.page_rotate_us.max(1))
                                    as usize)
                                    % pages
                            } else {
                                0
                            };
                            let slice: Vec<&str> =
                                feeds.iter().copied().skip(idx * page).take(page).collect();
                            (
                                format!("gallery-{}", gallery_size(slice.len())),
                                cams(&slice),
                            )
                        }
                    }
                }
            }
        };
        Some(AutoChoice {
            layout,
            slots,
            mv: self.cfg.anim,
        })
    }

    /// The layout to put on air now, if it should change.
    pub fn tick(&mut self, now: Micros, inputs: &AutoInputs) -> Option<AutoChoice> {
        if !self.armed || now < self.quiet_until {
            return None;
        }
        let choice = self.decide(now, inputs)?;
        let key = (choice.layout.clone(), choice.slots.clone());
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
        let kind = |l: &str| l.starts_with("speaker-strip") || l.starts_with("gallery");
        if let (Some((cl, ca)), Some(last)) = (&self.current, self.last_change) {
            let speaker_only = kind(cl) && kind(&choice.layout) && same_people(ca, &choice.slots);
            if speaker_only && now.saturating_sub(last) < self.cfg.min_dwell_us {
                return None;
            }
        }
        if choice.layout.starts_with("gallery")
            && self
                .current
                .as_ref()
                .is_none_or(|(l, _)| !l.starts_with("gallery"))
        {
            self.page_started = now;
        }
        self.current = Some(key);
        self.last_change = Some(now);
        Some(choice)
    }
}

/// What the rules chose: one of studio-core's layout ids and who fills its slots.
#[derive(Clone, Debug, PartialEq)]
pub struct AutoChoice {
    pub layout: String,
    pub slots: BTreeMap<String, String>,
    pub mv: LayoutMove,
}

fn corner_code(c: Corner) -> &'static str {
    match c {
        Corner::TopLeft => "tl",
        Corner::TopRight => "tr",
        Corner::BottomLeft => "bl",
        Corner::BottomRight => "br",
    }
}

/// The smallest gallery preset (2, 3, 4, 6, 9, 16) that holds `n` tiles.
pub fn gallery_size(n: usize) -> usize {
    [2usize, 3, 4, 6, 9, 16]
        .into_iter()
        .find(|s| *s >= n)
        .unwrap_or(16)
}

/// Put a choice on air for `scene`: a changed cast re-fills the slots (no motion, the tiles
/// change who they show), the same cast moves to the new layout with the choice's motion. The
/// project needs the layouts (`presets::all()`).
pub fn apply(
    studio: &mut Studio,
    now: Micros,
    scene: &str,
    c: &AutoChoice,
) -> Result<(), StudioError> {
    let same_cast = studio
        .project()
        .scene_layouts
        .get(scene)
        .is_some_and(|u| u.slots == c.slots);
    if !same_cast {
        return studio.assign_layout(
            scene,
            LayoutUse {
                layout: c.layout.clone(),
                slots: c.slots.clone(),
            },
        );
    }
    studio.set_layout(now, Some(scene), &c.layout, Some(c.mv), Origin::Auto)
}
