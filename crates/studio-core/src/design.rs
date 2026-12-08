//! Designed titles: a title is a stack of layers (text, shapes, pictures) inside a box, with named
//! fields a preset reuses by typing new words, and an entrance and an exit animation that move the
//! layers (together or one after another). A design lives inside an [`crate::overlay::Overlay`] of
//! kind `design`, so it is saved with the project, placed by the overlay's anchor, margin and size,
//! switched per output, put on air and taken down by the overlay's show and hide, and recorded in
//! the edit list like any overlay. This module is the model and the animation maths; the pictures
//! are drawn by `studio_video::designrender`, and the shipped looks are in [`crate::design_presets`].
//!
//! Units: every position and size is a fraction of the design's box (x and w of the box width, y and
//! h of the box height); type sizes are fractions of the box height. A box is `size_pct` of the
//! canvas wide and `aspect` (height over width) tall, so a design looks the same on any canvas.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::time::Micros;

/// A named piece of text the person types (name, role, headline).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DesignField {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub default: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// The size is as given; long text wraps.
    #[default]
    None,
    /// The text shrinks (down to 40% of its size) until it fits its box.
    Shrink,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    /// Offsets and blur are fractions of the type size.
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    /// A fraction of the type size.
    pub width: f32,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextLayer {
    /// The field the words come from; `text` is used when this is empty or names no field.
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default)]
    pub text: String,
    pub family: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    /// A fraction of the box height.
    pub size: f32,
    pub color: String,
    #[serde(default)]
    pub align: Align,
    /// In em.
    #[serde(default)]
    pub letter_spacing: f32,
    #[serde(default = "line_height")]
    pub line_height: f32,
    #[serde(default)]
    pub uppercase: bool,
    #[serde(default)]
    pub shadow: Option<Shadow>,
    #[serde(default)]
    pub outline: Option<Outline>,
    #[serde(default)]
    pub fit: Fit,
}

fn line_height() -> f32 {
    1.15
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fill {
    Solid {
        color: String,
    },
    /// `angle` in degrees (90 runs left to right); stops are `(position 0..1, colour)`.
    Gradient {
        angle: f32,
        stops: Vec<(f32, String)>,
    },
}

/// What a shape layer draws inside its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    /// A rectangle, rounded by `radius` (a rounded box; 0.5 is a pill).
    #[default]
    Rect,
    /// An oval filling the box.
    Ellipse,
    /// The biggest circle that fits the box, in its middle (round whatever the box's shape).
    Circle,
    /// A line with round ends along the box's longer side, as thick as its shorter side.
    Line,
}

pub const SHAPE_KINDS: [(ShapeKind, &str); 4] = [
    (ShapeKind::Rect, "Box"),
    (ShapeKind::Circle, "Circle"),
    (ShapeKind::Ellipse, "Oval"),
    (ShapeKind::Line, "Line"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapeLayer {
    #[serde(default)]
    pub shape: ShapeKind,
    pub fill: Fill,
    /// A fraction of the layer's shorter side (0.5 is a pill).
    #[serde(default)]
    pub radius: f32,
    #[serde(default)]
    pub border: Option<Outline>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFit {
    #[default]
    Contain,
    Cover,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageLayer {
    /// A png, jpg, webp or svg file (or a field name written `{field}` to take it from the fields).
    pub path: String,
    #[serde(default)]
    pub fit: ImageFit,
    #[serde(default)]
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LayerKind {
    Text(TextLayer),
    Shape(ShapeLayer),
    Image(ImageLayer),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: String,
    pub rect: LayerRect,
    #[serde(default = "one")]
    pub opacity: f32,
    /// Which step of the stagger this layer animates in (0 first). Layers with the same step move
    /// together; on the way out the steps run the other way (text goes before the bar).
    #[serde(default)]
    pub step: u32,
    #[serde(flatten)]
    pub kind: LayerKind,
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimKind {
    Cut,
    #[default]
    Fade,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    /// Revealed from the left, right, top or bottom edge.
    WipeLeft,
    WipeRight,
    WipeUp,
    WipeDown,
    Scale,
    /// A short rise from below while fading in (quieter than a slide).
    Rise,
    /// A short drop from above while fading in.
    Drop,
    /// Starts large and settles to its size.
    ZoomOut,
    /// Grows from nothing; with the overshoot easing it pops.
    Pop,
    /// Opens from the middle outwards, sideways.
    SplitH,
    /// Opens from the middle outwards, up and down.
    SplitV,
}

/// The families bundled with SnapEye: `(name, style, has a bold file)`. The files and their licences
/// are in `crates/studio-video/assets/fonts`; a test there keeps this list and the files in step.
pub const BUNDLED_FONTS: [(&str, &str, bool); 8] = [
    ("Inter", "sans", true),
    ("Montserrat", "sans", true),
    ("Oswald", "condensed", true),
    ("Bebas Neue", "display", false),
    ("Playfair Display", "serif", true),
    ("Lora", "serif", true),
    ("JetBrains Mono", "mono", true),
    ("Pacifico", "script", false),
];

pub const ANIM_KINDS: [(AnimKind, &str); 17] = [
    (AnimKind::Cut, "Cut"),
    (AnimKind::Fade, "Fade"),
    (AnimKind::SlideLeft, "Slide from left"),
    (AnimKind::SlideRight, "Slide from right"),
    (AnimKind::SlideUp, "Slide from bottom"),
    (AnimKind::SlideDown, "Slide from top"),
    (AnimKind::WipeLeft, "Wipe from left"),
    (AnimKind::WipeRight, "Wipe from right"),
    (AnimKind::WipeUp, "Wipe from bottom"),
    (AnimKind::WipeDown, "Wipe from top"),
    (AnimKind::Scale, "Scale up"),
    (AnimKind::Rise, "Rise"),
    (AnimKind::Drop, "Drop"),
    (AnimKind::ZoomOut, "Zoom out"),
    (AnimKind::Pop, "Pop"),
    (AnimKind::SplitH, "Open sideways"),
    (AnimKind::SplitV, "Open up and down"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Linear,
    EaseIn,
    EaseOut,
    #[default]
    EaseInOut,
    /// Overshoots a little and settles.
    Back,
}

pub const EASINGS: [(Easing, &str); 5] = [
    (Easing::Linear, "Linear"),
    (Easing::EaseIn, "Ease in"),
    (Easing::EaseOut, "Ease out"),
    (Easing::EaseInOut, "Ease in and out"),
    (Easing::Back, "Overshoot"),
];

impl Easing {
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t * t,
            Easing::EaseOut => 1.0 - (1.0 - t).powi(3),
            Easing::EaseInOut => t * t * (3.0 - 2.0 * t),
            Easing::Back => {
                let c = 1.70158;
                let u = t - 1.0;
                1.0 + (c + 1.0) * u * u * u + c * u * u
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignAnim {
    pub kind: AnimKind,
    pub duration_us: Micros,
    #[serde(default)]
    pub easing: Easing,
    /// The gap between one step of layers and the next.
    #[serde(default)]
    pub stagger_us: Micros,
}

impl DesignAnim {
    pub fn new(kind: AnimKind, duration_ms: u64) -> DesignAnim {
        DesignAnim {
            kind,
            duration_us: duration_ms * 1000,
            easing: Easing::EaseInOut,
            stagger_us: 0,
        }
    }

    pub fn with(mut self, easing: Easing, stagger_ms: u64) -> DesignAnim {
        self.easing = easing;
        self.stagger_us = stagger_ms * 1000;
        self
    }
}

/// Where one layer is, mid-animation. Offsets are fractions of the box; `visible` is the part
/// of the layer that is shown as `(left, top, right, bottom)` fractions of the layer (a wipe).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub alpha: f32,
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub visible: (f32, f32, f32, f32),
}

impl Pose {
    pub const SHOWN: Pose = Pose {
        alpha: 1.0,
        dx: 0.0,
        dy: 0.0,
        scale: 1.0,
        visible: (0.0, 0.0, 1.0, 1.0),
    };
}

/// The pose at `shown` (0 hidden, 1 fully there) for an animation kind, already eased.
pub fn pose_at(kind: AnimKind, shown: f32) -> Pose {
    let e = shown;
    let mut p = Pose::SHOWN;
    // Slides travel the box's own width or height again, and fade in over their first third so
    // an edge of the picture never shows a half-drawn layer.
    let edge = (e * 3.0).clamp(0.0, 1.0);
    match kind {
        AnimKind::Cut => {
            p.alpha = if e > 0.0 { 1.0 } else { 0.0 };
        }
        AnimKind::Fade => p.alpha = e.clamp(0.0, 1.0),
        AnimKind::SlideLeft => {
            p.alpha = edge;
            p.dx = -(1.0 - e);
        }
        AnimKind::SlideRight => {
            p.alpha = edge;
            p.dx = 1.0 - e;
        }
        AnimKind::SlideUp => {
            p.alpha = edge;
            p.dy = 1.0 - e;
        }
        AnimKind::SlideDown => {
            p.alpha = edge;
            p.dy = -(1.0 - e);
        }
        AnimKind::WipeLeft => p.visible = (0.0, 0.0, e.clamp(0.0, 1.0), 1.0),
        AnimKind::WipeRight => p.visible = (1.0 - e.clamp(0.0, 1.0), 0.0, 1.0, 1.0),
        AnimKind::WipeUp => p.visible = (0.0, 1.0 - e.clamp(0.0, 1.0), 1.0, 1.0),
        AnimKind::WipeDown => p.visible = (0.0, 0.0, 1.0, e.clamp(0.0, 1.0)),
        AnimKind::Scale => {
            p.alpha = edge;
            p.scale = (0.6 + 0.4 * e).max(0.01);
        }
        AnimKind::Rise => {
            p.alpha = edge;
            p.dy = 0.3 * (1.0 - e);
        }
        AnimKind::Drop => {
            p.alpha = edge;
            p.dy = -0.3 * (1.0 - e);
        }
        AnimKind::ZoomOut => {
            p.alpha = edge;
            p.scale = 1.0 + 0.5 * (1.0 - e);
        }
        AnimKind::Pop => {
            p.alpha = (e * 4.0).clamp(0.0, 1.0);
            p.scale = e.max(0.01);
        }
        AnimKind::SplitH => {
            let h = e.clamp(0.0, 1.0) / 2.0;
            p.visible = (0.5 - h, 0.0, 0.5 + h, 1.0);
        }
        AnimKind::SplitV => {
            let h = e.clamp(0.0, 1.0) / 2.0;
            p.visible = (0.0, 0.5 - h, 1.0, 0.5 + h);
        }
    }
    p
}

/// Which way a design is moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    In,
    Out,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Design {
    pub fields: Vec<DesignField>,
    pub layers: Vec<Layer>,
    /// The box's height over its width.
    pub aspect: f32,
    pub anim_in: DesignAnim,
    pub anim_out: DesignAnim,
}

impl Design {
    /// How many steps of layers there are (at least one).
    pub fn steps(&self) -> u32 {
        self.layers.iter().map(|l| l.step).max().unwrap_or(0) + 1
    }

    /// How long the entrance or the exit takes in all (the last step's start plus its duration).
    pub fn total(&self, dir: Dir) -> Micros {
        let a = match dir {
            Dir::In => self.anim_in,
            Dir::Out => self.anim_out,
        };
        a.duration_us + u64::from(self.steps() - 1) * a.stagger_us
    }

    /// The pose of `layer` `t` after the entrance or the exit began.
    pub fn pose(&self, layer: &Layer, dir: Dir, t: Micros) -> Pose {
        let (a, start) = match dir {
            Dir::In => (
                self.anim_in,
                u64::from(layer.step) * self.anim_in.stagger_us,
            ),
            // The exit runs the steps the other way: the last step goes first.
            Dir::Out => (
                self.anim_out,
                u64::from(self.steps() - 1 - layer.step) * self.anim_out.stagger_us,
            ),
        };
        let local = t.saturating_sub(start) as f32 / a.duration_us.max(1) as f32;
        let progress = if a.kind == AnimKind::Cut {
            if t >= start {
                1.0
            } else {
                0.0
            }
        } else {
            local.clamp(0.0, 1.0)
        };
        let shown = match dir {
            Dir::In => a.easing.apply(progress),
            Dir::Out => 1.0 - a.easing.apply(progress),
        };
        let mut p = pose_at(a.kind, shown);
        // Mix in the layer's own opacity at draw time; a pose never raises it.
        p.alpha = p.alpha.clamp(0.0, 1.0);
        if matches!(a.kind, AnimKind::Cut) && dir == Dir::Out {
            p.alpha = if t >= start { 0.0 } else { 1.0 };
        }
        p
    }

    /// The words of a text layer for these field values.
    pub fn words(&self, t: &TextLayer, values: &BTreeMap<String, String>) -> String {
        let from_field = t.field.as_deref().and_then(|f| {
            values.get(f).cloned().or_else(|| {
                self.fields
                    .iter()
                    .find(|d| d.id == f)
                    .map(|d| d.default.clone())
            })
        });
        let s = from_field.unwrap_or_else(|| t.text.clone());
        if t.uppercase {
            s.to_uppercase()
        } else {
            s
        }
    }

    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !(0.02..=4.0).contains(&self.aspect) {
            out.push("a title box is between 0.02 and 4 times as tall as it is wide".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for l in &self.layers {
            if l.id.trim().is_empty() {
                out.push("a layer needs an id".into());
            } else if !ids.insert(l.id.clone()) {
                out.push(format!("two layers are called '{}'", l.id));
            }
            let r = l.rect;
            if !(r.w > 0.0 && r.h > 0.0) || !(0.0..=1.0).contains(&l.opacity) {
                out.push(format!(
                    "layer '{}' needs a size above zero and opacity 0 to 1",
                    l.id
                ));
            }
            if let LayerKind::Text(t) = &l.kind {
                if !(0.005..=2.0).contains(&t.size) {
                    out.push(format!(
                        "layer '{}': type size is 0.5 to 200 percent of the box height",
                        l.id
                    ));
                }
                if let Some(f) = &t.field {
                    if !self.fields.iter().any(|d| &d.id == f) {
                        out.push(format!(
                            "layer '{}' uses the field '{f}', which does not exist",
                            l.id
                        ));
                    }
                }
                for c in [
                    Some(&t.color),
                    t.shadow.as_ref().map(|s| &s.color),
                    t.outline.as_ref().map(|s| &s.color),
                ]
                .into_iter()
                .flatten()
                {
                    if parse_color(c).is_none() {
                        out.push(format!(
                            "layer '{}': '{c}' is not a colour like #1a2b3c",
                            l.id
                        ));
                    }
                }
            }
            if let LayerKind::Shape(s) = &l.kind {
                match &s.fill {
                    Fill::Solid { color } if parse_color(color).is_none() => out.push(format!(
                        "layer '{}': '{color}' is not a colour like #1a2b3c",
                        l.id
                    )),
                    Fill::Gradient { stops, .. } => {
                        if stops.len() < 2 {
                            out.push(format!(
                                "layer '{}': a gradient needs two or more stops",
                                l.id
                            ));
                        }
                        for (_, c) in stops {
                            if parse_color(c).is_none() {
                                out.push(format!(
                                    "layer '{}': '{c}' is not a colour like #1a2b3c",
                                    l.id
                                ));
                            }
                        }
                    }
                    Fill::Solid { .. } => {}
                }
            }
        }
        let mut fids = std::collections::BTreeSet::new();
        for f in &self.fields {
            if !fids.insert(f.id.clone()) {
                out.push(format!("two fields are called '{}'", f.id));
            }
        }
        for a in [self.anim_in, self.anim_out] {
            if a.duration_us > 5_000_000 || a.stagger_us > 2_000_000 {
                out.push("an animation is at most 5 seconds, a stagger at most 2".into());
            }
        }
        out
    }
}

/// A layer a person can add from the designer's "add a layer" menu: what it is called there and
/// the layer to send with `design_layer_add` (it has no id: the engine numbers it, `text-2`, `circle-1`).
pub fn layer_templates() -> Vec<(&'static str, &'static str, serde_json::Value)> {
    use serde_json::json;
    let rect = |x: f32, y: f32, w: f32, h: f32| json!({"x": x, "y": y, "w": w, "h": h});
    let fill = |c: &str| json!({"kind": "solid", "color": c});
    vec![
        (
            "text",
            "Text",
            json!({"type": "text", "rect": rect(0.1, 0.3, 0.8, 0.4), "text": "Your words",
                "family": "Inter", "bold": true, "size": 0.3, "color": "#ffffff", "fit": "shrink"}),
        ),
        (
            "box",
            "Box",
            json!({"type": "shape", "shape": "rect", "rect": rect(0.1, 0.2, 0.5, 0.6), "fill": fill("#0f172a"), "radius": 0.0}),
        ),
        (
            "rounded-box",
            "Rounded box",
            json!({"type": "shape", "shape": "rect", "rect": rect(0.1, 0.2, 0.5, 0.6), "fill": fill("#1e293b"), "radius": 0.25}),
        ),
        (
            "circle",
            "Circle",
            json!({"type": "shape", "shape": "circle", "rect": rect(0.05, 0.1, 0.3, 0.8), "fill": fill("#38bdf8")}),
        ),
        (
            "line",
            "Line",
            json!({"type": "shape", "shape": "line", "rect": rect(0.1, 0.9, 0.8, 0.04), "fill": fill("#14b8a6")}),
        ),
        (
            "image",
            "Picture",
            json!({"type": "image", "rect": rect(0.05, 0.1, 0.3, 0.8), "path": "", "fit": "contain", "radius": 0.0}),
        ),
    ]
}

/// A design the person saved as a preset of their own (with where it sits by default).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedDesign {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub anchor: crate::bug::Anchor,
    pub margin_pct: f32,
    pub size_pct: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    pub design: Design,
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa` to `[r, g, b, a]`.
pub fn parse_color(s: &str) -> Option<[u8; 4]> {
    let h = s.strip_prefix('#')?;
    let v = |i: usize, n: usize| u8::from_str_radix(h.get(i..i + n)?, 16).ok();
    match h.len() {
        3 => {
            let d = |i: usize| v(i, 1).map(|x| x * 17);
            Some([d(0)?, d(1)?, d(2)?, 255])
        }
        6 => Some([v(0, 2)?, v(2, 2)?, v(4, 2)?, 255]),
        8 => Some([v(0, 2)?, v(2, 2)?, v(4, 2)?, v(6, 2)?]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(id: &str, step: u32) -> Layer {
        Layer {
            id: id.into(),
            rect: LayerRect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            opacity: 1.0,
            step,
            kind: LayerKind::Text(TextLayer {
                field: None,
                text: "x".into(),
                family: "Inter".into(),
                bold: false,
                italic: false,
                size: 0.3,
                color: "#ffffff".into(),
                align: Align::Left,
                letter_spacing: 0.0,
                line_height: 1.15,
                uppercase: false,
                shadow: None,
                outline: None,
                fit: Fit::None,
            }),
        }
    }

    fn design() -> Design {
        Design {
            fields: vec![],
            layers: vec![text("bar", 0), text("words", 1)],
            aspect: 0.2,
            anim_in: DesignAnim::new(AnimKind::SlideLeft, 400).with(Easing::EaseOut, 150),
            anim_out: DesignAnim::new(AnimKind::Fade, 300).with(Easing::Linear, 100),
        }
    }

    #[test]
    fn totals_include_the_stagger() {
        let d = design();
        assert_eq!(d.total(Dir::In), 550_000);
        assert_eq!(d.total(Dir::Out), 400_000);
    }

    #[test]
    fn entrance_staggers_and_exit_runs_the_steps_backwards() {
        let d = design();
        let (bar, words) = (&d.layers[0], &d.layers[1]);
        // 100 ms in: the bar is moving, the words have not started.
        assert!(d.pose(bar, Dir::In, 100_000).dx < 0.0);
        assert_eq!(d.pose(words, Dir::In, 100_000).alpha, 0.0);
        assert!(d.pose(words, Dir::In, 100_000).dx < -0.99);
        // Fully in at the end of the total.
        assert_eq!(d.pose(bar, Dir::In, 550_000), Pose::SHOWN);
        assert_eq!(d.pose(words, Dir::In, 550_000), Pose::SHOWN);
        // On the way out the words go first and the bar waits one stagger.
        assert!(d.pose(words, Dir::Out, 100_000).alpha < 1.0);
        assert_eq!(d.pose(bar, Dir::Out, 100_000).alpha, 1.0);
        assert_eq!(d.pose(bar, Dir::Out, 400_000).alpha, 0.0);
    }

    #[test]
    fn a_cut_has_no_in_between() {
        let mut d = design();
        d.anim_in = DesignAnim::new(AnimKind::Cut, 0);
        d.anim_in.stagger_us = 0;
        assert_eq!(d.pose(&d.layers[0], Dir::In, 0), Pose::SHOWN);
        d.anim_out = DesignAnim::new(AnimKind::Cut, 0);
        assert_eq!(d.pose(&d.layers[0], Dir::Out, 1).alpha, 0.0);
    }

    #[test]
    fn wipes_reveal_from_their_edge() {
        let p = pose_at(AnimKind::WipeLeft, 0.25);
        assert_eq!(p.visible, (0.0, 0.0, 0.25, 1.0));
        let p = pose_at(AnimKind::WipeUp, 0.25);
        assert_eq!(p.visible, (0.0, 0.75, 1.0, 1.0));
    }

    #[test]
    fn every_animation_starts_hidden_and_ends_shown() {
        for (k, name) in ANIM_KINDS {
            let first = pose_at(k, 0.0);
            let hidden = first.alpha <= 0.001
                || first.visible.2 - first.visible.0 <= 0.001
                || first.visible.3 - first.visible.1 <= 0.001
                || first.scale <= 0.02;
            assert!(hidden, "{name} starts shown: {first:?}");
            assert_eq!(pose_at(k, 1.0), Pose::SHOWN, "{name} does not end shown");
        }
    }

    #[test]
    fn the_new_animations_move_the_way_they_say() {
        assert!(pose_at(AnimKind::Rise, 0.5).dy > 0.0);
        assert!(pose_at(AnimKind::Drop, 0.5).dy < 0.0);
        assert!(pose_at(AnimKind::ZoomOut, 0.5).scale > 1.0);
        assert!(pose_at(AnimKind::Pop, 0.5).scale < 1.0);
        assert_eq!(
            pose_at(AnimKind::SplitH, 0.5).visible,
            (0.25, 0.0, 0.75, 1.0)
        );
        assert_eq!(
            pose_at(AnimKind::SplitV, 0.5).visible,
            (0.0, 0.25, 1.0, 0.75)
        );
    }

    #[test]
    fn easings_start_at_zero_and_end_at_one() {
        for (e, _) in EASINGS {
            assert!(e.apply(0.0).abs() < 1e-4, "{e:?}");
            assert!((e.apply(1.0) - 1.0).abs() < 1e-4, "{e:?}");
        }
    }

    #[test]
    fn problems_are_said_in_words() {
        let mut d = design();
        d.layers[1].id = "bar".into();
        if let LayerKind::Text(t) = &mut d.layers[0].kind {
            t.color = "red".into();
            t.field = Some("nope".into());
        }
        let p = d.problems().join("|");
        assert!(p.contains("two layers are called 'bar'"), "{p}");
        assert!(p.contains("is not a colour"), "{p}");
        assert!(p.contains("field 'nope'"), "{p}");
        assert!(design().problems().is_empty());
    }

    #[test]
    fn colours_parse() {
        assert_eq!(parse_color("#fff"), Some([255, 255, 255, 255]));
        assert_eq!(parse_color("#10203040"), Some([16, 32, 48, 64]));
        assert_eq!(parse_color("blue"), None);
    }

    #[test]
    fn a_design_round_trips_through_json() {
        let d = design();
        let j = serde_json::to_string(&d).unwrap();
        assert_eq!(serde_json::from_str::<Design>(&j).unwrap(), d);
    }
}
