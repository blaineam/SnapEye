//! The virtual camera and virtual microphone core.
//!
//! SnapEye (the producer process) writes finished pictures into a shared-memory ring ([`ring`]);
//! the per-OS camera source (a Media Foundation source DLL, a CoreMediaIO extension, a
//! PipeWire/v4l2loopback feeder) reads them as the consumer. Everything here is platform neutral
//! and testable without a camera.

pub mod cable;
#[cfg(feature = "cable-out")]
pub mod cable_out;
pub mod capability;
pub mod card;
pub mod compose;
pub mod config;
pub mod controller;
pub mod health;
pub mod platform;
pub mod ring;
pub mod session;
pub mod transform;

pub use config::{Mirror, VcamConfig, VcamFormat};
pub use health::{Health, HealthTracker};
pub use ring::{Consumer, Producer, ReadOutcome, Ring};
pub use session::Session;
