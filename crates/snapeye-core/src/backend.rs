use crate::{target::CaptureTarget, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Bgra8,
    Rgba8,
}

/// One captured frame. CPU-side for stills; video paths should prefer
/// backend-native GPU surfaces (see docs/ARCHITECTURE.md, "Game capture").
#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub stride: usize,
    pub data: Vec<u8>,
    /// Monotonic presentation time in microseconds.
    pub pts_us: u64,
}

/// What this backend can do on the current OS/session. The UI greys out
/// anything reported false instead of failing at click time.
#[derive(Debug, Clone, Default)]
pub struct Capabilities {
    pub screen: bool,
    pub window: bool,
    pub region: bool,
    pub video: bool,
    pub system_audio: bool,
    pub microphone: bool,
    pub webcam: bool,
    /// Can register a global hotkey directly (false on Wayland without the
    /// GlobalShortcuts portal; the app then shows the compositor-binding hint).
    pub global_hotkeys: bool,
    pub notes: Vec<String>,
}

pub trait CaptureBackend: Send {
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;
    /// Grab a single still of `target`.
    fn capture_still(&mut self, target: &CaptureTarget) -> Result<Frame>;
}
