//! Media clips: video files with their sound, played on a cue (lower-third bumpers, talk clips,
//! countdown videos, walk-in loops). This is the model and the clock; decoding the picture and
//! mixing the sound are the video and audio engines' work, driven from [`crate::studio::Studio`]'s
//! clip state (see `design/STUDIO-PROTOCOL.md`, "Media clips").

use serde::{Deserialize, Serialize};

use crate::scene::Id;
use crate::time::Micros;

/// A file in the project's media pool, with what the host learned about it when it was imported.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: Id,
    pub name: String,
    pub path: String,
    pub duration_us: Micros,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub has_audio: bool,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    /// A small picture of the file (a path or a data URL), made by the host.
    #[serde(default)]
    pub thumbnail: Option<String>,
}

/// What a clip does when it plays to its end (a clip that loops never ends). Written as a string:
/// `hold`, `black`, `previous`, `next_cue` (also `next`) or `scene:<id>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OnEnd {
    /// Keep showing the last frame.
    #[default]
    Hold,
    /// Show black where the clip was.
    Black,
    /// Go back to the scene that was on the program before the clip was taken.
    Previous,
    /// Advance the rundown to the next cue.
    NextCue,
    /// Go to this scene (only while the clip is still on air).
    Scene(Id),
}

impl OnEnd {
    pub fn parse(s: &str) -> Option<OnEnd> {
        Some(match s {
            "hold" => OnEnd::Hold,
            "black" => OnEnd::Black,
            "previous" => OnEnd::Previous,
            "next_cue" | "next" => OnEnd::NextCue,
            _ => OnEnd::Scene(s.strip_prefix("scene:").filter(|i| !i.is_empty())?.into()),
        })
    }

    pub fn as_text(&self) -> String {
        match self {
            OnEnd::Hold => "hold".into(),
            OnEnd::Black => "black".into(),
            OnEnd::Previous => "previous".into(),
            OnEnd::NextCue => "next_cue".into(),
            OnEnd::Scene(id) => format!("scene:{id}"),
        }
    }
}

impl Serialize for OnEnd {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.as_text())
    }
}

impl<'de> Deserialize<'de> for OnEnd {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let t = String::deserialize(d)?;
        OnEnd::parse(&t).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "'{t}' is not hold, black, previous, next_cue or scene:<id>"
            ))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipState {
    Idle,
    Playing,
    Paused,
    Ended,
    /// Asked to play, waiting for the decoder: the clock has not started.
    Preparing,
    /// The decoder failed (see the clip's error): it does not play.
    Error,
}

impl ClipState {
    pub fn name(self) -> &'static str {
        match self {
            ClipState::Idle => "idle",
            ClipState::Playing => "playing",
            ClipState::Paused => "paused",
            ClipState::Ended => "ended",
            ClipState::Preparing => "preparing",
            ClipState::Error => "error",
        }
    }
}

/// What the host's decoder says about a clip: its picture is not ready, ready, or cannot be had.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ClipHealth {
    Preparing,
    /// Also what a clip is taken to be until the host says otherwise.
    #[default]
    Ready,
    Failed(String),
}

/// A command to a clip, from a press or a cue.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MediaCommand {
    /// Play from where it is (from the start when idle or ended).
    Play,
    Pause,
    /// Back to the start, not playing.
    Stop,
    /// Back to the start and playing.
    Restart,
    /// Jump to a position in the file (microseconds), keeping playing or paused.
    Seek {
        position_us: Micros,
    },
    Volume {
        volume: f32,
    },
}

/// What a clip plays: its range of the file and the rules.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipParams {
    pub path: String,
    pub looped: bool,
    pub from: Micros,
    pub to: Micros,
    pub volume: f32,
    pub audio: bool,
    pub on_end: OnEnd,
    pub play_on_take: bool,
}

/// A clip's live state.
#[derive(Clone, Debug)]
pub(crate) struct ClipRt {
    pub state: ClipState,
    /// The position at `since` (while playing) or the position held (otherwise).
    pub pos: Micros,
    pub since: Micros,
    pub volume: Option<f32>,
    pub black: bool,
    pub health: ClipHealth,
    pub error: Option<String>,
    /// The scene that was on the program when this clip's scene was taken (for `Previous`).
    pub taken_from: Option<Id>,
}

impl ClipRt {
    pub fn new() -> Self {
        ClipRt {
            state: ClipState::Idle,
            pos: 0,
            since: 0,
            volume: None,
            black: false,
            health: ClipHealth::Ready,
            error: None,
            taken_from: None,
        }
    }

    /// Where the clip is at `now`.
    pub fn position(&self, p: &ClipParams, now: Micros) -> Micros {
        match self.state {
            ClipState::Idle => p.from,
            ClipState::Paused | ClipState::Ended | ClipState::Preparing | ClipState::Error => {
                self.pos
            }
            ClipState::Playing => {
                let raw = self.pos + now.saturating_sub(self.since);
                if p.looped {
                    let len = (p.to - p.from).max(1);
                    p.from + (raw.saturating_sub(p.from)) % len
                } else {
                    raw.min(p.to)
                }
            }
        }
    }

    /// When a playing, non-looping clip reaches its end, if it has by `now`.
    pub fn ended_at(&self, p: &ClipParams, now: Micros) -> Option<Micros> {
        if self.state != ClipState::Playing || p.looped {
            return None;
        }
        let at = self.since + p.to.saturating_sub(self.pos);
        (at <= now).then_some(at)
    }
}

/// A clip event for whoever follows the clips (the host, a chained cue).
#[derive(Clone, Debug, PartialEq)]
pub struct ClipEvent {
    pub at: Micros,
    pub clip: Id,
    pub kind: ClipEventKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipEventKind {
    Started,
    Paused,
    Stopped,
    Sought,
    /// Played to its end (what `on_end` asked for has been done).
    Ended,
    /// The decoder failed; the clip does not play.
    Failed,
}

/// What the audio engine needs about a clip: a mixer input named with the clip's id.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipAudio {
    pub clip: Id,
    pub playing: bool,
    pub position_us: Micros,
    pub volume: f32,
}

/// What the compositor needs about a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipView {
    pub clip: Id,
    pub path: String,
    pub state: ClipState,
    pub position_us: Micros,
    pub duration_us: Micros,
    /// Show black instead of the picture (ended with `on_end: black`).
    pub black: bool,
    /// Why it cannot play, when `state` is `Error`.
    pub error: Option<String>,
}
