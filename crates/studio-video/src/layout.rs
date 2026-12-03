//! Multi-view layouts: presets over named slots (content, cameras, guests), custom layouts with
//! snapping, per-tile style, and animated changes. Everything here is a pure function of the
//! layout events and the time, so the live show and the re-render draw the same tiles.
//!
//! A layout is turned into an ordinary [`Scene`] (one layer per tile) plus per-tile effects, so
//! transitions, keys and the rest of the compositor work on it unchanged.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use studio_core::luma::LumaKey;
use studio_core::scene::{Corner, Crop, Layer, Rect, Scene, Transform};
use studio_core::time::Micros;

/// How a tile looks beyond its picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TileStyle {
    /// Corner radius as a fraction of the canvas height.
    pub radius: f32,
    /// Border width in canvas-height fractions (0 for none).
    pub border: f32,
    pub border_rgba: [u8; 4],
    pub shadow: bool,
    /// Show the person's name on the tile.
    pub label: bool,
    /// The border colour a speaking tile moves towards.
    pub highlight_rgba: [u8; 4],
    pub mirror: bool,
    pub crop: [f32; 4],
    /// Zoom into the picture (1 is the whole picture), centred on `zoom_at`.
    pub zoom: f32,
    pub zoom_at: [f32; 2],
}

impl Default for TileStyle {
    fn default() -> Self {
        TileStyle {
            radius: 0.0,
            border: 0.0,
            border_rgba: [255, 255, 255, 255],
            shadow: false,
            label: false,
            highlight_rgba: [60, 180, 120, 255],
            mirror: false,
            crop: [0.0; 4],
            zoom: 1.0,
            zoom_at: [0.5, 0.5],
        }
    }
}

impl TileStyle {
    /// The look presets use for tiles over content: rounded, thin border, shadow, name label.
    pub fn card() -> Self {
        TileStyle {
            radius: 0.012,
            border: 0.006,
            border_rgba: [255, 255, 255, 230],
            shadow: true,
            label: true,
            ..TileStyle::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    pub rect: Rect,
    #[serde(default)]
    pub style: TileStyle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub name: String,
    pub slots: Vec<Slot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Linear,
    InOut,
    Out,
}

impl Easing {
    pub fn apply(self, p: f32) -> f32 {
        let p = p.clamp(0.0, 1.0);
        match self {
            Easing::Linear => p,
            Easing::InOut => p * p * (3.0 - 2.0 * p),
            Easing::Out => 1.0 - (1.0 - p).powi(3),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LayoutAnim {
    Cut,
    Glide { duration_us: Micros, easing: Easing },
}

impl LayoutAnim {
    pub fn glide(ms: u64) -> Self {
        LayoutAnim::Glide {
            duration_us: ms * 1000,
            easing: Easing::InOut,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Preset {
    /// One tile fills the canvas (slot `content` or `cam1`).
    Full { slot: String },
    /// `content` fills the canvas, `cams` camera tiles sit in a corner in a column or row.
    Pip {
        corner: Corner,
        fraction: f32,
        cams: usize,
    },
    /// Two tiles side by side (slots `left` and `right`).
    SideBySide,
    /// A big `speaker` tile with `strip` small tiles (`strip1`..) below it.
    SpeakerStrip { strip: usize },
    /// `n` equal tiles (`tile1`..`tileN`) arranged automatically.
    Grid { n: usize },
    /// `content` on the left, `n` tiles (`side1`..) stacked in a sidebar.
    ContentSidebar { n: usize },
    /// Slots drawn by the operator.
    Custom { layout: Layout },
}

const MARGIN: f32 = 0.02;
const GAP: f32 = 0.012;

fn slot(name: &str, rect: Rect, style: TileStyle) -> Slot {
    Slot {
        name: name.into(),
        rect,
        style,
    }
}

/// A 16:9 tile of canvas-width fraction `w`, as canvas fractions on a canvas of this aspect.
fn tile_size(w: f32, canvas_aspect: f32) -> (f32, f32) {
    (w, w * canvas_aspect / (16.0 / 9.0))
}

/// Rows and columns for `n` 16:9 tiles that make the tiles as large as possible.
pub fn grid_dims(n: usize, canvas_aspect: f32) -> (usize, usize) {
    let n = n.clamp(1, 16);
    let mut best = (1usize, n, 0.0f32);
    for cols in 1..=n {
        let rows = n.div_ceil(cols);
        let w = (1.0 - 2.0 * MARGIN - GAP * (cols as f32 - 1.0)) / cols as f32;
        let h_avail = (1.0 - 2.0 * MARGIN - GAP * (rows as f32 - 1.0)) / rows as f32;
        let (tw, th) = tile_size(w, canvas_aspect);
        // Scale down to fit the height too.
        let s = (h_avail / th).min(1.0);
        let area = tw * s * th * s;
        if area > best.2 {
            best = (rows, cols, area);
        }
    }
    (best.0, best.1)
}

impl Preset {
    pub fn layout(&self, name: &str, canvas_aspect: f32) -> Layout {
        let card = TileStyle::card();
        let plain = TileStyle::default();
        let mut slots = Vec::new();
        match self {
            Preset::Full { slot: s } => slots.push(slot(s, Rect::FULL, plain)),
            Preset::Pip {
                corner,
                fraction,
                cams,
            } => {
                slots.push(slot("content", Rect::FULL, plain));
                let (w, h) = tile_size(fraction.clamp(0.08, 0.5), canvas_aspect);
                for i in 0..(*cams).clamp(1, 6) {
                    let step = h + GAP;
                    let x = match corner {
                        Corner::TopLeft | Corner::BottomLeft => MARGIN,
                        _ => 1.0 - MARGIN - w,
                    };
                    // Stack away from the corner's vertical edge.
                    let y = match corner {
                        Corner::TopLeft | Corner::TopRight => MARGIN + step * i as f32,
                        _ => 1.0 - MARGIN - h - step * i as f32,
                    };
                    slots.push(slot(&format!("cam{}", i + 1), Rect { x, y, w, h }, card));
                }
            }
            Preset::SideBySide => {
                let w = (1.0 - 2.0 * MARGIN - GAP) / 2.0;
                let (tw, th) = tile_size(w, canvas_aspect);
                let y = (1.0 - th) / 2.0;
                slots.push(slot(
                    "left",
                    Rect {
                        x: MARGIN,
                        y,
                        w: tw,
                        h: th,
                    },
                    card,
                ));
                slots.push(slot(
                    "right",
                    Rect {
                        x: MARGIN + tw + GAP,
                        y,
                        w: tw,
                        h: th,
                    },
                    card,
                ));
            }
            Preset::SpeakerStrip { strip } => {
                let n = (*strip).clamp(1, 8);
                let strip_w = ((1.0 - 2.0 * MARGIN - GAP * (n as f32 - 1.0)) / n as f32).min(0.22);
                let (sw, sh) = tile_size(strip_w, canvas_aspect);
                let main_h = 1.0 - 3.0 * MARGIN - sh;
                let main_w = (main_h * (16.0 / 9.0) / canvas_aspect).min(1.0 - 2.0 * MARGIN);
                slots.push(slot(
                    "speaker",
                    Rect {
                        x: (1.0 - main_w) / 2.0,
                        y: MARGIN,
                        w: main_w,
                        h: main_h,
                    },
                    card,
                ));
                let total = n as f32 * sw + (n as f32 - 1.0) * GAP;
                for i in 0..n {
                    slots.push(slot(
                        &format!("strip{}", i + 1),
                        Rect {
                            x: (1.0 - total) / 2.0 + i as f32 * (sw + GAP),
                            y: 1.0 - MARGIN - sh,
                            w: sw,
                            h: sh,
                        },
                        card,
                    ));
                }
            }
            Preset::Grid { n } => {
                let n = (*n).clamp(1, 16);
                let (rows, cols) = grid_dims(n, canvas_aspect);
                let w = (1.0 - 2.0 * MARGIN - GAP * (cols as f32 - 1.0)) / cols as f32;
                let h_avail = (1.0 - 2.0 * MARGIN - GAP * (rows as f32 - 1.0)) / rows as f32;
                let (mut tw, mut th) = tile_size(w, canvas_aspect);
                if th > h_avail {
                    tw *= h_avail / th;
                    th = h_avail;
                }
                let block_h = rows as f32 * th + (rows as f32 - 1.0) * GAP;
                for i in 0..n {
                    let (r, c) = (i / cols, i % cols);
                    // The last row is centred.
                    let in_row = if r == rows - 1 { n - r * cols } else { cols };
                    let row_w = in_row as f32 * tw + (in_row as f32 - 1.0) * GAP;
                    slots.push(slot(
                        &format!("tile{}", i + 1),
                        Rect {
                            x: (1.0 - row_w) / 2.0 + c as f32 * (tw + GAP),
                            y: (1.0 - block_h) / 2.0 + r as f32 * (th + GAP),
                            w: tw,
                            h: th,
                        },
                        card,
                    ));
                }
            }
            Preset::ContentSidebar { n } => {
                let n = (*n).clamp(1, 8);
                let side_w = 0.2;
                slots.push(slot(
                    "content",
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        w: 1.0 - side_w - MARGIN,
                        h: 1.0,
                    },
                    plain,
                ));
                let (sw, sh) = tile_size(side_w - MARGIN, canvas_aspect);
                let block = n as f32 * sh + (n as f32 - 1.0) * GAP;
                for i in 0..n {
                    slots.push(slot(
                        &format!("side{}", i + 1),
                        Rect {
                            x: 1.0 - MARGIN - sw,
                            y: (1.0 - block) / 2.0 + i as f32 * (sh + GAP),
                            w: sw,
                            h: sh,
                        },
                        card,
                    ));
                }
            }
            Preset::Custom { layout } => return layout.clone(),
        }
        Layout {
            name: name.into(),
            slots,
        }
    }
}

/// Snap a dragged rectangle to a grid (`step`, a fraction of the canvas) and keep it inside the
/// safe area (`safe`, a margin fraction), as the editor does while the operator drags.
pub fn snap(r: Rect, step: f32, safe: f32) -> Rect {
    let s = |v: f32| {
        if step > 0.0 {
            (v / step).round() * step
        } else {
            v
        }
    };
    let (mut x, mut y, mut w, mut h) = (
        s(r.x),
        s(r.y),
        s(r.w).max(step.max(0.02)),
        s(r.h).max(step.max(0.02)),
    );
    w = w.min(1.0 - 2.0 * safe);
    h = h.min(1.0 - 2.0 * safe);
    x = x.clamp(safe, 1.0 - safe - w);
    y = y.clamp(safe, 1.0 - safe - h);
    Rect { x, y, w, h }
}

/// A layout and who is in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutSpec {
    pub name: String,
    pub preset: Preset,
    /// Slot name to source id.
    pub assign: BTreeMap<String, String>,
    /// Source id to the name shown on its tile.
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// Luma keys for sources shown as tiles (a deck with black as transparent).
    #[serde(default)]
    pub luma: BTreeMap<String, LumaKey>,
    pub anim: LayoutAnim,
}

impl LayoutSpec {
    pub fn new(name: &str, preset: Preset, assign: &[(&str, &str)], anim: LayoutAnim) -> Self {
        LayoutSpec {
            name: name.into(),
            preset,
            assign: assign
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            names: BTreeMap::new(),
            luma: BTreeMap::new(),
            anim,
        }
    }

    pub fn layout(&self, canvas_aspect: f32) -> Layout {
        self.preset.layout(&self.name, canvas_aspect)
    }

    /// The slots that have a source, in layout order, with that source.
    pub fn filled(&self, canvas_aspect: f32) -> Vec<(Slot, String)> {
        self.layout(canvas_aspect)
            .slots
            .into_iter()
            .filter_map(|s| self.assign.get(&s.name).map(|src| (s, src.clone())))
            .collect()
    }

    /// Slots no source is assigned to, and sources assigned to a slot the layout does not have.
    pub fn problems(&self, canvas_aspect: f32) -> Vec<String> {
        let layout = self.layout(canvas_aspect);
        let mut out = Vec::new();
        for (slot, src) in &self.assign {
            if !layout.slots.iter().any(|s| &s.name == slot) {
                out.push(format!(
                    "'{src}' is assigned to '{slot}', which this layout does not have"
                ));
            }
        }
        out
    }
}

/// Fill the slots of a layout from lists of feeds, in order: `content` gets the content feed,
/// `cam1..` the cameras, `guest`/`tile`/`strip`/`side`/`speaker`/`left`/`right` slots take what is
/// left (cameras then guests) in slot order. Returns slot -> source.
pub fn auto_assign(
    layout: &Layout,
    content: Option<&str>,
    cameras: &[&str],
    guests: &[&str],
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut pool: Vec<&str> = cameras.iter().chain(guests.iter()).copied().collect();
    for s in &layout.slots {
        if s.name == "content" {
            if let Some(c) = content {
                out.insert(s.name.clone(), c.to_string());
            }
            continue;
        }
        if let Some(n) = s
            .name
            .strip_prefix("cam")
            .and_then(|n| n.parse::<usize>().ok())
        {
            if let Some(c) = cameras.get(n - 1) {
                out.insert(s.name.clone(), c.to_string());
                pool.retain(|p| p != c);
            }
        }
    }
    for s in &layout.slots {
        if out.contains_key(&s.name) || s.name == "content" {
            continue;
        }
        if pool.is_empty() {
            break;
        }
        out.insert(s.name.clone(), pool.remove(0).to_string());
    }
    out
}

/// One tile at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct TileFrame {
    pub source: String,
    pub slot: String,
    pub rect: Rect,
    pub opacity: f32,
    pub style: TileStyle,
    /// 0..1, how much this person is speaking (drives the highlight).
    pub speaking: f32,
    pub label: Option<String>,
    pub luma: Option<LumaKey>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutFrame {
    pub name: String,
    pub tiles: Vec<TileFrame>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LayoutEvent {
    Set {
        at: Micros,
        spec: LayoutSpec,
    },
    Speaking {
        at: Micros,
        levels: BTreeMap<String, f32>,
    },
    /// The layout comes off air (back to the scene).
    Off {
        at: Micros,
    },
}

impl LayoutEvent {
    pub fn at(&self) -> Micros {
        match self {
            LayoutEvent::Set { at, .. }
            | LayoutEvent::Speaking { at, .. }
            | LayoutEvent::Off { at } => *at,
        }
    }
}

/// The layout log: what the layout was and who was speaking, at every moment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LayoutTimeline {
    pub canvas_aspect: f32,
    pub events: Vec<LayoutEvent>,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl LayoutTimeline {
    pub fn new(canvas_aspect: f32) -> Self {
        LayoutTimeline {
            canvas_aspect,
            events: Vec::new(),
        }
    }

    pub fn set(&mut self, at: Micros, spec: LayoutSpec) {
        self.events.push(LayoutEvent::Set { at, spec });
    }

    /// Record speaking levels; nothing is recorded when they did not change.
    pub fn speaking(&mut self, at: Micros, levels: BTreeMap<String, f32>) {
        let last = self.events.iter().rev().find_map(|e| match e {
            LayoutEvent::Speaking { levels, .. } => Some(levels),
            _ => None,
        });
        let same = match last {
            Some(l) => *l == levels,
            None => levels.values().all(|v| *v == 0.0),
        };
        if !same {
            self.events.push(LayoutEvent::Speaking { at, levels });
        }
    }

    pub fn off(&mut self, at: Micros) {
        self.events.push(LayoutEvent::Off { at });
    }

    pub fn is_empty(&self) -> bool {
        !self
            .events
            .iter()
            .any(|e| matches!(e, LayoutEvent::Set { .. }))
    }

    /// The same timeline on a recording's clock (zero at `start`): events before the start
    /// collapse to the state at the start.
    pub fn rebased(&self, start: Micros) -> LayoutTimeline {
        let mut out = LayoutTimeline::new(self.canvas_aspect);
        let mut last_set: Option<&LayoutEvent> = None;
        let mut last_speak: Option<&LayoutEvent> = None;
        for e in &self.events {
            if e.at() <= start {
                match e {
                    LayoutEvent::Set { .. } | LayoutEvent::Off { .. } => last_set = Some(e),
                    LayoutEvent::Speaking { .. } => last_speak = Some(e),
                }
            } else {
                break;
            }
        }
        let shift = |e: &LayoutEvent, at: Micros| match e {
            LayoutEvent::Set { spec, .. } => LayoutEvent::Set {
                at,
                spec: spec.clone(),
            },
            LayoutEvent::Speaking { levels, .. } => LayoutEvent::Speaking {
                at,
                levels: levels.clone(),
            },
            LayoutEvent::Off { .. } => LayoutEvent::Off { at },
        };
        if let Some(e) = last_set {
            // The layout that was already up is up from the first frame, without animating.
            let mut e = shift(e, 0);
            if let LayoutEvent::Set { spec, .. } = &mut e {
                spec.anim = LayoutAnim::Cut;
            }
            out.events.push(e);
        }
        if let Some(e) = last_speak {
            out.events.push(shift(e, 0));
        }
        for e in self.events.iter().filter(|e| e.at() > start) {
            out.events.push(shift(e, e.at() - start));
        }
        out
    }

    fn tiles_of(&self, spec: &LayoutSpec) -> Vec<(Slot, String)> {
        spec.filled(self.canvas_aspect)
    }

    /// The speaking levels in force at `t` (nothing speaking before the first record).
    pub fn speaking_at(&self, t: Micros) -> BTreeMap<String, f32> {
        self.events
            .iter()
            .rev()
            .find_map(|e| match e {
                LayoutEvent::Speaking { at, levels } if *at <= t => Some(levels.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// The tiles at time `t`, or `None` before the first layout.
    pub fn frame_at(&self, t: Micros) -> Option<LayoutFrame> {
        // Set and Off events up to now, in order; the last must be a Set for a layout to be up.
        let changes: Vec<(Micros, Option<&LayoutSpec>)> = self
            .events
            .iter()
            .filter_map(|e| match e {
                LayoutEvent::Set { at, spec } if *at <= t => Some((*at, Some(spec))),
                LayoutEvent::Off { at } if *at <= t => Some((*at, None)),
                _ => None,
            })
            .collect();
        let (at, spec) = {
            let (at, spec) = *changes.last()?;
            (at, spec?)
        };
        let prev = changes.len().checked_sub(2).and_then(|i| changes[i].1);
        let levels = self.events.iter().rev().find_map(|e| match e {
            LayoutEvent::Speaking { at, levels } if *at <= t => Some(levels),
            _ => None,
        });
        let speaking = |src: &str| levels.and_then(|l| l.get(src)).copied().unwrap_or(0.0);
        let p = match spec.anim {
            LayoutAnim::Cut => 1.0,
            LayoutAnim::Glide {
                duration_us,
                easing,
            } => {
                if duration_us == 0 {
                    1.0
                } else {
                    easing.apply((t - at) as f32 / duration_us as f32)
                }
            }
        };
        let done = match spec.anim {
            LayoutAnim::Cut => true,
            LayoutAnim::Glide { duration_us, .. } => t - at >= duration_us,
        };
        let new = self.tiles_of(spec);
        let old = if done {
            vec![]
        } else {
            prev.map(|s| self.tiles_of(s)).unwrap_or_default()
        };
        let mut tiles = Vec::new();
        // Leaving tiles first (under), fading out where they were.
        for (s, src) in &old {
            if !new.iter().any(|(_, n)| n == src) {
                tiles.push(TileFrame {
                    source: src.clone(),
                    slot: s.name.clone(),
                    rect: s.rect,
                    opacity: 1.0 - p,
                    style: s.style,
                    speaking: speaking(src),
                    label: None,
                    luma: spec.luma.get(src).copied(),
                });
            }
        }
        for (s, src) in &new {
            let (rect, opacity) = match old.iter().find(|(_, o)| o == src) {
                Some((os, _)) => (
                    Rect {
                        x: lerp(os.rect.x, s.rect.x, p),
                        y: lerp(os.rect.y, s.rect.y, p),
                        w: lerp(os.rect.w, s.rect.w, p),
                        h: lerp(os.rect.h, s.rect.h, p),
                    },
                    1.0,
                ),
                None if old.is_empty() && prev.is_none() => (s.rect, 1.0),
                None if done => (s.rect, 1.0),
                None => (s.rect, p),
            };
            tiles.push(TileFrame {
                source: src.clone(),
                slot: s.name.clone(),
                rect,
                opacity,
                style: s.style,
                speaking: speaking(src),
                label: s
                    .style
                    .label
                    .then(|| spec.names.get(src).cloned())
                    .flatten(),
                luma: spec.luma.get(src).copied(),
            });
        }
        Some(LayoutFrame {
            name: spec.name.clone(),
            tiles,
        })
    }
}

impl TileFrame {
    /// The crop window for the tile's zoom and crop, as left/top/right/bottom fractions.
    pub fn crop(&self) -> Crop {
        let s = &self.style;
        if s.zoom > 1.0 {
            let half = 0.5 / s.zoom;
            let cx = s.zoom_at[0].clamp(half, 1.0 - half);
            let cy = s.zoom_at[1].clamp(half, 1.0 - half);
            Crop {
                left: cx - half,
                top: cy - half,
                right: 1.0 - (cx + half),
                bottom: 1.0 - (cy + half),
            }
        } else {
            Crop {
                left: s.crop[0],
                top: s.crop[1],
                right: s.crop[2],
                bottom: s.crop[3],
            }
        }
    }
}

impl LayoutFrame {
    /// The layout as a scene of the given id, one layer per tile, bottom first.
    pub fn to_scene(&self, id: &str) -> Scene {
        Scene {
            id: id.into(),
            name: self.name.clone(),
            layers: self
                .tiles
                .iter()
                .map(|t| Layer {
                    source: t.source.clone(),
                    transform: Transform {
                        rect: t.rect,
                        rotation_deg: 0.0,
                        crop: t.crop(),
                        mirror: t.style.mirror,
                    },
                    opacity: t.opacity,
                    visible: t.opacity > 0.0,
                    luma_key: t.luma,
                })
                .collect(),
        }
    }
}
