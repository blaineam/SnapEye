//! SnapEye Studio's video engine: a GPU compositor (wgpu: Metal, Vulkan and Direct3D 12 from one
//! shader) with layers, crops, keys and transitions, the program delay buffer, sources, and
//! ISO and program recording with the re-render path.
//!
//! Everything that can run without a camera or a window is tested on a software adapter in CI.

pub mod autolayout;
pub mod caption;
pub mod capture_source;
pub mod chroma;
pub mod colorstage;
pub mod compositor;
pub mod delay;
pub mod engine;
pub mod frame;
pub mod gpu;
pub mod keyer;
pub mod layout;
pub mod neural;
pub mod outputs;
pub mod program;
pub mod record;
pub mod rerender;
pub mod sources;
pub mod stinger;
pub mod titleraster;

pub use compositor::{pick_key_color, ChromaKey, Compositor, GpuImage, SceneFx};
pub use frame::Frame;
pub use gpu::{gpu_for_tests, Gpu, GpuError, Prefer};

#[cfg(windows)]
pub mod win;
