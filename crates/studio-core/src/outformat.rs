//! Output formats: one show, several shapes. The program is drawn once at the project's canvas;
//! an output (the stream, the recording, the virtual camera, NDI, SRT, the preview) can be another
//! shape cut out of it: vertical, square, portrait or a size of your own, taking the middle, a
//! rectangle the operator drew, or following a camera or whatever is on top. The compositor does
//! the cutting; this is the model, saved in the project and in presets.

use serde::{Deserialize, Serialize};

use crate::bug::OutputKind;
use crate::scene::{Id, Rect};

pub const OUTPUT_NAMES: [&str; 6] = ["stream", "recording", "vcam", "ndi", "srt", "preview"];

/// The output a name stands for (`stream`, `recording`, `vcam`, `ndi`, `srt`, `preview`).
pub fn parse_output(s: &str) -> Option<OutputKind> {
    Some(match s {
        "stream" => OutputKind::Stream,
        "recording" => OutputKind::Recording,
        "vcam" => OutputKind::VirtualCamera,
        "ndi" => OutputKind::Ndi,
        "srt" => OutputKind::Srt,
        "preview" => OutputKind::Preview,
        _ => return None,
    })
}

pub fn output_name(o: OutputKind) -> &'static str {
    match o {
        OutputKind::Stream => "stream",
        OutputKind::Recording => "recording",
        OutputKind::VirtualCamera => "vcam",
        OutputKind::Ndi => "ndi",
        OutputKind::Srt => "srt",
        OutputKind::Preview => "preview",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasPreset {
    /// 16:9, 1920 x 1080.
    Wide,
    /// 9:16, 1080 x 1920 (phones, shorts, reels).
    Vertical,
    /// 1:1, 1080 x 1080.
    Square,
    /// 4:5, 1080 x 1350 (feed posts).
    Portrait,
}

impl CanvasPreset {
    pub fn parse(s: &str) -> Option<CanvasPreset> {
        Some(match s.trim() {
            "16:9" | "wide" => CanvasPreset::Wide,
            "9:16" | "vertical" => CanvasPreset::Vertical,
            "1:1" | "square" => CanvasPreset::Square,
            "4:5" | "portrait" => CanvasPreset::Portrait,
            _ => return None,
        })
    }

    pub fn size(self) -> (u32, u32) {
        match self {
            CanvasPreset::Wide => (1920, 1080),
            CanvasPreset::Vertical => (1080, 1920),
            CanvasPreset::Square => (1080, 1080),
            CanvasPreset::Portrait => (1080, 1350),
        }
    }
}

/// Which part of the program an output shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Crop {
    Center,
    /// A rectangle in canvas units (0 to 1).
    Manual {
        rect: Rect,
    },
    /// Follow where this source is in the scene on air.
    FollowSource {
        id: Id,
    },
    /// Follow the topmost visible layer of the scene on air.
    FollowProgram,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputFormat {
    pub width: u32,
    pub height: u32,
    /// The preset it came from, when it did.
    #[serde(default)]
    pub preset: Option<CanvasPreset>,
    pub crop: Crop,
    /// How quickly a following window catches up each tick: 1 jumps, 0.1 glides.
    #[serde(default = "speed")]
    pub follow_speed: f32,
}

fn speed() -> f32 {
    0.12
}

impl OutputFormat {
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !(16..=7680).contains(&self.width) || !(16..=7680).contains(&self.height) {
            out.push("a size is 16 to 7680 pixels each way".into());
        }
        if !(0.01..=1.0).contains(&self.follow_speed) {
            out.push("follow speed is 0.01 to 1".into());
        }
        if let Crop::Manual { rect } = &self.crop {
            let ok = rect.w > 0.0
                && rect.h > 0.0
                && rect.x >= 0.0
                && rect.y >= 0.0
                && rect.x + rect.w <= 1.0001
                && rect.y + rect.h <= 1.0001;
            if !ok {
                out.push("the rectangle must be inside the picture (0 to 1)".into());
            }
        }
        out
    }
}
