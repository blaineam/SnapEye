//! Autopilot for presentation mode: the slides follow what the people on stage actually do.
//! Pure Rust, no I/O: recognisers, slides and the show clock plug in from outside.

pub mod align;
pub mod controller;
pub mod embed;
pub mod follower;
pub mod lead;
pub mod model;
pub mod partial;
pub mod replay;
pub mod scripture;
pub mod sim;
pub mod song;
pub mod speech;
pub mod teleprompter;
pub mod text;

pub use follower::Follower;
pub use model::*;
