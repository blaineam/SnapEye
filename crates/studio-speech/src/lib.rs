//! Spoken standby and resume: a [`studio_auto::Recogniser`] backed by Vosk.
//!
//! Vosk (Apache-2.0) is loaded at run time from a library the user installs, with a model the user
//! downloads; neither is bundled. Recognition is limited to the configured phrases (a Vosk
//! grammar), runs entirely on this machine, and uses no pretrained wake-word model: the
//! attention word is just the first word of each phrase in the grammar.

pub mod audio;
pub mod captions;
pub mod live;
pub mod standby;
pub mod vosk;

pub use vosk::{CaptionRecogniser, Heard, Vosk, VoskError, VoskRecogniser};
