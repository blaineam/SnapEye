//! Multi-view layouts: picture-in-picture, side by side, speaker plus strip, gallery grids.
//! A layout is a template over named slots ("content", "cam1", "cam2", ...); a scene says which
//! source fills each slot. Switching layouts moves the tiles with an easing, as a pure function of
//! elapsed time, so the live show and the re-render from the edit list draw the same frames.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::edit::EditList;
use crate::project::Project;
use crate::scene::{Corner, Crop, Id, Layer, Rect, Transform};
use crate::time::Micros;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Linear,
    #[default]
    EaseInOut,
    EaseOut,
}

impl Easing {
    pub fn apply(self, p: f32) -> f32 {
        let p = p.clamp(0.0, 1.0);
        match self {
            Easing::Linear => p,
            Easing::EaseInOut => p * p * (3.0 - 2.0 * p),
            Easing::EaseOut => 1.0 - (1.0 - p) * (1.0 - p),
        }
    }
    pub fn parse(s: &str) -> Option<Easing> {
        match s {
            "linear" => Some(Easing::Linear),
            "ease_in_out" => Some(Easing::EaseInOut),
            "ease_out" => Some(Easing::EaseOut),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Easing::Linear => "linear",
            Easing::EaseInOut => "ease_in_out",
            Easing::EaseOut => "ease_out",
        }
    }
}

/// How a layout change moves. Zero duration is a cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutMove {
    pub duration_us: Micros,
    #[serde(default)]
    pub easing: Easing,
}

impl Default for LayoutMove {
    fn default() -> Self {
        LayoutMove {
            duration_us: 500_000,
            easing: Easing::EaseInOut,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Border {
    /// Width as a fraction of the canvas width.
    pub width: f32,
    pub color: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TileStyle {
    #[serde(default)]
    pub border: Option<Border>,
    /// As a fraction of the tile's shorter side.
    #[serde(default)]
    pub corner_radius: f32,
    #[serde(default)]
    pub shadow: bool,
    /// Show the person's name on the tile.
    #[serde(default)]
    pub label: bool,
    /// Draw a highlight while the slot's microphone is speaking.
    #[serde(default)]
    pub highlight_speaking: bool,
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub crop: Crop,
    /// 1 shows the whole picture; 2 shows the middle half (face close-up).
    #[serde(default = "one")]
    pub zoom: f32,
    /// The centre of the zoom in the picture (0..1 each way); the window stays inside the picture.
    #[serde(default = "centre")]
    pub zoom_at: [f32; 2],
    /// Make black (or white) transparent on this tile, for a deck on a dark background.
    #[serde(default)]
    pub luma_key: Option<crate::luma::LumaKey>,
}

fn one() -> f32 {
    1.0
}

fn centre() -> [f32; 2] {
    [0.5, 0.5]
}

impl Default for TileStyle {
    fn default() -> Self {
        TileStyle {
            border: None,
            corner_radius: 0.0,
            shadow: false,
            label: false,
            highlight_speaking: false,
            mirror: false,
            crop: Crop::default(),
            zoom: 1.0,
            zoom_at: [0.5, 0.5],
            luma_key: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tile {
    pub slot: Id,
    pub rect: Rect,
    #[serde(default)]
    pub z: i32,
    #[serde(default)]
    pub style: TileStyle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub id: Id,
    pub name: String,
    pub tiles: Vec<Tile>,
}

/// Which layout a scene uses and which source fills each slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutUse {
    pub layout: Id,
    pub slots: BTreeMap<Id, Id>,
}

impl Tile {
    /// The shape the editor and the protocol use: the crop as `[left, top, right, bottom]`.
    pub fn to_wire(&self) -> serde_json::Value {
        let s = &self.style;
        serde_json::json!({
            "slot": self.slot,
            "rect": {"x": self.rect.x, "y": self.rect.y, "w": self.rect.w, "h": self.rect.h},
            "z": self.z,
            "style": {
                "border": s.border.map(|b| serde_json::json!({"width": b.width, "color": b.color})),
                "corner_radius": s.corner_radius,
                "shadow": s.shadow,
                "label": s.label,
                "highlight_speaking": s.highlight_speaking,
                "mirror": s.mirror,
                "crop": [s.crop.left, s.crop.top, s.crop.right, s.crop.bottom],
                "zoom": s.zoom,
                "zoom_at": s.zoom_at,
                "luma_key": s.luma_key.map(|k| serde_json::json!({"threshold": k.threshold, "softness": k.softness, "invert": k.invert})),
            },
        })
    }

    /// Read a tile from the wire shape (missing style fields take their defaults).
    pub fn from_wire(v: &serde_json::Value) -> Result<Tile, String> {
        let num = |x: &serde_json::Value, k: &str| {
            x.get(k)
                .and_then(|n| n.as_f64())
                .map(|n| n as f32)
                .ok_or_else(|| format!("tile needs a number '{k}'"))
        };
        let slot = v
            .get("slot")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .ok_or("tile needs a slot")?;
        let r = v.get("rect").ok_or("tile needs a rect")?;
        let st = v.get("style").cloned().unwrap_or(serde_json::json!({}));
        let b = |k: &str| st.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
        let border = match st.get("border") {
            Some(serde_json::Value::Object(o)) => {
                let c = o
                    .get("color")
                    .and_then(|c| c.as_array())
                    .filter(|c| c.len() == 3)
                    .ok_or("border needs a color [r,g,b]")?;
                let ch = |i: usize| {
                    c[i].as_u64()
                        .filter(|n| *n <= 255)
                        .map(|n| n as u8)
                        .ok_or("border color values are 0 to 255")
                };
                Some(Border {
                    width: o
                        .get("width")
                        .and_then(|w| w.as_f64())
                        .ok_or("border needs a width")? as f32,
                    color: [ch(0)?, ch(1)?, ch(2)?],
                })
            }
            _ => None,
        };
        let crop = match st.get("crop").and_then(|c| c.as_array()) {
            Some(c) if c.len() == 4 => {
                let f = |i: usize| c[i].as_f64().unwrap_or(0.0) as f32;
                Crop {
                    left: f(0),
                    top: f(1),
                    right: f(2),
                    bottom: f(3),
                }
            }
            Some(_) => return Err("crop is [left, top, right, bottom]".into()),
            None => Crop::default(),
        };
        let zoom_at = match st.get("zoom_at").and_then(|c| c.as_array()) {
            Some(c) if c.len() == 2 => [
                c[0].as_f64().unwrap_or(0.5) as f32,
                c[1].as_f64().unwrap_or(0.5) as f32,
            ],
            Some(_) => return Err("zoom_at is [x, y]".into()),
            None => [0.5, 0.5],
        };
        let luma_key = match st.get("luma_key") {
            Some(serde_json::Value::Object(o)) => Some(crate::luma::LumaKey {
                threshold: o.get("threshold").and_then(|x| x.as_f64()).unwrap_or(0.05) as f32,
                softness: o.get("softness").and_then(|x| x.as_f64()).unwrap_or(0.1) as f32,
                invert: o.get("invert").and_then(|x| x.as_bool()).unwrap_or(false),
            }),
            _ => None,
        };
        Ok(Tile {
            slot: slot.into(),
            rect: Rect {
                x: num(r, "x")?,
                y: num(r, "y")?,
                w: num(r, "w")?,
                h: num(r, "h")?,
            },
            z: v.get("z").and_then(|z| z.as_i64()).unwrap_or(0) as i32,
            style: TileStyle {
                border,
                corner_radius: st
                    .get("corner_radius")
                    .and_then(|x| x.as_f64())
                    .unwrap_or(0.0) as f32,
                shadow: b("shadow"),
                label: b("label"),
                highlight_speaking: b("highlight_speaking"),
                mirror: b("mirror"),
                crop,
                zoom: st.get("zoom").and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                zoom_at,
                luma_key,
            },
        })
    }
}

/// A tile ready to draw: the layer (source, rectangle, opacity, crop, mirror) and its style.
#[derive(Clone, Debug, PartialEq)]
pub struct TileLayer {
    pub slot: Id,
    pub layer: Layer,
    pub style: TileStyle,
    pub z: i32,
    /// The person in this slot is speaking now (drawn as a highlight when the style asks for it).
    pub speaking: bool,
}

impl TileLayer {
    /// A plain layer of a scene without a layout.
    pub fn plain(layer: &Layer, z: i32) -> TileLayer {
        TileLayer {
            slot: layer.source.clone(),
            layer: layer.clone(),
            style: TileStyle::default(),
            z,
            speaking: false,
        }
    }
}

impl Layout {
    pub fn problems(&self) -> Vec<String> {
        let mut out = vec![];
        for (i, t) in self.tiles.iter().enumerate() {
            if self.tiles[..i].iter().any(|u| u.slot == t.slot) {
                out.push(format!("two tiles use slot '{}'", t.slot));
            }
            let r = t.rect;
            if r.w <= 0.0
                || r.h <= 0.0
                || r.x < -1e-4
                || r.y < -1e-4
                || r.x + r.w > 1.0001
                || r.y + r.h > 1.0001
            {
                out.push(format!("tile '{}' is empty or outside the canvas", t.slot));
            }
            if t.style.zoom < 1.0 {
                out.push(format!("tile '{}' zooms out (zoom below 1)", t.slot));
            }
        }
        out
    }

    /// The tiles whose slots have a source, lowest first. Tiles with no source are left out.
    pub fn resolve(&self, slots: &BTreeMap<Id, Id>) -> Vec<TileLayer> {
        let mut out: Vec<TileLayer> = self
            .tiles
            .iter()
            .filter_map(|t| {
                let source = slots.get(&t.slot)?;
                // The visible window is 1/zoom of the picture, centred on `zoom_at` but kept inside.
                let win = 1.0 / t.style.zoom.max(1.0);
                let left = (t.style.zoom_at[0] - win / 2.0).clamp(0.0, 1.0 - win);
                let top = (t.style.zoom_at[1] - win / 2.0).clamp(0.0, 1.0 - win);
                let c = t.style.crop;
                let crop = Crop {
                    left: c.left + left,
                    top: c.top + top,
                    right: c.right + (1.0 - win - left),
                    bottom: c.bottom + (1.0 - win - top),
                };
                Some(TileLayer {
                    slot: t.slot.clone(),
                    layer: Layer {
                        source: source.clone(),
                        transform: Transform {
                            rect: t.rect,
                            rotation_deg: 0.0,
                            crop,
                            mirror: t.style.mirror,
                        },
                        opacity: 1.0,
                        visible: true,
                        luma_key: t.style.luma_key,
                    },
                    style: t.style,
                    z: t.z,
                    speaking: false,
                })
            })
            .collect();
        out.sort_by_key(|t| t.z);
        out
    }
}

fn lerp(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * p
}

/// Tiles part-way between two arrangements, `p` already eased. A slot in both glides (rectangle,
/// opacity, crop); one only in `to` fades in; one only in `from` fades out. Style and source switch
/// to the new layout's at the start (a border does not half-exist).
pub fn blend(from: &[TileLayer], to: &[TileLayer], p: f32) -> Vec<TileLayer> {
    let p = p.clamp(0.0, 1.0);
    if p >= 1.0 {
        return to.to_vec();
    }
    if p <= 0.0 {
        return from.to_vec();
    }
    let mut out = Vec::new();
    for f in from {
        match to.iter().find(|t| t.slot == f.slot) {
            None => {
                let mut t = f.clone();
                t.layer.opacity *= 1.0 - p;
                out.push(t);
            }
            Some(t) => {
                let (a, b) = (f.layer.transform.rect, t.layer.transform.rect);
                let (ca, cb) = (f.layer.transform.crop, t.layer.transform.crop);
                let mut m = t.clone();
                m.layer.transform.rect = Rect {
                    x: lerp(a.x, b.x, p),
                    y: lerp(a.y, b.y, p),
                    w: lerp(a.w, b.w, p),
                    h: lerp(a.h, b.h, p),
                };
                m.layer.transform.crop = Crop {
                    left: lerp(ca.left, cb.left, p),
                    top: lerp(ca.top, cb.top, p),
                    right: lerp(ca.right, cb.right, p),
                    bottom: lerp(ca.bottom, cb.bottom, p),
                };
                m.layer.opacity = lerp(f.layer.opacity, t.layer.opacity, p);
                out.push(m);
            }
        }
    }
    for t in to.iter().filter(|t| !from.iter().any(|f| f.slot == t.slot)) {
        let mut n = t.clone();
        n.layer.opacity *= p;
        out.push(n);
    }
    out.sort_by_key(|t| t.z);
    out
}

/// Round a dragged or resized rectangle to a grid of `step` (canvas units, 0 for none), keep it
/// inside the safe area (`safe` is the margin kept on every side) and no smaller than one step
/// (or 0.05 without a grid).
pub fn snap(r: Rect, step: f32, safe: f32) -> Rect {
    let round = |v: f32| {
        if step > 0.0 {
            (v / step).round() * step
        } else {
            v
        }
    };
    let safe = safe.clamp(0.0, 0.4);
    let min = if step > 0.0 { step } else { 0.05 }.min(1.0 - 2.0 * safe);
    let w = round(r.w).clamp(min, 1.0 - 2.0 * safe);
    let h = round(r.h).clamp(min, 1.0 - 2.0 * safe);
    Rect {
        x: round(r.x).clamp(safe, 1.0 - safe - w),
        y: round(r.y).clamp(safe, 1.0 - safe - h),
        w,
        h,
    }
}

/// Fill a layout's slots from what is available: `content` goes to the `content` slot, then the
/// cameras and guests, in that order, to `cam1`, `cam2`, ... (and any other slot after them).
pub fn auto_assign(
    layout: &Layout,
    content: Option<&str>,
    cameras: &[&str],
    guests: &[&str],
) -> BTreeMap<Id, Id> {
    let mut out = BTreeMap::new();
    let mut feeds = cameras.iter().chain(guests.iter()).map(|s| s.to_string());
    if let Some(c) = content {
        if layout.tiles.iter().any(|t| t.slot == "content") {
            out.insert("content".to_string(), c.to_string());
        }
    }
    let number = |s: &str| s.strip_prefix("cam").and_then(|n| n.parse::<u32>().ok());
    let mut slots: Vec<&Id> = layout
        .tiles
        .iter()
        .map(|t| &t.slot)
        .filter(|s| s.as_str() != "content")
        .collect();
    slots.sort_by_key(|s| (number(s).is_none(), number(s), s.to_string()));
    for s in slots {
        match feeds.next() {
            Some(f) => {
                out.insert(s.clone(), f);
            }
            None => break,
        }
    }
    out
}

/// Slots a scene fills that this layout has no tile for (they stay unused; shown so a person can
/// tidy up after changing layouts).
pub fn unused_slots<'a>(layout: &Layout, u: &'a LayoutUse) -> Vec<&'a Id> {
    u.slots
        .keys()
        .filter(|s| !layout.tiles.iter().any(|t| &t.slot == *s))
        .collect()
}

/// The tiles `elapsed` after a layout change began.
pub fn frame(
    from: &[TileLayer],
    to: &[TileLayer],
    elapsed: Micros,
    mv: &LayoutMove,
) -> Vec<TileLayer> {
    if mv.duration_us == 0 || elapsed >= mv.duration_us {
        return to.to_vec();
    }
    blend(
        from,
        to,
        mv.easing.apply(elapsed as f32 / mv.duration_us as f32),
    )
}

/// Ready-made layouts. Slots are `content` and `cam1` .. `camN`.
pub mod presets {
    use super::*;

    fn tile(slot: &str, x: f32, y: f32, w: f32, h: f32, z: i32, style: TileStyle) -> Tile {
        Tile {
            slot: slot.into(),
            rect: Rect { x, y, w, h },
            z,
            style,
        }
    }

    fn framed() -> TileStyle {
        TileStyle {
            border: Some(Border {
                width: 0.004,
                color: [255, 255, 255],
            }),
            corner_radius: 0.08,
            shadow: true,
            ..Default::default()
        }
    }

    fn named() -> TileStyle {
        TileStyle {
            label: true,
            highlight_speaking: true,
            corner_radius: 0.04,
            ..Default::default()
        }
    }

    pub fn fullscreen(slot: &str) -> Layout {
        Layout {
            id: format!("full-{slot}"),
            name: format!("Full screen {slot}"),
            tiles: vec![tile(slot, 0.0, 0.0, 1.0, 1.0, 0, TileStyle::default())],
        }
    }

    /// The default corner picture's width: a whole face with headroom (30% of a 16:9 canvas's width and height).
    pub const PIP_FRACTION: f32 = 0.3;

    /// Content filling the screen with one camera in a corner.
    pub fn pip(corner: Corner, fraction: f32) -> Layout {
        let r = Rect::pip(corner, fraction, 16.0 / 9.0, 0.02);
        let c = match corner {
            Corner::TopLeft => "tl",
            Corner::TopRight => "tr",
            Corner::BottomLeft => "bl",
            Corner::BottomRight => "br",
        };
        Layout {
            id: format!("pip-{c}"),
            name: "Picture in picture".into(),
            tiles: vec![
                tile("content", 0.0, 0.0, 1.0, 1.0, 0, TileStyle::default()),
                Tile {
                    slot: "cam1".into(),
                    rect: r,
                    z: 1,
                    style: framed(),
                },
            ],
        }
    }

    pub fn side_by_side() -> Layout {
        Layout {
            id: "side-by-side".into(),
            name: "Side by side".into(),
            tiles: vec![
                tile("content", 0.0, 0.0, 0.5, 1.0, 0, TileStyle::default()),
                tile("cam1", 0.5, 0.0, 0.5, 1.0, 0, TileStyle::default()),
            ],
        }
    }

    /// `n` cameras: the first large, the rest in a strip along the bottom.
    pub fn speaker_strip(n: usize) -> Layout {
        let n = n.max(1);
        let mut tiles = vec![];
        if n == 1 {
            tiles.push(tile("cam1", 0.0, 0.0, 1.0, 1.0, 0, named()));
        } else {
            tiles.push(tile("cam1", 0.0, 0.0, 1.0, 0.78, 0, named()));
            let others = (n - 1) as f32;
            let w = 1.0 / others;
            for i in 1..n {
                tiles.push(tile(
                    &format!("cam{}", i + 1),
                    (i - 1) as f32 * w + 0.004,
                    0.79,
                    w - 0.008,
                    0.21,
                    0,
                    named(),
                ));
            }
        }
        Layout {
            id: format!("speaker-strip-{n}"),
            name: "Speaker and strip".into(),
            tiles,
        }
    }

    /// Columns and rows for `n` tiles on a wide canvas.
    pub fn grid_dims(n: usize) -> (usize, usize) {
        let n = n.max(1);
        let score = |cols: usize| {
            let rows = n.div_ceil(cols);
            let empty = (cols * rows - n) as f32 / n as f32;
            let tile_aspect = (16.0 / cols as f32) / (9.0 / rows as f32);
            empty + 0.5 * (tile_aspect / (16.0 / 9.0)).ln().abs()
        };
        // Ties go to more columns.
        let cols = (1..=n)
            .rev()
            .min_by(|a, b| score(*a).total_cmp(&score(*b)))
            .unwrap_or(1);
        (cols, n.div_ceil(cols))
    }

    /// 1 to 16 cameras arranged automatically.
    pub fn gallery_grid(n: usize) -> Layout {
        let n = n.clamp(1, 16);
        let (cols, rows) = grid_dims(n);
        let (gap, w, h) = (0.006f32, 1.0 / cols as f32, 1.0 / rows as f32);
        let mut tiles = vec![];
        for i in 0..n {
            let (c, r) = (i % cols, i / cols);
            // the last row is centred when it is short
            let in_row = if r == rows - 1 { n - r * cols } else { cols };
            let shift = (cols - in_row) as f32 * w / 2.0;
            tiles.push(tile(
                &format!("cam{}", i + 1),
                shift + c as f32 * w + gap / 2.0,
                r as f32 * h + gap / 2.0,
                w - gap,
                h - gap,
                0,
                named(),
            ));
        }
        Layout {
            id: format!("gallery-{n}"),
            name: "Gallery".into(),
            tiles,
        }
    }

    /// Content on the left, `n` cameras stacked on the right.
    pub fn content_sidebar(n: usize) -> Layout {
        let n = n.clamp(1, 8);
        let mut tiles = vec![tile(
            "content",
            0.0,
            0.0,
            0.78,
            1.0,
            0,
            TileStyle::default(),
        )];
        let h = 1.0 / n as f32;
        for i in 0..n {
            tiles.push(tile(
                &format!("cam{}", i + 1),
                0.79,
                i as f32 * h + 0.004,
                0.21,
                h - 0.008,
                0,
                named(),
            ));
        }
        Layout {
            id: format!("content-sidebar-{n}"),
            name: "Content and sidebar".into(),
            tiles,
        }
    }

    /// Every preset a person is offered by default.
    pub fn all() -> Vec<Layout> {
        let mut v = vec![
            fullscreen("content"),
            fullscreen("cam1"),
            side_by_side(),
            pip(Corner::BottomRight, PIP_FRACTION),
            pip(Corner::BottomLeft, PIP_FRACTION),
            pip(Corner::TopRight, PIP_FRACTION),
            pip(Corner::TopLeft, PIP_FRACTION),
        ];
        v.extend([2, 3, 4].map(speaker_strip));
        v.extend([2, 3, 4, 6, 9, 16].map(gallery_grid));
        v.extend([1, 2, 3].map(content_sidebar));
        v
    }
}

/// The layout motion in force at time `t` of an edit list, for re-rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutMotion {
    pub scene: Id,
    /// The layout before the last change (`None` when there was no change yet).
    pub from: Option<Id>,
    /// The layout now.
    pub to: Option<Id>,
    pub elapsed_us: Micros,
    pub mv: LayoutMove,
}

/// What a scene shows at `t` according to the edit list: the program scene, its layout and any
/// motion in progress. Layout changes persist for their scene across switches away and back.
pub fn layout_at(project: &Project, list: &EditList, t: Micros) -> Option<LayoutMotion> {
    let scene = list.events.iter().rev().find(|e| e.at <= t)?.scene.clone();
    Some(layout_of(project, list, &scene, t))
}

/// The layout motion of any scene at `t` (for the outgoing scene of a transition).
pub fn layout_of(project: &Project, list: &EditList, scene: &str, t: Micros) -> LayoutMotion {
    let scene: Id = scene.into();
    let changes: Vec<_> = list
        .layout_events
        .iter()
        .filter(|l| l.scene == scene && l.at <= t)
        .collect();
    let default = project.scene_layouts.get(&scene).map(|u| u.layout.clone());
    match changes.as_slice() {
        [] => LayoutMotion {
            scene,
            from: None,
            to: default,
            elapsed_us: 0,
            mv: LayoutMove {
                duration_us: 0,
                easing: Easing::Linear,
            },
        },
        [.., last] => {
            let prev = if changes.len() >= 2 {
                Some(changes[changes.len() - 2].layout.clone())
            } else {
                default
            };
            LayoutMotion {
                scene,
                from: prev,
                to: Some(last.layout.clone()),
                elapsed_us: t - last.at,
                mv: LayoutMove {
                    duration_us: last.duration_us,
                    easing: last.easing,
                },
            }
        }
    }
}

/// The tiles to draw at `t` when re-rendering from an edit list.
pub fn tiles_at(project: &Project, list: &EditList, t: Micros) -> Vec<TileLayer> {
    let Some(m) = layout_at(project, list, t) else {
        return vec![];
    };
    tiles_marked(project, list, t, &m)
}

/// The tiles of any scene at `t`, for the outgoing scene of a transition in a re-render.
pub fn scene_tiles_at(
    project: &Project,
    list: &EditList,
    scene: &str,
    t: Micros,
) -> Vec<TileLayer> {
    let m = layout_of(project, list, scene, t);
    tiles_marked(project, list, t, &m)
}

fn tiles_marked(project: &Project, list: &EditList, t: Micros, m: &LayoutMotion) -> Vec<TileLayer> {
    let speaking: Vec<Id> = list.speaking_at(t).into_iter().cloned().collect();
    let mark = |mut v: Vec<TileLayer>| {
        for x in &mut v {
            x.speaking = speaking.contains(&x.slot);
        }
        v
    };
    mark(tiles_unmarked(project, m))
}

fn tiles_unmarked(project: &Project, m: &LayoutMotion) -> Vec<TileLayer> {
    let slots = match project.scene_layouts.get(&m.scene) {
        Some(u) => u.slots.clone(),
        None => return plain_tiles(project, &m.scene),
    };
    let resolve = |id: &Option<Id>| -> Vec<TileLayer> {
        id.as_ref()
            .and_then(|i| project.layout(i))
            .map(|l| l.resolve(&slots))
            .unwrap_or_default()
    };
    let to = resolve(&m.to);
    match &m.from {
        Some(_) => frame(&resolve(&m.from), &to, m.elapsed_us, &m.mv),
        None if to.is_empty() => plain_tiles(project, &m.scene),
        None => to,
    }
}

fn plain_tiles(project: &Project, scene: &str) -> Vec<TileLayer> {
    project
        .scene(scene)
        .map(|s| {
            s.layers
                .iter()
                .enumerate()
                .map(|(i, l)| TileLayer::plain(l, i as i32))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::ms;

    fn slots() -> BTreeMap<Id, Id> {
        [
            ("content", "deck"),
            ("cam1", "c1"),
            ("cam2", "c2"),
            ("cam3", "c3"),
            ("cam4", "c4"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
    }

    #[test]
    fn every_preset_is_valid_and_tiles_do_not_overlap_unless_layered() {
        for l in presets::all() {
            assert!(l.problems().is_empty(), "{}: {:?}", l.id, l.problems());
            let layered: Vec<&Tile> = l.tiles.iter().filter(|t| t.z == 0).collect();
            for (i, a) in layered.iter().enumerate() {
                for b in &layered[i + 1..] {
                    let o = a.rect.intersect(&b.rect);
                    assert!(
                        o.is_none_or(|o| o.w * o.h < 1e-5),
                        "{}: {} overlaps {}",
                        l.id,
                        a.slot,
                        b.slot
                    );
                }
            }
        }
    }

    #[test]
    fn the_gallery_arranges_any_count_into_a_grid() {
        for n in 1..=16 {
            let l = presets::gallery_grid(n);
            assert_eq!(l.tiles.len(), n);
            let (c, r) = presets::grid_dims(n);
            assert!(
                c * r >= n && c * r - n < c,
                "n={n} {c}x{r}: more than a row of empty cells"
            );
        }
        assert_eq!(presets::grid_dims(1), (1, 1));
        assert_eq!(presets::grid_dims(4), (2, 2));
        assert_eq!(presets::grid_dims(2), (2, 1), "side by side beats stacked");
        assert_eq!(presets::grid_dims(9), (3, 3));
    }

    /// The owner's 1141x643 picture: the corner picture was 285x90, 3.2:1. Every built-in one is 16:9.
    #[test]
    fn built_in_corner_pictures_are_16_9_and_big_enough_for_a_face() {
        for l in presets::all().iter().filter(|l| l.id.starts_with("pip-")) {
            let r = l.tiles[1].rect;
            let (w, h) = (r.w * 1141.0, r.h * 643.0);
            assert!((w / h - 16.0 / 9.0).abs() < 0.02, "{}: {w}x{h}", l.id);
            assert!((0.28..=0.32).contains(&r.w), "{}", l.id);
            assert!(h > 150.0, "{}: {h}", l.id);
            assert!(l.problems().is_empty(), "{:?}", l.problems());
        }
    }

    #[test]
    fn resolve_fills_slots_and_skips_empty_ones() {
        let tiles = presets::pip(Corner::BottomRight, 0.25).resolve(&slots());
        assert_eq!(
            tiles
                .iter()
                .map(|t| t.layer.source.as_str())
                .collect::<Vec<_>>(),
            ["deck", "c1"]
        );
        assert!(tiles[1].style.border.is_some());
        let mut s = slots();
        s.remove("cam1");
        assert_eq!(presets::pip(Corner::BottomRight, 0.25).resolve(&s).len(), 1);
    }

    #[test]
    fn zoom_crops_the_middle_and_mirror_flips() {
        let mut l = presets::fullscreen("cam1");
        l.tiles[0].style.zoom = 2.0;
        l.tiles[0].style.mirror = true;
        let t = &l.resolve(&slots())[0];
        assert!(
            (t.layer.transform.crop.left - 0.25).abs() < 1e-6
                && (t.layer.transform.crop.bottom - 0.25).abs() < 1e-6
        );
        assert!(t.layer.transform.mirror);
    }

    #[test]
    fn blending_glides_shared_slots_and_fades_the_rest() {
        let a = presets::pip(Corner::BottomRight, 0.25).resolve(&slots()); // deck + c1
        let b = presets::side_by_side().resolve(&slots()); // deck + c1, different places
        let c = presets::speaker_strip(2).resolve(&slots()); // c1 + c2 only
        let mid = blend(&a, &b, 0.5);
        assert_eq!(mid.len(), 2);
        let cam = mid
            .iter()
            .find(|t| t.slot == "cam1")
            .unwrap()
            .layer
            .transform
            .rect;
        let (r0, r1) = (a[1].layer.transform.rect, b[1].layer.transform.rect);
        assert!(
            (cam.x - (r0.x + r1.x) / 2.0).abs() < 1e-6
                && (cam.w - (r0.w + r1.w) / 2.0).abs() < 1e-6
        );
        let m = blend(&a, &c, 0.5);
        let by = |s: &str| m.iter().find(|t| t.slot == s).map(|t| t.layer.opacity);
        assert_eq!(by("content"), Some(0.5), "left out: fades out");
        assert_eq!(by("cam2"), Some(0.5), "new: fades in");
        assert_eq!(by("cam1"), Some(1.0), "shared: stays");
        assert_eq!(blend(&a, &c, 0.0), a);
        assert_eq!(blend(&a, &c, 1.0), c);
    }

    #[test]
    fn frames_follow_the_easing_and_end_exactly() {
        let a = presets::fullscreen("cam1").resolve(&slots());
        let b = presets::speaker_strip(2).resolve(&slots());
        let mv = LayoutMove {
            duration_us: ms(1000),
            easing: Easing::Linear,
        };
        let h = |t: Micros| {
            frame(&a, &b, t, &mv)
                .iter()
                .find(|x| x.slot == "cam1")
                .unwrap()
                .layer
                .transform
                .rect
                .h
        };
        assert!((h(ms(500)) - (1.0 + 0.78) / 2.0).abs() < 1e-5);
        assert_eq!(frame(&a, &b, ms(1000), &mv), b);
        assert_eq!(
            frame(
                &a,
                &b,
                0,
                &LayoutMove {
                    duration_us: 0,
                    easing: Easing::Linear
                }
            ),
            b,
            "zero is a cut"
        );
        for e in [Easing::Linear, Easing::EaseInOut, Easing::EaseOut] {
            assert_eq!((e.apply(0.0), e.apply(1.0)), (0.0, 1.0));
            let mut last = -1.0;
            for i in 0..=100 {
                let v = e.apply(i as f32 / 100.0);
                assert!(v >= last);
                last = v;
            }
            assert_eq!(Easing::parse(e.name()), Some(e));
        }
    }

    #[test]
    fn any_scene_can_be_asked_for_its_tiles_at_a_time() {
        use crate::edit::{EditEvent, LayoutEvent, Origin};
        use crate::scene::{Scene, Source, SourceKind};
        use crate::transition::Transition;
        let mut p = Project::new("t");
        for s in ["a", "b"] {
            p.sources.push(Source {
                id: s.into(),
                name: s.into(),
                kind: SourceKind::Camera { device: s.into() },
            });
            p.scenes.push(Scene {
                id: s.into(),
                name: s.into(),
                layers: vec![Layer::full(s)],
            });
        }
        let slots: BTreeMap<Id, Id> = [
            ("content".to_string(), "a".to_string()),
            ("cam1".to_string(), "b".to_string()),
        ]
        .into();
        p.scene_layouts.insert(
            "a".into(),
            LayoutUse {
                layout: "full-content".into(),
                slots,
            },
        );
        let mut l = EditList::new(crate::time::Fps::F25);
        let ev = |at, scene: &str| EditEvent {
            at,
            scene: scene.into(),
            source: None,
            transition: Transition::Cut,
            origin: Origin::Manual,
        };
        l.record(ev(0, "a")).unwrap();
        l.record_layout(LayoutEvent {
            at: ms(100),
            scene: "a".into(),
            layout: "side-by-side".into(),
            duration_us: 0,
            easing: Easing::Linear,
            origin: Origin::Manual,
        })
        .unwrap();
        l.record(ev(ms(500), "b")).unwrap();
        // while b is on air, a (the outgoing scene of a transition) still has its layout
        assert_eq!(scene_tiles_at(&p, &l, "a", ms(600)).len(), 2);
        assert_eq!(
            tiles_at(&p, &l, ms(600)).len(),
            1,
            "the program scene b is plain"
        );
        assert_eq!(
            scene_tiles_at(&p, &l, "b", ms(600)),
            tiles_at(&p, &l, ms(600))
        );
    }

    #[test]
    fn tiles_round_trip_through_the_wire_shape() {
        for lay in presets::all() {
            for t in &lay.tiles {
                assert_eq!(&Tile::from_wire(&t.to_wire()).unwrap(), t, "{}", lay.id);
            }
        }
        let mut t = presets::pip(Corner::BottomRight, 0.25).tiles[1].clone();
        t.style.crop = Crop {
            left: 0.1,
            top: 0.0,
            right: 0.2,
            bottom: 0.0,
        };
        t.style.zoom = 1.5;
        assert_eq!(Tile::from_wire(&t.to_wire()).unwrap(), t);
        assert_eq!(
            t.to_wire()["style"]["crop"],
            serde_json::json!([0.1f32 as f64, 0.0, 0.2f32 as f64, 0.0])
        );
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"slot": "a"}),
            serde_json::json!({"slot": "a", "rect": {"x": 0}}),
            serde_json::json!({"slot": "a", "rect": {"x":0,"y":0,"w":1,"h":1}, "style": {"crop": [1, 2]}}),
            serde_json::json!({"slot": "a", "rect": {"x":0,"y":0,"w":1,"h":1}, "style": {"border": {"width": 1, "color": [999, 0, 0]}}}),
        ] {
            assert!(Tile::from_wire(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn zoom_follows_its_centre_and_stays_inside_the_picture() {
        let mut l = presets::fullscreen("cam1");
        l.tiles[0].style.zoom = 2.0;
        l.tiles[0].style.zoom_at = [0.25, 0.25];
        let c = l.resolve(&slots())[0].layer.transform.crop;
        assert!(
            (c.left - 0.0).abs() < 1e-6 && (c.right - 0.5).abs() < 1e-6,
            "{c:?}"
        );
        l.tiles[0].style.zoom_at = [0.0, 1.0]; // a corner: clamped, not off the picture
        let c = l.resolve(&slots())[0].layer.transform.crop;
        assert!(c.left >= 0.0 && c.right >= 0.0 && c.top >= 0.0 && c.bottom >= 0.0);
        assert!((c.left + c.right - 0.5).abs() < 1e-6 && (c.top + c.bottom - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_tile_luma_key_reaches_the_layer_and_the_wire() {
        let mut l = presets::fullscreen("content");
        l.tiles[0].style.luma_key = Some(crate::luma::LumaKey {
            threshold: 0.1,
            softness: 0.2,
            invert: true,
        });
        l.tiles[0].style.zoom_at = [0.3, 0.6];
        assert_eq!(
            l.resolve(&slots())[0].layer.luma_key,
            l.tiles[0].style.luma_key
        );
        assert_eq!(Tile::from_wire(&l.tiles[0].to_wire()).unwrap(), l.tiles[0]);
        assert!(Tile::from_wire(&serde_json::json!({"slot": "a", "rect": {"x":0,"y":0,"w":1,"h":1}, "style": {"zoom_at": [1]}})).is_err());
    }

    #[test]
    fn snapping_rounds_to_the_grid_and_stays_in_the_safe_area() {
        let s = snap(
            Rect {
                x: 0.123,
                y: 0.487,
                w: 0.31,
                h: 0.19,
            },
            0.05,
            0.03,
        );
        assert_eq!((s.x, s.y), (0.1, 0.5));
        assert!(
            s.w > 0.29 && s.w < 0.31 && s.h > 0.19 && s.h < 0.21,
            "{s:?}"
        );
        let off = snap(
            Rect {
                x: 0.99,
                y: -0.2,
                w: 0.5,
                h: 0.5,
            },
            0.0,
            0.05,
        );
        assert!(
            (off.x + off.w) <= 0.95 + 1e-6 && off.y >= 0.05 - 1e-6,
            "{off:?}"
        );
        let tiny = snap(
            Rect {
                x: 0.5,
                y: 0.5,
                w: 0.0,
                h: 0.001,
            },
            0.1,
            0.0,
        );
        assert!(tiny.w >= 0.1 - 1e-6 && tiny.h >= 0.1 - 1e-6);
        for r in [
            Rect {
                x: -5.0,
                y: 9.0,
                w: 7.0,
                h: 0.0,
            },
            Rect::FULL,
        ] {
            let q = snap(r, 0.04, 0.02);
            assert!(
                q.x >= 0.02 - 1e-6
                    && q.y >= 0.02 - 1e-6
                    && q.x + q.w <= 0.98 + 1e-6
                    && q.y + q.h <= 0.98 + 1e-6,
                "{q:?}"
            );
        }
    }

    #[test]
    fn auto_assign_fills_content_then_cameras_then_guests() {
        let l = presets::content_sidebar(3);
        let a = auto_assign(&l, Some("deck"), &["c1", "c2"], &["guest1", "guest2"]);
        assert_eq!(a["content"], "deck");
        assert_eq!(
            (a["cam1"].as_str(), a["cam2"].as_str(), a["cam3"].as_str()),
            ("c1", "c2", "guest1")
        );
        assert_eq!(a.len(), 4, "the second guest has no tile");
        assert_eq!(
            auto_assign(&presets::gallery_grid(2), Some("deck"), &["c1"], &[]).len(),
            1,
            "no content slot, one camera for two tiles"
        );
        // cam10 sorts after cam2
        let g = presets::gallery_grid(12);
        let feeds: Vec<String> = (1..=12).map(|i| format!("f{i}")).collect();
        let refs: Vec<&str> = feeds.iter().map(String::as_str).collect();
        let a = auto_assign(&g, None, &refs, &[]);
        assert_eq!((a["cam2"].as_str(), a["cam10"].as_str()), ("f2", "f10"));
        let u = LayoutUse {
            layout: "x".into(),
            slots: [
                ("cam1".to_string(), "c".to_string()),
                ("zzz".to_string(), "c".to_string()),
            ]
            .into(),
        };
        assert_eq!(
            unused_slots(&presets::fullscreen("cam1"), &u),
            [&"zzz".to_string()]
        );
    }

    #[test]
    fn bad_layouts_are_reported() {
        let mut l = presets::side_by_side();
        l.tiles[1].slot = "content".into();
        l.tiles[0].rect.w = 2.0;
        l.tiles[1].style.zoom = 0.5;
        assert_eq!(l.problems().len(), 3);
    }

    #[test]
    fn layouts_round_trip_through_json_with_defaults() {
        let l = presets::gallery_grid(6);
        assert_eq!(
            serde_json::from_str::<Layout>(&serde_json::to_string(&l).unwrap()).unwrap(),
            l
        );
        let t: Tile =
            serde_json::from_str(r#"{"slot":"a","rect":{"x":0,"y":0,"w":1,"h":1}}"#).unwrap();
        assert_eq!((t.z, t.style.zoom, t.style.shadow), (0, 1.0, false));
    }
}
