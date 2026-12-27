//! The overlay library: lower thirds, banners, tickers, countdown timers, social handles, images
//! and on-screen comments. An overlay is project-level (saved with the project), has fields the
//! operator fills in, comes from a preset, appears and disappears with an animation, and is drawn
//! by the compositor over the program on the outputs it names (like the bug, `crate::bug`). What
//! is on air is runtime state; the edit list keeps the changes so a re-render draws them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::bug::{place_box, Anchor, Outputs, SafeArea};
use crate::scene::{Id, Rect};
use crate::time::Micros;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayKind {
    /// Fields `title` and `subtitle`.
    LowerThird,
    /// Field `text`: a bar of text.
    Banner,
    /// Scrolling `items`.
    Ticker,
    /// A `label` and a time counting down (see `Countdown`).
    Countdown,
    /// Fields `handle` and `platform`.
    Social,
    /// A picture or animation (`image`).
    Image,
    /// A viewer's comment: fields `author`, `text`, `platform`.
    Comment,
    /// A designed title: layers of text, shapes and pictures (see `crate::design`); its fields
    /// are the design's.
    Design,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimKind {
    None,
    Fade,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    Zoom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anim {
    pub kind: AnimKind,
    pub duration_us: Micros,
}

impl Anim {
    pub fn new(kind: AnimKind, duration_us: Micros) -> Anim {
        Anim { kind, duration_us }
    }

    /// `(alpha, dx, dy, scale)` at progress `p` from hidden (0) to fully shown (1).
    fn at(self, p: f32) -> (f32, f32, f32, f32) {
        let p = p.clamp(0.0, 1.0);
        let e = p * p * (3.0 - 2.0 * p);
        let off = (1.0 - e) * 0.15;
        match self.kind {
            AnimKind::None => (if p > 0.0 { 1.0 } else { 0.0 }, 0.0, 0.0, 1.0),
            AnimKind::Fade => (e, 0.0, 0.0, 1.0),
            AnimKind::SlideLeft => (e, -off, 0.0, 1.0),
            AnimKind::SlideRight => (e, off, 0.0, 1.0),
            AnimKind::SlideUp => (e, 0.0, off, 1.0),
            AnimKind::SlideDown => (e, 0.0, -off, 1.0),
            AnimKind::Zoom => (e, 0.0, 0.0, 0.8 + 0.2 * e),
        }
    }
}

/// Where a countdown's clock is: running by itself from when the overlay was shown, or started,
/// paused and reset by the operator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CountState {
    /// Counting from the moment the overlay was shown (what a countdown always did).
    #[default]
    Auto,
    /// Counting since `since` (the engine clock), with `held` already used up before that.
    Running { since: Micros, held: Micros },
    /// Stopped with `held` used up.
    Paused { held: Micros },
}

/// A countdown: from `duration_us` after the overlay is shown, or to a calendar time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Countdown {
    #[serde(default)]
    pub duration_us: Option<Micros>,
    /// Count to this time (seconds since 1970; needs the engine's wall clock).
    #[serde(default)]
    pub until: Option<i64>,
    /// Take the overlay down when it reaches zero (otherwise it holds at 00:00).
    #[serde(default)]
    pub hide_at_zero: bool,
    /// Words shown in place of 00:00 when it reaches zero ("We are live").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zero_text: Option<String>,
    /// Wait for Start when the overlay goes up, instead of counting at once.
    #[serde(default)]
    pub manual_start: bool,
    #[serde(default)]
    pub state: CountState,
}

impl Countdown {
    /// How much of the length has been used at `now` (the overlay was shown at `shown_at`).
    pub fn elapsed(&self, now: Micros, shown_at: Micros) -> Micros {
        match self.state {
            CountState::Auto => now.saturating_sub(shown_at),
            CountState::Running { since, held } => held + now.saturating_sub(since),
            CountState::Paused { held } => held,
        }
    }

    /// Start (or carry on): the clock runs from `now`.
    pub fn start(&mut self, now: Micros, shown_at: Micros) {
        if !matches!(self.state, CountState::Running { .. }) {
            self.state = CountState::Running {
                since: now,
                held: self.elapsed(now, shown_at),
            };
        }
    }

    /// Stop where it is.
    pub fn pause(&mut self, now: Micros, shown_at: Micros) {
        self.state = CountState::Paused {
            held: self.elapsed(now, shown_at),
        };
    }

    /// Back to the full time, stopped (Start runs it).
    pub fn reset(&mut self) {
        self.state = CountState::Paused { held: 0 };
    }

    /// Back to the full time and running now.
    pub fn restart(&mut self, now: Micros) {
        self.state = CountState::Running {
            since: now,
            held: 0,
        };
    }

    /// What the overlay's coming on does to the clock.
    pub fn on_show(&mut self) {
        self.state = if self.manual_start {
            CountState::Paused { held: 0 }
        } else {
            CountState::Auto
        };
    }
}

/// Which way a ticker's words travel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TickerDir {
    /// Right to left, as news does.
    #[default]
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ticker {
    #[serde(default)]
    pub direction: TickerDir,
    pub items: Vec<String>,
    /// How far it scrolls in a second, as a percentage of its width.
    #[serde(default = "speed")]
    pub speed_pct: f32,
}

fn speed() -> f32 {
    12.0
}
fn margin() -> f32 {
    3.0
}
fn size() -> f32 {
    40.0
}
fn one() -> f32 {
    1.0
}

/// The colours and type size a person picks for a banner, ticker, countdown or lower third.
/// Unset, the look of its preset stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OverlayStyle {
    /// The words, `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_color: Option<String>,
    /// The box behind the words, `#rrggbb` (its see-through-ness is the preset's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_color: Option<String>,
    /// How big the words are against the preset's, 0.5 to 2 (1 when unset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_scale: Option<f32>,
}

impl OverlayStyle {
    pub fn is_default(&self) -> bool {
        *self == OverlayStyle::default()
    }
    pub fn scale(&self) -> f32 {
        self.text_scale.unwrap_or(1.0).clamp(0.5, 2.0)
    }
}

/// `#rrggbb` (or `#rgb`) as three bytes; anything else is not a colour.
pub fn parse_hex_colour(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if !h.is_ascii() {
        return None;
    }
    let v = |a: &str| u8::from_str_radix(a, 16).ok();
    match h.len() {
        6 => Some([v(&h[0..2])?, v(&h[2..4])?, v(&h[4..6])?]),
        3 => Some([v(&h[0..1])? * 17, v(&h[1..2])? * 17, v(&h[2..3])? * 17]),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    pub id: Id,
    pub name: String,
    pub kind: OverlayKind,
    /// The preset it started from (a look; the settings below are its own copy).
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    /// A PNG, SVG, WebP or GIF for `image` overlays (or a logo inside another kind).
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub anchor: Anchor,
    #[serde(default = "margin")]
    pub margin_pct: f32,
    /// Width, as a percentage of the canvas width.
    #[serde(default = "size")]
    pub size_pct: f32,
    /// A free place for the box: its left and top as fractions of the frame. Both set, they win
    /// over `anchor` and `margin_pct`; unset (as in older projects), the anchor places it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(default = "one")]
    pub opacity: f32,
    pub anim_in: Anim,
    pub anim_out: Anim,
    /// Take it down by itself this long after it is fully in.
    #[serde(default)]
    pub hold_us: Option<Micros>,
    #[serde(default)]
    pub outputs: Outputs,
    #[serde(default)]
    pub countdown: Option<Countdown>,
    #[serde(default)]
    pub ticker: Option<Ticker>,
    /// The layers and animations of a `design` overlay.
    #[serde(default)]
    pub design: Option<crate::design::Design>,
    /// Text and box colour and text size, when the person changed them.
    #[serde(default, skip_serializing_if = "OverlayStyle::is_default")]
    pub style: OverlayStyle,
    /// The stage (scene) this one belongs to: it is on the picture only while that stage is on
    /// air. Unset it is on every stage ("Show on every stage"). Projects and edit lists from
    /// before stages owned their titles have no such field, and read as unset: everything that
    /// showed on every stage still does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<Id>,
}

impl Overlay {
    /// Whether it shows on every stage (it belongs to none).
    pub fn is_global(&self) -> bool {
        self.scene.is_none()
    }

    /// How long it takes to come on (a design's includes its stagger).
    pub fn in_us(&self) -> Micros {
        self.design.as_ref().map_or(self.anim_in.duration_us, |d| {
            d.total(crate::design::Dir::In)
        })
    }

    /// How long it takes to come off.
    pub fn out_us(&self) -> Micros {
        self.design.as_ref().map_or(self.anim_out.duration_us, |d| {
            d.total(crate::design::Dir::Out)
        })
    }

    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.id.is_empty() {
            out.push("an overlay needs an id".into());
        }
        if self.name.trim().is_empty() {
            out.push("an overlay needs a name".into());
        }
        if !(1.0..=100.0).contains(&self.size_pct) {
            out.push("size is 1 to 100 percent of the width".into());
        }
        if !(0.0..=20.0).contains(&self.margin_pct) {
            out.push("margin is 0 to 20 percent of the width".into());
        }
        if self.x.is_some() != self.y.is_some()
            || [self.x, self.y]
                .iter()
                .flatten()
                .any(|v| !(0.0..=1.0).contains(v))
        {
            out.push("a free position is x and y together, each 0 to 1 of the frame".into());
        }
        if !(0.0..=1.0).contains(&self.opacity) {
            out.push("opacity is 0 to 1".into());
        }
        for a in [self.anim_in, self.anim_out] {
            if a.duration_us > 5_000_000 {
                out.push("an animation is at most 5 seconds".into());
            }
        }
        if self.hold_us.is_some_and(|h| h == 0) {
            out.push("hold must be above zero".into());
        }
        match (self.kind, &self.countdown) {
            (OverlayKind::Countdown, None) => out.push("a countdown needs a countdown time".into()),
            (_, Some(c)) if c.duration_us.is_none() && c.until.is_none() => {
                out.push("a countdown needs a length or a time to count to".into())
            }
            (_, Some(c)) if c.duration_us == Some(0) => {
                out.push("a countdown needs a length above zero".into())
            }
            _ => {}
        }
        if self.kind == OverlayKind::Ticker
            && self.ticker.as_ref().is_none_or(|t| t.items.is_empty())
        {
            out.push("a ticker needs at least one item".into());
        }
        if let Some(t) = &self.ticker {
            if !(1.0..=100.0).contains(&t.speed_pct) {
                out.push("ticker speed is 1 to 100 percent of its width a second".into());
            }
        }
        if let Some(i) = &self.image {
            let ext = i
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !["png", "svg", "webp", "gif"].contains(&ext.as_str()) {
                out.push(format!("'{i}' is not a png, svg, webp or gif"));
            }
        }
        match (&self.kind, &self.design) {
            (OverlayKind::Design, None) => out.push("a designed title needs its design".into()),
            (OverlayKind::Design, Some(d)) => out.extend(d.problems()),
            _ => {}
        }
        // A picture overlay may wait for its picture: it is added first and the file is chosen in its
        // editor. Until then it draws nothing, and showing it is refused in words (`overlay_show`).
        out
    }

    /// Where the overlay's box goes for a canvas and a content shape (`content` is the pixel
    /// size of the rendered text box or picture; its shape is kept).
    pub fn place(&self, canvas: (u32, u32), content: (u32, u32), safe: SafeArea) -> Rect {
        let mut r = place_box(
            self.anchor,
            self.margin_pct,
            self.size_pct,
            canvas,
            content,
            safe,
        );
        // A free place is used exactly (the safe area is where it snaps, not a fence); the box is
        // only kept inside the frame, so a wider box or a narrower output never loses part of it.
        if let (Some(x), Some(y)) = (self.x, self.y) {
            r.x = x.clamp(0.0, (1.0 - r.w).max(0.0));
            r.y = y.clamp(0.0, (1.0 - r.h).max(0.0));
        }
        r
    }
}

/// A built-in look a new overlay can start from.
pub struct OverlayPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: OverlayKind,
}

pub const PRESETS: [OverlayPreset; 9] = [
    OverlayPreset {
        id: "lower-third-classic",
        name: "Lower third",
        kind: OverlayKind::LowerThird,
    },
    OverlayPreset {
        id: "lower-third-minimal",
        name: "Lower third, minimal",
        kind: OverlayKind::LowerThird,
    },
    OverlayPreset {
        id: "banner-top",
        name: "Banner",
        kind: OverlayKind::Banner,
    },
    OverlayPreset {
        id: "ticker-bottom",
        name: "News ticker",
        kind: OverlayKind::Ticker,
    },
    OverlayPreset {
        id: "countdown-corner",
        name: "Countdown",
        kind: OverlayKind::Countdown,
    },
    OverlayPreset {
        id: "countdown-centre",
        name: "Countdown, centre",
        kind: OverlayKind::Countdown,
    },
    OverlayPreset {
        id: "social-handle",
        name: "Social handle",
        kind: OverlayKind::Social,
    },
    OverlayPreset {
        id: "image-corner",
        name: "Image or animation",
        kind: OverlayKind::Image,
    },
    OverlayPreset {
        id: "comment",
        name: "Viewer comment",
        kind: OverlayKind::Comment,
    },
];

impl Overlay {
    /// A new overlay from a preset id (`None` for an unknown preset).
    pub fn from_preset(preset: &str, id: &str, name: &str) -> Option<Overlay> {
        let p = PRESETS.iter().find(|p| p.id == preset)?;
        let ms = |n: u64| n * 1000;
        let (anchor, size, anim_in, anim_out) = match preset {
            "lower-third-classic" => (
                Anchor::BottomLeft,
                38.0,
                Anim::new(AnimKind::SlideLeft, ms(400)),
                Anim::new(AnimKind::SlideLeft, ms(300)),
            ),
            "lower-third-minimal" => (
                Anchor::BottomLeft,
                30.0,
                Anim::new(AnimKind::Fade, ms(300)),
                Anim::new(AnimKind::Fade, ms(300)),
            ),
            "banner-top" => (
                Anchor::TopCenter,
                60.0,
                Anim::new(AnimKind::SlideDown, ms(400)),
                Anim::new(AnimKind::SlideDown, ms(300)),
            ),
            "ticker-bottom" => (
                Anchor::BottomCenter,
                94.0,
                Anim::new(AnimKind::SlideUp, ms(300)),
                Anim::new(AnimKind::SlideUp, ms(300)),
            ),
            "countdown-corner" => (
                Anchor::TopRight,
                14.0,
                Anim::new(AnimKind::Fade, ms(300)),
                Anim::new(AnimKind::Fade, ms(300)),
            ),
            "countdown-centre" => (
                Anchor::TopCenter,
                30.0,
                Anim::new(AnimKind::Zoom, ms(400)),
                Anim::new(AnimKind::Fade, ms(300)),
            ),
            "social-handle" => (
                Anchor::BottomRight,
                22.0,
                Anim::new(AnimKind::SlideRight, ms(350)),
                Anim::new(AnimKind::SlideRight, ms(300)),
            ),
            "image-corner" => (
                Anchor::TopLeft,
                12.0,
                Anim::new(AnimKind::Fade, ms(300)),
                Anim::new(AnimKind::Fade, ms(300)),
            ),
            _ => (
                Anchor::BottomLeft,
                45.0,
                Anim::new(AnimKind::SlideUp, ms(350)),
                Anim::new(AnimKind::Fade, ms(250)),
            ),
        };
        let mut fields = BTreeMap::new();
        let f = |m: &mut BTreeMap<String, String>, k: &str, v: &str| {
            m.insert(k.into(), v.into());
        };
        match p.kind {
            OverlayKind::LowerThird => {
                f(&mut fields, "title", "Name");
                f(&mut fields, "subtitle", "");
            }
            OverlayKind::Banner => f(&mut fields, "text", "Welcome"),
            OverlayKind::Ticker => {}
            OverlayKind::Countdown => f(&mut fields, "label", "Starting in"),
            OverlayKind::Social => {
                f(&mut fields, "handle", "@yourname");
                f(&mut fields, "platform", "");
            }
            OverlayKind::Image => {}
            OverlayKind::Design => {}
            OverlayKind::Comment => {
                f(&mut fields, "author", "");
                f(&mut fields, "text", "");
                f(&mut fields, "platform", "");
            }
        }
        Some(Overlay {
            id: id.into(),
            name: name.into(),
            kind: p.kind,
            preset: Some(preset.into()),
            fields,
            image: None,
            anchor,
            margin_pct: margin(),
            size_pct: size,
            x: None,
            y: None,
            opacity: 1.0,
            anim_in,
            anim_out,
            hold_us: (p.kind == OverlayKind::Comment).then_some(12_000_000),
            outputs: Outputs::default(),
            countdown: (p.kind == OverlayKind::Countdown).then(|| Countdown {
                duration_us: Some(300_000_000),
                ..Countdown::default()
            }),
            ticker: (p.kind == OverlayKind::Ticker).then(|| Ticker {
                direction: TickerDir::default(),
                items: vec!["Welcome to the show".into()],
                speed_pct: speed(),
            }),
            design: None,
            style: Default::default(),
            scene: None,
        })
    }
}

impl Overlay {
    /// A new designed title from a shipped design (`None` for an unknown preset).
    pub fn from_design_preset(preset: &str, id: &str, name: &str) -> Option<Overlay> {
        let p = crate::design_presets::preset(preset)?;
        let design = (p.design)();
        let fields = design
            .fields
            .iter()
            .map(|f| (f.id.clone(), f.default.clone()))
            .collect();
        let mut o = Overlay {
            id: id.into(),
            name: name.into(),
            kind: OverlayKind::Design,
            preset: Some(preset.into()),
            fields,
            image: None,
            anchor: p.anchor,
            margin_pct: p.margin_pct,
            size_pct: p.size_pct,
            x: None,
            y: None,
            opacity: 1.0,
            anim_in: Anim::new(AnimKind::Fade, 0),
            anim_out: Anim::new(AnimKind::Fade, 0),
            hold_us: None,
            outputs: Outputs::default(),
            countdown: None,
            ticker: None,
            design: Some(design),
            style: Default::default(),
            scene: None,
        };
        o.sync_anims();
        Some(o)
    }

    /// Keep the plain animation timings in step with the design's (older readers and the
    /// overlay list show them).
    pub fn sync_anims(&mut self) {
        if let Some(d) = &self.design {
            self.anim_in = Anim::new(AnimKind::Fade, d.total(crate::design::Dir::In));
            self.anim_out = Anim::new(AnimKind::Fade, d.total(crate::design::Dir::Out));
        }
    }
}

/// Where an overlay is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    In,
    Hold,
    Out,
}

/// Which stages are on the picture at an instant, and how far a change between two of them has
/// got. An overlay that belongs to a stage is drawn with that stage's share of the picture: whole
/// while the stage is on air, fading in with a transition into it and out with a transition away
/// from it (whatever the transition's own style; a cut is instant). One that belongs to no stage
/// (shown on every stage) is always whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageView<'a> {
    /// The stage going out, while a transition runs.
    pub from: Option<&'a str>,
    /// The stage on air (the one coming in during a transition).
    pub to: Option<&'a str>,
    /// How far the transition has got, 0 to 1 (1 when none runs).
    pub progress: f32,
}

impl<'a> StageView<'a> {
    /// `scene` on air, nothing moving.
    pub fn settled(scene: Option<&'a str>) -> Self {
        StageView {
            from: None,
            to: scene,
            progress: 1.0,
        }
    }

    /// The share, 0 to 1, of an overlay that belongs to `owner` (`None`: every stage).
    pub fn weight(&self, owner: Option<&str>) -> f32 {
        let Some(owner) = owner else { return 1.0 };
        let p = self.progress.clamp(0.0, 1.0);
        let moving = self.from.is_some() && self.from != self.to && p < 1.0;
        if Some(owner) == self.to {
            if moving {
                p
            } else {
                1.0
            }
        } else if moving && Some(owner) == self.from {
            1.0 - p
        } else {
            0.0
        }
    }
}

/// An overlay to draw on one output, now.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayDraw {
    pub overlay: Overlay,
    pub phase: Phase,
    pub alpha: f32,
    /// Offset from its place, in canvas units (the slide), and a scale about its centre.
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    /// The text to draw, one string per line: lower third `[title, subtitle]`, banner `[text]`,
    /// countdown `[label, "MM:SS"]`, social `[handle, platform]`, comment `[text, author]`.
    pub lines: Vec<String>,
    /// How far a ticker has scrolled, in widths of the overlay (the renderer wraps it).
    pub ticker_scroll: f32,
    /// The ticker's items joined for drawing.
    pub ticker_text: Option<String>,
    pub safe_area: SafeArea,
    /// A design's clock: which way it is moving and how long it has been (microseconds).
    pub design_clock: Option<(crate::design::Dir, Micros)>,
}

impl OverlayDraw {
    pub fn rect(&self, canvas: (u32, u32), content: (u32, u32)) -> Rect {
        self.overlay.place(canvas, content, self.safe_area)
    }
}

/// An overlay on air: since when, and since when it has been coming down.
#[derive(Clone, Copy, Debug)]
pub struct OverlayRt {
    pub shown_at: Micros,
    pub hiding_at: Option<Micros>,
}

pub fn format_clock(us: Micros) -> String {
    let total = us.div_ceil(1_000_000);
    let (h, m, s) = (total / 3600, total % 3600 / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Seconds left on a countdown `shown` ago (`wall` is the engine's wall clock, if known).
pub fn countdown_left(c: &Countdown, elapsed: Micros, wall: Option<i64>) -> Micros {
    match (c.until, wall, c.duration_us) {
        (Some(until), Some(w), _) => (until - w).max(0) as Micros * 1_000_000,
        (_, _, Some(d)) => d.saturating_sub(elapsed),
        _ => 0,
    }
}

impl OverlayRt {
    /// Draw state at `now`, or `None` once it has finished coming down.
    pub fn draw(
        &self,
        o: &Overlay,
        now: Micros,
        wall: Option<i64>,
        safe: SafeArea,
    ) -> Option<OverlayDraw> {
        let t = now.saturating_sub(self.shown_at);
        let (phase, p) = match self.hiding_at {
            Some(h) => {
                let d = now.saturating_sub(h);
                let dur = o.out_us();
                if d >= dur {
                    return None;
                }
                (Phase::Out, 1.0 - d as f32 / dur.max(1) as f32)
            }
            None if t < o.in_us() => (Phase::In, t as f32 / o.in_us().max(1) as f32),
            None => (Phase::Hold, 1.0),
        };
        let anim = if phase == Phase::Out {
            o.anim_out
        } else {
            o.anim_in
        };
        let (a, dx, dy, scale) = if o.kind == OverlayKind::Design {
            (1.0, 0.0, 0.0, 1.0)
        } else {
            anim.at(p)
        };
        let field = |k: &str| o.fields.get(k).cloned().unwrap_or_default();
        let lines = match o.kind {
            OverlayKind::LowerThird => vec![field("title"), field("subtitle")],
            OverlayKind::Banner => vec![field("text")],
            OverlayKind::Ticker | OverlayKind::Image => vec![],
            OverlayKind::Countdown => {
                let left = o.countdown.as_ref().map_or(0, |c| {
                    countdown_left(c, c.elapsed(now, self.shown_at), wall)
                });
                let zero_text = o
                    .countdown
                    .as_ref()
                    .and_then(|c| c.zero_text.clone())
                    .filter(|z| left == 0 && !z.is_empty());
                vec![
                    field("label"),
                    zero_text.unwrap_or_else(|| format_clock(left)),
                ]
            }
            OverlayKind::Social => vec![field("handle"), field("platform")],
            OverlayKind::Comment => vec![field("text"), field("author")],
            OverlayKind::Design => vec![],
        };
        Some(OverlayDraw {
            overlay: o.clone(),
            phase,
            alpha: a * o.opacity,
            dx,
            dy,
            scale,
            lines,
            ticker_scroll: o.ticker.as_ref().map_or(0.0, |k| {
                let s = t as f32 / 1e6 * k.speed_pct / 100.0;
                if k.direction == TickerDir::Right {
                    -s
                } else {
                    s
                }
            }),
            ticker_text: o.ticker.as_ref().map(|k| k.items.join("   •   ")),
            safe_area: safe,
            design_clock: (o.kind == OverlayKind::Design).then(|| match self.hiding_at {
                Some(h) => (crate::design::Dir::Out, now.saturating_sub(h)),
                None => (crate::design::Dir::In, t),
            }),
        })
    }

    /// When it takes itself down, if it does (after its hold, or a countdown reaching zero).
    pub fn auto_hide_at(&self, o: &Overlay, wall: Option<i64>) -> Option<Micros> {
        let held = o.hold_us.map(|h| self.shown_at + o.in_us() + h);
        let zero = o
            .countdown
            .as_ref()
            .filter(|c| c.hide_at_zero)
            .and_then(|c| match c.state {
                // Stopped: it does not run out.
                CountState::Paused { .. } => None,
                CountState::Running { since, held } => Some(since + countdown_left(c, held, wall)),
                CountState::Auto => Some(self.shown_at + countdown_left(c, 0, wall)),
            });
        match (held, zero) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}
