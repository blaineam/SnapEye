//! The bug: a corner brand mark (a logo, a "LIVE" tag) drawn over the program, not part of any
//! scene. It is project-level (saved with the project), has up to two marks, and each mark says
//! which outputs carry it, so it can be burned into the stream and left off the recording (or the
//! other way round). The compositor draws it per output; this module is the model and the
//! placement maths (see `design/STUDIO-PROTOCOL.md`, "The bug").

use serde::{Deserialize, Serialize};

use crate::scene::{Id, Rect};
use crate::time::Micros;

pub const MAX_MARKS: usize = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
    TopCenter,
    BottomCenter,
    /// The middle of the picture (a title card, an end card).
    Center,
}

impl Anchor {
    pub fn parse(s: &str) -> Option<Anchor> {
        serde_json::from_value(serde_json::Value::String(s.into())).ok()
    }
}

/// A place the program goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    Stream,
    Recording,
    VirtualCamera,
    Ndi,
    Srt,
    /// The operator's own preview.
    Preview,
}

/// Which outputs carry a mark. Everything is on unless said otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outputs {
    #[serde(default = "yes")]
    pub stream: bool,
    #[serde(default = "yes")]
    pub recording: bool,
    #[serde(default = "yes")]
    pub virtual_camera: bool,
    #[serde(default = "yes")]
    pub ndi: bool,
    #[serde(default = "yes")]
    pub srt: bool,
    #[serde(default = "yes")]
    pub preview: bool,
}

impl Default for Outputs {
    fn default() -> Self {
        Outputs {
            stream: true,
            recording: true,
            virtual_camera: true,
            ndi: true,
            srt: true,
            preview: true,
        }
    }
}

impl Outputs {
    pub fn has(&self, o: OutputKind) -> bool {
        match o {
            OutputKind::Stream => self.stream,
            OutputKind::Recording => self.recording,
            OutputKind::VirtualCamera => self.virtual_camera,
            OutputKind::Ndi => self.ndi,
            OutputKind::Srt => self.srt,
            OutputKind::Preview => self.preview,
        }
    }
}

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}
fn margin() -> f32 {
    2.0
}
fn size() -> f32 {
    10.0
}
fn fade() -> Micros {
    300_000
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeArea {
    #[default]
    Off,
    /// Action safe: 3.5% in from every edge.
    Action,
    /// Title safe: 5% in from every edge.
    Title,
}

impl SafeArea {
    pub fn inset(self) -> f32 {
        match self {
            SafeArea::Off => 0.0,
            SafeArea::Action => 0.035,
            SafeArea::Title => 0.05,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub id: Id,
    /// The picture: a path to a PNG, SVG or WebP with transparency.
    pub image: String,
    #[serde(default)]
    pub anchor: Anchor,
    /// Distance from the edges, as a percentage of the canvas width.
    #[serde(default = "margin")]
    pub margin_pct: f32,
    /// Width of the picture, as a percentage of the canvas width.
    #[serde(default = "size")]
    pub size_pct: f32,
    #[serde(default = "one")]
    pub opacity: f32,
    #[serde(default = "fade")]
    pub fade_in_us: Micros,
    #[serde(default = "fade")]
    pub fade_out_us: Micros,
    /// Show only while the host says the show is live (see `Studio::set_live`).
    #[serde(default)]
    pub only_while_live: bool,
    #[serde(default)]
    pub outputs: Outputs,
    /// Whether the mark is up (saved, so a project opens as it was left).
    #[serde(default)]
    pub enabled: bool,
}

impl Mark {
    pub fn new(id: &str, image: &str) -> Mark {
        Mark {
            id: id.into(),
            image: image.into(),
            anchor: Anchor::default(),
            margin_pct: margin(),
            size_pct: size(),
            opacity: 1.0,
            fade_in_us: fade(),
            fade_out_us: fade(),
            only_while_live: false,
            outputs: Outputs::default(),
            enabled: false,
        }
    }

    /// What is wrong with the mark's settings, in words.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.id.is_empty() {
            out.push("a mark needs an id".into());
        }
        let ext = self
            .image
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if self.image.is_empty() || !["png", "svg", "webp"].contains(&ext.as_str()) {
            out.push(format!(
                "'{}' is not a picture with transparency (png, svg or webp)",
                self.image
            ));
        }
        if !(1.0..=50.0).contains(&self.size_pct) {
            out.push("size is 1 to 50 percent of the width".into());
        }
        if !(0.0..=20.0).contains(&self.margin_pct) {
            out.push("margin is 0 to 20 percent of the width".into());
        }
        if !(0.0..=1.0).contains(&self.opacity) {
            out.push("opacity is 0 to 1".into());
        }
        if self.fade_in_us > 5_000_000 || self.fade_out_us > 5_000_000 {
            out.push("a fade is at most 5 seconds".into());
        }
        out
    }

    /// Where the picture goes, in canvas units (0,0 top left to 1,1 bottom right), for a canvas
    /// of `canvas` pixels and a picture of `image` pixels (its shape is kept). Kept inside the
    /// canvas whatever the settings.
    pub fn place(&self, canvas: (u32, u32), image: (u32, u32), safe: SafeArea) -> Rect {
        place_box(
            self.anchor,
            self.margin_pct,
            self.size_pct,
            canvas,
            image,
            safe,
        )
    }

    /// Opacity now: moving from `from` (what it was when it last changed) towards its target.
    pub fn alpha(&self, from: f32, since: Micros, now: Micros) -> f32 {
        let target = if self.enabled { self.opacity } else { 0.0 };
        let dur = if self.enabled {
            self.fade_in_us
        } else {
            self.fade_out_us
        };
        let t = if dur == 0 {
            1.0
        } else {
            (now.saturating_sub(since) as f32 / dur as f32).clamp(0.0, 1.0)
        };
        from + (target - from) * t
    }
}

/// Where a box goes: `size_pct` of the canvas width wide (its shape from `content` pixels), in
/// `anchor`'s corner or centre, `margin_pct` of the width in from the edges and `safe` further,
/// in canvas units, and always inside the canvas.
pub fn place_box(
    anchor: Anchor,
    margin_pct: f32,
    size_pct: f32,
    canvas: (u32, u32),
    image: (u32, u32),
    safe: SafeArea,
) -> Rect {
    let (cw, ch) = (canvas.0.max(1) as f32, canvas.1.max(1) as f32);
    let aspect = image.0.max(1) as f32 / image.1.max(1) as f32;
    let w_px = (size_pct / 100.0 * cw).clamp(1.0, cw);
    let h_px = (w_px / aspect).clamp(1.0, ch);
    let w_px = (h_px * aspect).min(cw);
    let m = margin_pct / 100.0 * cw;
    let (ix, iy) = (safe.inset() * cw, safe.inset() * ch);
    let left = ix + m;
    let right = cw - ix - m - w_px;
    let top = iy + m;
    let bottom = ch - iy - m - h_px;
    let (x, y) = match anchor {
        Anchor::TopLeft => (left, top),
        Anchor::TopRight => (right, top),
        Anchor::BottomLeft => (left, bottom),
        Anchor::BottomRight => (right, bottom),
        Anchor::TopCenter => ((cw - w_px) / 2.0, top),
        Anchor::BottomCenter => ((cw - w_px) / 2.0, bottom),
        Anchor::Center => ((cw - w_px) / 2.0, (ch - h_px) / 2.0),
    };
    let x = x.clamp(0.0, (cw - w_px).max(0.0));
    let y = y.clamp(0.0, (ch - h_px).max(0.0));
    Rect {
        x: x / cw,
        y: y / ch,
        w: w_px / cw,
        h: h_px / ch,
    }
}

/// The project's bug settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BugConfig {
    #[serde(default)]
    pub safe_area: SafeArea,
    #[serde(default)]
    pub marks: Vec<Mark>,
}

impl BugConfig {
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty() && self.safe_area == SafeArea::Off
    }
}

/// A mark to draw on one output, now.
#[derive(Clone, Debug, PartialEq)]
pub struct BugDraw {
    pub mark: Mark,
    pub alpha: f32,
    pub safe_area: SafeArea,
}

impl BugDraw {
    /// Placement for the output's canvas and the picture's own size.
    pub fn rect(&self, canvas: (u32, u32), image: (u32, u32)) -> Rect {
        self.mark.place(canvas, image, self.safe_area)
    }
}
