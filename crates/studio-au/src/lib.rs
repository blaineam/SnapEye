//! Audio Unit hosting for Studio's plug-in chains (macOS; iOS can reuse it later).
//!
//! An [`AuHost`] lists the effect Audio Units on the machine (Apple's built-in ones such as
//! `AUDelay`, `AUGraphicEQ` and `AUDynamicsProcessor`, and any installed AUv3 plug-in, since the
//! Audio Component API serves both) and loads one as a `PluginInstance`: parameters (normalised,
//! so automation works like VST3's), settings save and restore, reported latency.
//!
//! The Audio Unit API is declared by hand against AudioToolbox and CoreFoundation, so there is no
//! build-time dependency on bindings generators. On other platforms this crate is empty.
//!
//! Not here: plug-in editor views (an AUv3's Cocoa view needs the app's window; that is the
//! macOS host's), and running third-party Audio Units in a separate process (AUv3 extensions
//! already run out of process; built-in effects are trusted).

#[cfg(target_os = "macos")]
mod host;
#[cfg(target_os = "macos")]
pub use host::{AuHost, AuPlugin};
