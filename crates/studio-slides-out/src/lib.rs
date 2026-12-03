//! Concrete presentation outputs. The traits and rendering are in `studio-slides`; this crate
//! owns everything that touches a network or a device.

pub mod airplay;
pub mod browser;
pub mod cast;
pub mod cast_auth;
#[cfg(windows)]
pub mod display;
pub mod engine;
pub mod mdns;
pub mod ndi;
pub mod source;
pub mod video_motion;
pub mod ws;
