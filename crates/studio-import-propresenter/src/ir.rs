//! The importer's own intermediate representation of a presentation. It mirrors the Studio slide
//! model (positions as slide fractions, sizes as fractions of the slide height) so the mapping into
//! `studio-slides` is mechanical, but it has no dependency on it.

use serde::{Deserialize, Serialize};

pub type Rgba = [u8; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
    Justified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoFit {
    /// Draw at the requested size.
    None,
    /// Shrink to fit.
    #[default]
    Shrink,
    /// Shrink or grow to fill.
    Fill,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    /// Fraction of the slide height.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub color: Rgba,
    pub font: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Paragraph {
    pub runs: Vec<Run>,
    pub align: Option<Align>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub color: Rgba,
    /// Fraction of the slide height.
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    pub color: Rgba,
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
}

/// x, y, w, h as fractions of the slide.
pub type Rect = [f32; 4];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextBox {
    pub name: String,
    pub rect: Rect,
    pub paragraphs: Vec<Paragraph>,
    pub valign: VAlign,
    pub autofit: AutoFit,
    pub outline: Option<Outline>,
    pub shadow: Option<Shadow>,
    pub line_height: f32,
    pub padding: f32,
    pub rotation_deg: f32,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Rect,
    RoundRect,
    Ellipse,
    Triangle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub kind: ShapeKind,
    pub rect: Rect,
    pub fill: Option<Rgba>,
    pub stroke: Option<(Rgba, f32)>,
    pub radius: f32,
    pub opacity: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub rect: Rect,
    /// Index into [`Presentation::media`].
    pub media: usize,
    pub opacity: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Element {
    Text(TextBox),
    Shape(Shape),
    Picture(Picture),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Background {
    #[default]
    None,
    Solid {
        color: Rgba,
    },
    Gradient {
        from: Rgba,
        to: Rgba,
        angle: f32,
    },
    /// An image or video from [`Presentation::media`].
    Media {
        media: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    Other,
}

/// A media file a presentation refers to. `bytes` is present when the file was inside the bundle
/// or found next to the library; otherwise the reference is kept and reported as missing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    /// Path as the source file wrote it.
    pub original: String,
    /// File name to use inside the project's media folder (unique within the import).
    pub file_name: String,
    pub kind: MediaKind,
    #[serde(skip)]
    pub bytes: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub name: String,
    pub ms: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Slide {
    pub id: String,
    pub label: String,
    pub background: Background,
    pub elements: Vec<Element>,
    pub notes: String,
    pub transition: Option<Transition>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub color: Option<Rgba>,
    pub slides: Vec<Slide>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    pub id: String,
    pub name: String,
    /// Group ids in play order (a group may repeat).
    pub group_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ccli {
    pub author: String,
    pub artist: String,
    pub title: String,
    pub publisher: String,
    pub copyright_year: u32,
    pub song_number: String,
    pub album: String,
}

impl Ccli {
    pub fn is_empty(&self) -> bool {
        *self == Ccli::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Presentation {
    pub id: String,
    pub name: String,
    pub category: String,
    pub notes: String,
    /// Slide width over height.
    pub aspect: f32,
    pub background: Background,
    pub groups: Vec<Group>,
    pub arrangements: Vec<Arrangement>,
    pub selected_arrangement: Option<String>,
    pub ccli: Ccli,
    pub music_key: String,
    pub media: Vec<MediaItem>,
    /// "pro7", "pro6", "bundle" or "playlist", plus the library-relative file name.
    pub source: String,
}

impl Presentation {
    pub fn slide_count(&self) -> usize {
        self.groups.iter().map(|g| g.slides.len()).sum()
    }
    /// Slides in the selected arrangement's order (or as written when there is none).
    pub fn play_order(&self) -> Vec<&Slide> {
        let arr = self
            .selected_arrangement
            .as_ref()
            .and_then(|id| self.arrangements.iter().find(|a| &a.id == id))
            .or_else(|| self.arrangements.first());
        match arr {
            Some(a) if !a.group_ids.is_empty() => a
                .group_ids
                .iter()
                .filter_map(|gid| self.groups.iter().find(|g| &g.id == gid))
                .flat_map(|g| g.slides.iter())
                .collect(),
            _ => self.groups.iter().flat_map(|g| g.slides.iter()).collect(),
        }
    }
}

/// One item of an imported playlist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlaylistEntry {
    /// Index into the outcome's presentations.
    Presentation {
        index: usize,
        arrangement: Option<String>,
    },
    /// A presentation the playlist names but whose file was not part of the import.
    MissingPresentation {
        name: String,
    },
    Header {
        name: String,
    },
    Other {
        name: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub entries: Vec<PlaylistEntry>,
    /// Nested playlists (ProPresenter folders).
    pub children: Vec<Playlist>,
}
