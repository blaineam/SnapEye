//! SnapEye Studio presentation mode: the slide, song and reference-text model, the layout and text
//! engine that draws a slide deterministically, importers (PowerPoint, PDF, OpenLyrics, plain
//! text, reference text), the show state machine and the output/Cast/browser plumbing. Pure Rust with
//! no operating-system code in the model and engine, so it builds for every target including
//! WebAssembly (the `net` and `cast` modules are native-only).

pub mod anim;
pub mod chart;
pub mod detect;
pub mod frame;
pub mod host;
pub mod import;
pub mod model;
pub mod motion;
pub mod output;
pub mod project;
pub mod render;
pub mod scripture;
pub mod show;
pub mod songs;

pub use frame::Frame;
pub use model::*;
