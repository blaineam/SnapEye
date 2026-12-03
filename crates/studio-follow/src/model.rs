//! Types shared by every follower. The slide model lives in `studio-slides`; the followers only
//! need this minimal view of it: an ordered list of sections, each with lines of text.

use serde::{Deserialize, Serialize};

/// Microseconds on the show clock.
pub type Micros = u64;

/// One recognised word. The recogniser's own timing and confidence, nothing else.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimedWord {
    pub text: String,
    pub start_us: Micros,
    pub end_us: Micros,
    pub confidence: f32,
}

impl TimedWord {
    pub fn new(text: &str, start_us: Micros, end_us: Micros, confidence: f32) -> Self {
        TimedWord {
            text: text.into(),
            start_us,
            end_us,
            confidence,
        }
    }
}

impl From<&studio_captions::Word> for TimedWord {
    fn from(w: &studio_captions::Word) -> Self {
        TimedWord {
            text: w.text.clone(),
            start_us: w.start_us,
            end_us: w.end_us,
            confidence: w.confidence,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SectionKind {
    #[default]
    Verse,
    Chorus,
    PreChorus,
    Bridge,
    Tag,
    Intro,
    Outro,
    Instrumental,
    Other,
}

/// One slide's worth of a song (or a whole song section): what is sung on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub id: String,
    pub kind: SectionKind,
    pub lines: Vec<String>,
    /// Which song this section belongs to. Jumps within a song are cheaper than between songs.
    pub group: u32,
}

impl Section {
    pub fn new(id: &str, kind: SectionKind, group: u32, lines: &[&str]) -> Self {
        Section {
            id: id.into(),
            kind,
            lines: lines.iter().map(|s| s.to_string()).collect(),
            group,
        }
    }
}

/// What `studio-slides` implements so a loaded event can be followed.
pub trait FollowTarget {
    fn follow_sections(&self) -> Vec<Section>;
}

impl FollowTarget for Vec<Section> {
    fn follow_sections(&self) -> Vec<Section> {
        self.clone()
    }
}

/// Where a follower thinks the people on stage are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    pub section: usize,
    pub line: usize,
    pub word: usize,
    /// Probability mass on this line, 0..1.
    pub confidence: f32,
    /// Probability mass on the whole section.
    pub section_confidence: f32,
}

/// A change of committed section, with the evidence behind it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    pub from: Option<usize>,
    pub to: usize,
    pub line: usize,
    pub confidence: f32,
    pub at_us: Micros,
    pub why: String,
}
