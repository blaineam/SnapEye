//! Objective metrics and deterministic synthetic signals for testing audio clean-up.
//!
//! Everything here is independent of the processors under test (own K-weighting use is the one
//! shared piece, and it is itself cross-checked against the `ebur128` crate in the tests).

#![allow(clippy::needless_range_loop)]

pub mod metrics;
pub mod synth;

pub use metrics::*;
pub use synth::*;
