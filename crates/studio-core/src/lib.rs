//! SnapEye Studio's platform-neutral engine: sources, scenes, transitions, titles, the rundown,
//! the edit list with EDL and FCPXML export, the project file, and the state/press interface the
//! clients share. Pure logic with no operating-system code, so the same crate builds for Windows,
//! macOS, Linux, iOS, Android and WebAssembly. The compositor, device input and the Studio window
//! are separate work that uses this crate.

pub mod audio_track;
pub mod bug;
pub mod catalog;
pub mod design;
pub mod design_presets;
mod design_press;
pub mod edit;
pub mod editor;
pub mod edl;
pub mod fcpxml;
pub mod keys;
pub mod layout;
pub mod luma;
pub mod media;
pub mod outformat;
pub mod overlay;
pub mod project;
pub mod remote_policy;
pub mod rundown;
pub mod samples;
pub mod scene;
pub mod show;
pub mod studio;
pub mod time;
pub mod title;
pub mod transition;
pub mod ui;

pub use edit::{EditEvent, EditList, Origin};
pub use project::Project;
pub use studio::{SceneChange, SceneTarget, Studio};
pub use ui::{dispatch, Projected, Surface};
