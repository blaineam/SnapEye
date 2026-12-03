use serde::{Deserialize, Serialize};

pub type Micros = u64;

/// One recognised word with its time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start_us: Micros,
    pub end_us: Micros,
    pub confidence: f32,
}

/// A caption to show from `start_us` to `end_us`. `text` has one `\n` between lines.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    /// Identifies the utterance. A provisional cue and the final cues that replace it share it.
    pub id: u64,
    pub start_us: Micros,
    pub end_us: Micros,
    pub text: String,
    /// A guess that will be replaced (same `id`) when the recogniser finishes the phrase.
    #[serde(default)]
    pub provisional: bool,
}

impl Cue {
    pub fn duration_us(&self) -> Micros {
        self.end_us.saturating_sub(self.start_us)
    }
    /// The cue moved later by `delay_us`, for a delayed program.
    pub fn shifted(&self, delay_us: Micros) -> Cue {
        Cue {
            start_us: self.start_us + delay_us,
            end_us: self.end_us + delay_us,
            ..self.clone()
        }
    }
    pub fn chars(&self) -> usize {
        self.text.chars().filter(|c| *c != '\n').count()
    }
}
