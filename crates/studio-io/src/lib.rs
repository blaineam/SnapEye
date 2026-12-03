//! Studio's network and device I/O.
//!
//! - [`ndi`]: NDI input and output through the NDI runtime, loaded at run time (never linked or
//!   bundled; see the licensing note in `design/STUDIO.md`).
pub mod ndi;
