//! The slide model: what a presentation is made of, independent of how it is drawn or shown.
//! Everything is plain data (serde), positions are fractions of the slide (0..1) so the same
//! slide fits any output resolution and aspect.

use serde::{Deserialize, Serialize};

/// Straight-alpha RGBA colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

impl Color {
    pub const WHITE: Color = Color(255, 255, 255, 255);
    pub const BLACK: Color = Color(0, 0, 0, 255);
    pub const CLEAR: Color = Color(0, 0, 0, 0);
    pub fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color(r, g, b, 255)
    }
    /// "#rrggbb" or "#rrggbbaa".
    pub fn parse_hex(s: &str) -> Option<Color> {
        let s = s.trim().trim_start_matches('#');
        let p = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
        match s.len() {
            6 => Some(Color(p(0)?, p(2)?, p(4)?, 255)),
            8 => Some(Color(p(0)?, p(2)?, p(4)?, p(6)?)),
            _ => None,
        }
    }
}

/// A rectangle in slide fractions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const FULL: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

/// Outline around glyphs, in fractions of the slide height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub color: Color,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    pub color: Color,
    /// Offset in fractions of the slide height.
    pub dx: f32,
    pub dy: f32,
    /// Blur radius in fractions of the slide height (box blur).
    #[serde(default)]
    pub blur: f32,
}

/// A run of text with one style. `size` is a fraction of the slide height (0.06 is a 6% line).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default = "default_size")]
    pub size: f32,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default = "white")]
    pub color: Color,
    /// Font family requested by the source deck; the engine uses what it has and reports a
    /// substitution (see [`crate::render::RenderReport`]).
    #[serde(default)]
    pub font: Option<String>,
    /// This run's own outline and shadow; a run without them takes the text box's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<Shadow>,
}

fn default_size() -> f32 {
    0.06
}
fn white() -> Color {
    Color::WHITE
}

impl Run {
    pub fn new(text: impl Into<String>) -> Self {
        Run {
            text: text.into(),
            size: default_size(),
            bold: false,
            italic: false,
            underline: false,
            color: Color::WHITE,
            font: None,
            outline: None,
            shadow: None,
        }
    }
    pub fn sized(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
    pub fn colored(mut self, c: Color) -> Self {
        self.color = c;
        self
    }
}

/// A paragraph: runs plus alignment and a bullet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paragraph {
    pub runs: Vec<Run>,
    #[serde(default)]
    pub align: Option<HAlign>,
    #[serde(default)]
    pub bullet: bool,
    /// Indent level (bullets), each level is 3% of the slide width.
    #[serde(default)]
    pub level: u8,
    /// Line spacing as a multiple of the box's line height (1.0 = as the box says); PowerPoint's
    /// "Line spacing: Multiple 0.9" or an exact point size converted for the first run.
    #[serde(default = "one")]
    pub line_spacing: f32,
    /// Space before and after the paragraph, as fractions of the slide height.
    #[serde(default)]
    pub space_before: f32,
    #[serde(default)]
    pub space_after: f32,
}

impl Default for Paragraph {
    fn default() -> Self {
        Paragraph {
            runs: Vec::new(),
            align: None,
            bullet: false,
            level: 0,
            line_spacing: 1.0,
            space_before: 0.0,
            space_after: 0.0,
        }
    }
}

impl Paragraph {
    pub fn plain(text: impl Into<String>) -> Self {
        Paragraph {
            runs: vec![Run::new(text)],
            ..Default::default()
        }
    }
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// How text that does not fit is handled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoFit {
    /// Draw at the requested size, overflowing the box.
    None,
    /// Shrink all runs by one factor until it fits (never grows past the requested size).
    #[default]
    Shrink,
    /// Shrink or grow so the text fills the box (lyrics).
    Fill,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextBox {
    pub rect: Rect,
    pub paragraphs: Vec<Paragraph>,
    #[serde(default)]
    pub halign: HAlign,
    #[serde(default)]
    pub valign: VAlign,
    #[serde(default)]
    pub autofit: AutoFit,
    #[serde(default)]
    pub outline: Option<Outline>,
    #[serde(default)]
    pub shadow: Option<Shadow>,
    /// Line height multiplier.
    #[serde(default = "line_height")]
    pub line_height: f32,
    /// Inner padding as a fraction of the box width.
    #[serde(default)]
    pub padding: f32,
}

fn line_height() -> f32 {
    1.2
}

impl TextBox {
    pub fn new(rect: Rect, paragraphs: Vec<Paragraph>) -> Self {
        TextBox {
            rect,
            paragraphs,
            halign: HAlign::Center,
            valign: VAlign::Middle,
            autofit: AutoFit::Shrink,
            outline: None,
            shadow: None,
            line_height: 1.2,
            padding: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Rect,
    RoundRect,
    Ellipse,
    /// A line from the top-left to the bottom-right corner of its box.
    Line,
    Triangle,
    /// A line from the bottom-left to the top-right corner of its box.
    LineUp,
    /// A slice of the ellipse: angles in degrees clockwise from twelve o'clock (pie charts).
    Wedge {
        start: f32,
        end: f32,
    },
    /// Any convex four-sided shape: corners clockwise as (x, y) fractions of the box, so
    /// `[x0, y0, x1, y1, x2, y2, x3, y3]` (bars' sides, area-chart slices).
    Quad([f32; 8]),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub kind: ShapeKind,
    pub rect: Rect,
    #[serde(default)]
    pub fill: Option<Color>,
    #[serde(default)]
    pub stroke: Option<(Color, f32)>,
    /// Corner radius as a fraction of the shorter side (round rect).
    #[serde(default)]
    pub radius: f32,
    #[serde(default)]
    pub text: Option<TextBox>,
}

/// Image data lives in the project, base64 in JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageData {
    pub name: String,
    /// PNG or JPEG bytes, base64 (standard alphabet) in the JSON file.
    #[serde(with = "b64")]
    pub bytes: Vec<u8>,
}

mod b64 {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD
            .decode(s)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFit {
    /// Whole picture visible, letterboxed.
    Contain,
    /// Fill the box, cropping the overflow.
    #[default]
    Cover,
    Stretch,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub rect: Rect,
    pub image: ImageData,
    #[serde(default)]
    pub fit: ImageFit,
    #[serde(default = "one")]
    pub opacity: f32,
    /// Part of the picture cut away (PowerPoint's crop), as fractions of the picture's own size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
}

/// Fractions of a picture removed from each side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}
fn one() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Element {
    Text(TextBox),
    Shape(Shape),
    Picture(Picture),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Background {
    Solid {
        color: Color,
    },
    /// Vertical or diagonal two-stop gradient; angle in degrees, 0 = top to bottom.
    Gradient {
        from: Color,
        to: Color,
        angle: f32,
    },
    Image {
        image: ImageData,
        #[serde(default)]
        fit: ImageFit,
    },
    /// A looping video or animated background played by the output (the path or URL is resolved
    /// by the player; the still `fallback` is what static renders and thumbnails use).
    Motion {
        source: String,
        fallback: Color,
    },
}

impl Default for Background {
    fn default() -> Self {
        Background::Solid {
            color: Color::BLACK,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SlideTransition {
    pub kind: TransitionKind,
    #[serde(default)]
    pub ms: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    #[default]
    Cut,
    Fade,
    Push,
    Wipe,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Slide {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub background: Background,
    #[serde(default)]
    pub elements: Vec<Element>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub transition: SlideTransition,
    /// Group name shown in the slide grid (Verse 1, Chorus, Announcements).
    #[serde(default)]
    pub group: String,
    /// Seconds before auto-advancing; None for manual.
    #[serde(default)]
    pub auto_advance_s: Option<f32>,
    /// Entrance and exit animations (see [`crate::anim`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub builds: Vec<crate::anim::Build>,
    /// Render-time only: how each element is drawn right now (set by the show for animated slides).
    #[serde(skip)]
    pub view: Vec<crate::anim::ElementView>,
    /// Render-time only: the current picture of a motion background (set by the show).
    #[serde(skip)]
    pub backdrop: Option<std::sync::Arc<crate::frame::Frame>>,
}

impl Slide {
    pub fn new(id: impl Into<String>) -> Self {
        Slide {
            id: id.into(),
            ..Default::default()
        }
    }
}

/// A deck: an ordered list of slides.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub id: String,
    pub title: String,
    /// Slide aspect, width over height (16:9 = 1.7778).
    #[serde(default = "aspect")]
    pub aspect: f32,
    pub slides: Vec<Slide>,
    /// Where it came from, for the UI ("Imported from pptx; flattened").
    #[serde(default)]
    pub origin: String,
    /// Things the importer could not reproduce, shown to the user instead of hidden.
    #[serde(default)]
    pub warnings: Vec<String>,
    /// What the import kept, approximated and dropped, by area (formatting fidelity report).
    #[serde(default)]
    pub report: Vec<ReportItem>,
    /// Fonts the deck carried inside itself (PowerPoint "embed fonts"), as plain TrueType/OpenType
    /// data, so the deck draws the same on a machine that lacks them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embedded_fonts: Vec<EmbeddedFont>,
}

/// One face of an embedded font.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmbeddedFont {
    pub family: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(with = "b64")]
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    Preserved,
    Approximated,
    Dropped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportItem {
    pub status: ReportStatus,
    /// "Fonts", "Shapes", "Animations"...
    pub area: String,
    pub detail: String,
}
fn aspect() -> f32 {
    16.0 / 9.0
}

/// A song section (verse, chorus...) with its lyrics lines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    /// "v1", "c", "b"... unique within the song.
    pub key: String,
    pub name: String,
    /// Slides of lyrics: each entry is the lines shown at once.
    pub parts: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub authors: Vec<String>,
    /// Licence number (optional) for the song; SnapEye holds no licence for the user.
    #[serde(default)]
    pub ccli_number: Option<String>,
    #[serde(default)]
    pub copyright: String,
    pub sections: Vec<Section>,
    /// Order the sections are sung in (keys). Empty means as written.
    #[serde(default)]
    pub arrangement: Vec<String>,
    #[serde(default)]
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Verse {
    pub book: String,
    pub chapter: u32,
    pub verse: u32,
    pub text: String,
}

/// A saved arrangement of look: background, fonts, sizes, safe area, which text styling.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub name: String,
    pub background: Background,
    pub text_color: Color,
    pub font_scale: f32,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub outline: Option<Outline>,
    #[serde(default)]
    pub shadow: Option<Shadow>,
    /// Fraction of each edge kept clear (title-safe), 0.05 by default.
    #[serde(default = "safe")]
    pub safe_margin: f32,
}
fn safe() -> f32 {
    0.05
}

impl Look {
    pub fn plain(name: &str) -> Self {
        Look {
            name: name.into(),
            background: Background::default(),
            text_color: Color::WHITE,
            font_scale: 1.0,
            bold: true,
            outline: None,
            shadow: Some(Shadow {
                color: Color(0, 0, 0, 200),
                dx: 0.003,
                dy: 0.003,
                blur: 0.004,
            }),
            safe_margin: 0.05,
        }
    }
}

/// One entry in a service playlist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlaylistItem {
    Deck {
        deck: String,
    },
    Song {
        song: String,
    },
    Scripture {
        reference: String,
        translation: String,
    },
    Countdown {
        seconds: u32,
        label: String,
    },
    Message {
        text: String,
    },
    /// A video or audio file played by the player.
    Media {
        path: String,
    },
}

/// The slide kinds the state reports (`kind`) and the neutral label every shell shows (`kindLabel`).
/// Ids are internal and never shown; shells use the label from the state, not one made from the id.
pub const KIND_LABELS: &[(&str, &str)] = &[
    ("announce", "Announcement"),
    ("song", "Song"),
    ("scripture", "Reference"),
    ("deck", "Deck"),
    ("media", "Media"),
    ("countdown", "Countdown"),
];

/// The neutral label for a kind id, or the id itself when it is unknown.
pub fn kind_label(kind: &str) -> &str {
    KIND_LABELS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or(kind, |(_, l)| l)
}

impl PlaylistItem {
    /// The kind id used in the state.
    pub fn kind(&self) -> &'static str {
        match self {
            PlaylistItem::Deck { .. } => "deck",
            PlaylistItem::Song { .. } => "song",
            PlaylistItem::Scripture { .. } => "scripture",
            PlaylistItem::Countdown { .. } => "countdown",
            PlaylistItem::Message { .. } => "announce",
            PlaylistItem::Media { .. } => "media",
        }
    }

    /// The neutral label shells show for this item's kind.
    pub fn kind_label(&self) -> &'static str {
        kind_label(self.kind())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub items: Vec<PlaylistItem>,
}
