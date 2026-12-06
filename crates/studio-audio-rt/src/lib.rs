//! The real-time side of Studio's audio: an [`engine::Engine`] that runs the mixer from
//! `studio-audio` with a plugin chain per input and per bus, a program delay that matches the video
//! delay, and multitrack recording. It is driven block by block through [`backend::Backend`], so
//! the same engine runs on WASAPI, CoreAudio, ALSA, or a test harness that feeds it generated audio.

pub mod backend;
pub mod camera_mic;
#[cfg(feature = "cpal")]
pub mod device;
pub mod duplex;
pub mod engine;
pub mod flac;
pub mod hosts;
pub mod inputs;
pub mod program_delay;
pub mod recorder;
pub mod ring;
pub mod stereo_chain;
#[cfg(feature = "vcam-out")]
pub mod vcam_out;
pub mod wav;
