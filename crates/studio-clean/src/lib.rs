//! Self-tuning audio clean-up for SnapEye Studio (and quick-mode microphone recordings).
//!
//! Our own adaptive DSP from published techniques, pure Rust with no operating-system code. The
//! `Cleanup` chain applies the ticked processors for a feed or the master; see
//! `design/STUDIO-CLEAN.md`.

// DSP loops index several parallel per-bin arrays at once; iterators would be less clear.
#![allow(clippy::needless_range_loop)]

pub mod chain;
pub mod deess;
pub mod dsp;
pub mod ducker;
pub mod dynamics;
pub mod fft;
pub mod gate;
pub mod hum;
pub mod limiter;
pub mod loudness;
#[cfg(feature = "plugin")]
pub mod plugin;
pub mod spectral;
#[cfg(feature = "surface")]
pub mod surface;

pub use chain::{
    Cleanup, Feature, LearnState, LoudnessPreset, MasterSettings, Preset, Role, Settings, Status,
    FEATURES,
};
pub use ducker::{Ducker, Masker};
pub use spectral::SourceKind;
