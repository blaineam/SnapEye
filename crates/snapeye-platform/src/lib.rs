//! Selects the capture backend for the current OS.

use snapeye_core::{
    hotkey::Hotkey, Capabilities, CaptureBackend, CaptureTarget, Error, Frame, Result,
};

pub mod envpath;
pub mod keys;
pub mod keysyms;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(unix)]
pub mod micfeed;
pub mod mp4info;
pub mod openvr_abi;
mod pngdec;
#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::crash_trace;
/// Media glue for Studio's video engine (MP4 writer and reader, cameras, output windows).
#[cfg(windows)]
pub use win::studio_media as studio_win;

#[cfg_attr(any(windows, target_os = "linux"), allow(dead_code))]
/// Placeholder backend that reports nothing supported. Replaced per-OS as
/// real backends land; keeps the workspace building on every platform.
pub struct UnimplementedBackend {
    os: &'static str,
}

impl CaptureBackend for UnimplementedBackend {
    fn name(&self) -> &'static str {
        self.os
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            notes: vec![format!("{} backend not implemented yet", self.os)],
            ..Default::default()
        }
    }

    fn capture_still(&mut self, _target: &CaptureTarget) -> Result<Frame> {
        Err(Error::Unsupported("backend not implemented yet"))
    }
}

pub fn default_backend() -> Box<dyn CaptureBackend> {
    #[cfg(windows)]
    {
        Box::new(win::WindowsBackend::new())
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LinuxBackend::new())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Box::new(UnimplementedBackend {
            os: std::env::consts::OS,
        })
    }
}

/// Registered global shortcuts. Dropping it unregisters them.
pub struct HotkeyListener {
    #[cfg(windows)]
    inner: win::hotkeys::Listener,
    #[cfg(target_os = "linux")]
    inner: linux::Listener,
}

/// The result of waiting for a shortcut.
#[derive(Debug, PartialEq, Eq)]
pub enum HotkeyWait {
    Pressed(u32),
    Timeout,
    /// The listener has stopped; there will be no more.
    Closed,
}

impl HotkeyListener {
    /// Like [`next`](Self::next) but gives up after `limit`, so a caller can notice that the
    /// shortcuts have changed and register new ones.
    pub fn wait(&self, limit: std::time::Duration) -> HotkeyWait {
        #[cfg(windows)]
        {
            use std::sync::mpsc::RecvTimeoutError;
            match self.inner.events.recv_timeout(limit) {
                Ok(id) => HotkeyWait::Pressed(id),
                Err(RecvTimeoutError::Timeout) => HotkeyWait::Timeout,
                Err(RecvTimeoutError::Disconnected) => HotkeyWait::Closed,
            }
        }
        #[cfg(target_os = "linux")]
        {
            use std::sync::mpsc::RecvTimeoutError;
            match self.inner.events.recv_timeout(limit) {
                Ok(id) => HotkeyWait::Pressed(id),
                Err(RecvTimeoutError::Timeout) => HotkeyWait::Timeout,
                Err(RecvTimeoutError::Disconnected) => HotkeyWait::Closed,
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = limit;
            HotkeyWait::Closed
        }
    }

    /// Block until a shortcut fires; returns the id it was registered with.
    /// `None` once the listener has stopped.
    pub fn next(&self) -> Option<u32> {
        #[cfg(windows)]
        {
            self.inner.events.recv().ok()
        }
        #[cfg(target_os = "linux")]
        {
            self.inner.events.recv().ok()
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            None
        }
    }
}

/// Register global shortcuts, each with a caller-chosen id.
pub fn listen_hotkeys(bindings: &[(u32, Hotkey)]) -> Result<HotkeyListener> {
    #[cfg(windows)]
    {
        Ok(HotkeyListener {
            inner: win::hotkeys::listen(bindings)?,
        })
    }
    #[cfg(target_os = "linux")]
    {
        Ok(HotkeyListener {
            inner: linux::listen(bindings)?,
        })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = bindings;
        Err(Error::Unsupported(
            "global hotkeys are not implemented on this platform yet",
        ))
    }
}

/// Whether the desktop can show a tray icon (always on Windows; on Linux there must be a
/// StatusNotifier host, which GNOME lacks without an extension).
pub fn tray_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::tray_available()
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Run `handler` once when the user presses Ctrl+C (or closes the console), instead of
/// letting the process die on the spot. A recording in progress needs this to finish its file.
pub fn on_interrupt(handler: Box<dyn Fn() + Send + Sync>) {
    #[cfg(windows)]
    win::interrupt::install(handler);
    #[cfg(target_os = "linux")]
    linux::install_interrupt(handler);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = handler;
    }
}

/// What a recorded video holds (size, frame rate, length, keyframes, audio tracks).
pub fn inspect_video(path: &std::path::Path) -> Result<snapeye_core::trim::VideoInfo> {
    #[cfg(windows)]
    {
        win::trim::inspect(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(Error::Unsupported(
            "video trimming is not implemented on this platform yet",
        ))
    }
}

/// The picture shown at `time_us` in a recorded video, at full size.
pub fn extract_frame(path: &std::path::Path, time_us: u64) -> Result<snapeye_core::Frame> {
    #[cfg(windows)]
    {
        win::trim::extract_frame(path, time_us)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, time_us);
        Err(Error::Unsupported(
            "taking a picture from a video is not implemented on this platform yet",
        ))
    }
}

/// Write the part of `src` that `plan` selects to `dst`. Copies without re-encoding when the plan says so.
pub fn trim_video(
    src: &std::path::Path,
    dst: &std::path::Path,
    plan: &snapeye_core::trim::TrimPlan,
) -> Result<()> {
    #[cfg(windows)]
    {
        win::trim::trim(src, dst, plan)
    }
    #[cfg(not(windows))]
    {
        let _ = (src, dst, plan);
        Err(Error::Unsupported(
            "video trimming is not implemented on this platform yet",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_reports_nothing_and_errors() {
        // The placeholder itself, so this holds on every OS regardless of
        // which real backend `default_backend` picks.
        let mut b = UnimplementedBackend { os: "test" };
        assert!(!b.capabilities().screen);
        assert!(b
            .capture_still(&CaptureTarget::Screen { monitor: None })
            .is_err());
    }

    #[test]
    fn default_backend_reports_a_name() {
        assert!(!default_backend().name().is_empty());
    }
}
