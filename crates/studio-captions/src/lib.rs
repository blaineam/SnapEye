//! Live captions as pure logic. A recogniser (see `studio-speech`) produces words with times and
//! partial text; this crate turns them into timed caption cues that follow readable-caption rules,
//! writes WebVTT and SRT, and holds cues so they can be delayed to match the program delay.
//! All times are microseconds on the show clock, undelayed unless a function says otherwise.

pub mod cue;
pub mod delay;
pub mod format;
pub mod rules;
pub mod segmenter;

pub use cue::{Cue, Word};
pub use delay::CueBuffer;
pub use rules::Rules;
pub use segmenter::Captioner;
