//! A native window to host a plug-in's editor, so the engine's `open_editor(parent)` has a parent
//! to attach to. Windows implementation first (an `HWND`); the app's own Studio window can pass
//! its own handle instead, this is for standalone editor windows and for tests.
//!
//! The window belongs to the thread that creates it; that thread must pump messages (the app's
//! event loop does, tests call [`EditorWindow::pump`]).

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::EditorWindow;

#[cfg(all(unix, not(target_os = "macos")))]
mod x11;
#[cfg(all(unix, not(target_os = "macos")))]
pub use x11::EditorWindow;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{gui_available, EditorWindow};
