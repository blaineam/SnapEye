use crate::{
    frame_ops::Placed,
    recording::{RecordOptions, Recording},
    target::{CaptureTarget, Rect},
    Error, Result,
};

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
    /// Can keep the last N seconds in memory and save them on demand.
    pub replay: bool,
    /// Can record one application's sound on its own.
    pub app_audio: bool,
    /// Handles HDR displays (captures them tone-mapped to SDR).
    pub hdr: bool,
    /// Can register a global hotkey directly (false on Wayland without the
    /// GlobalShortcuts portal; the app then shows the compositor-binding hint).
    pub global_hotkeys: bool,
    /// Can capture a VR headset's eyes (SteamVR support exists on this OS; whether
    /// SteamVR is running right now is [`CaptureBackend::vr_status`]).
    pub vr: bool,
    pub notes: Vec<String>,
}

/// A display, in physical pixels of the virtual desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub index: u32,
    pub name: String,
    pub rect: Rect,
    pub primary: bool,
    /// Display scaling, as Windows shows it: 100, 125, 150...
    pub scale_percent: u32,
    /// "Use HDR" is on for this display.
    pub hdr: bool,
    /// Brightness of SDR white on this display (80 unless HDR is on).
    pub sdr_white_nits: u32,
}

/// A top-level window that can be captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: u64,
    pub title: String,
    pub rect: Rect,
    /// Has keyboard focus right now.
    pub active: bool,
}

/// What kind of full-screen application, if any, is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FullscreenApp {
    #[default]
    None,
    /// Full screen but still composed by the desktop (borderless windows, most
    /// modern games, presentations): capturable.
    Composed,
    /// Exclusive fullscreen: the game owns the display and the desktop isn't
    /// composing it, so it can't be captured without hooking the game.
    Exclusive,
}

/// What to do when a display is in HDR mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HdrHandling {
    /// Capture in high dynamic range and tone-map to a normal SDR picture.
    #[default]
    ToneMap,
    /// Ask the system for SDR directly (its own conversion). Mainly for testing.
    SystemSdr,
}

/// What the user is choosing with the on-screen picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickMode {
    /// Drag a rectangle.
    Region,
    /// Point at a window and click.
    Window,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    Region(Rect),
    Window(u64),
    Cancelled,
}

/// The picker's answer, plus the desktop exactly as it looked when picking
/// began, so a region can be cut from what the user saw rather than from a
/// fresh capture that might have changed underneath the overlay.
pub struct PickOutcome {
    pub picked: Picked,
    pub frozen: Vec<Placed>,
}

pub trait CaptureBackend: Send {
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;
    /// Grab a single still of `target`.
    fn capture_still(&mut self, target: &CaptureTarget) -> Result<Frame>;

    /// Start recording `target` to `path` (an `.mp4`). Returns once recording has begun.
    fn start_recording(
        &mut self,
        _target: &CaptureTarget,
        _path: &std::path::Path,
        _options: &RecordOptions,
    ) -> Result<Box<dyn Recording>> {
        Err(Error::Unsupported(
            "video recording is not available on this platform yet",
        ))
    }

    /// Start keeping the last `seconds` of the screen (and sound) in memory, ready to be saved.
    fn start_replay(
        &mut self,
        _target: &CaptureTarget,
        _options: &RecordOptions,
        _seconds: u32,
    ) -> Result<Box<dyn crate::replay::ReplayBuffer>> {
        Err(Error::Unsupported(
            "the replay buffer is not available on this platform yet",
        ))
    }

    /// Applications that are playing sound (or have a window), for recording one app's sound.
    fn audio_apps(&self) -> Vec<crate::recording::AudioAppInfo> {
        Vec::new()
    }

    /// Cameras that can be used for the webcam overlay.
    fn cameras(&self) -> Vec<crate::camera::CameraInfo> {
        Vec::new()
    }

    /// Whether a full-screen application is running, and if so which kind.
    fn fullscreen_app(&self) -> FullscreenApp {
        FullscreenApp::None
    }

    /// Choose how HDR displays are captured. Ignored where there is no HDR.
    fn set_hdr_handling(&mut self, _handling: HdrHandling) {}

    /// Show the on-screen picker (dimmed desktop, drag a region or point at a
    /// window) and wait for the answer.
    fn pick(&mut self, _mode: PickMode) -> Result<PickOutcome> {
        Err(Error::Unsupported(
            "the on-screen picker is not available on this platform yet",
        ))
    }

    /// Displays, left to right. Empty if the backend can't enumerate them.
    fn monitors(&self) -> Vec<MonitorInfo> {
        Vec::new()
    }

    /// Whether SteamVR is running with a headset that can be captured right now.
    fn vr_status(&self) -> crate::vr::VrStatus {
        crate::vr::VrStatus::Unavailable("VR capture is not available on this platform".into())
    }

    /// Capturable windows, top-most first.
    fn windows(&self) -> Vec<WindowInfo> {
        Vec::new()
    }
}
