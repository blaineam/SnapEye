//! A VST3 plugin host for Studio.
//!
//! * [`module`] loads a plugin binary and lists its audio effect classes.
//! * [`instance`] runs one plugin in this process (used by the worker, and by tests).
//! * [`remote`] runs it in a separate worker process with the audio passed through shared memory,
//!   which is how the engine uses it: a plugin that crashes or hangs is bypassed and reported and
//!   the stream carries on.
//! * [`scan`] finds installed plugins.
//!
//! The VST 3 SDK is MIT-licensed since version 3.8; the `vst3` crate's bindings are MIT or Apache-2.0.

#![allow(unsafe_op_in_unsafe_fn)]
// The bindings' integer types differ between platforms, so some casts are no-ops on some of them.
#![allow(clippy::unnecessary_cast)]

pub mod instance;
pub mod module;
mod params;
pub mod proto;
pub mod remote;
pub mod scan;
mod stream;

pub use instance::{Instance, ParamDesc};
pub use module::{ClassInfo, Module};
pub use remote::{RemoteHost, RemotePlugin, WindowInfo};
