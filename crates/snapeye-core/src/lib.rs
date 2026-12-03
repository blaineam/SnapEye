//! Platform-neutral model for SnapEye: what can be captured, how it is
//! configured, and the traits each OS backend implements.

pub mod annotate;
pub mod audio;
pub mod backend;
pub mod camera;
pub mod encoder;
pub mod frame_ops;
pub mod game;
pub mod hdr;
pub mod hotkey;
pub mod micclean;
pub mod naming;
pub mod recording;
pub mod replay;
pub mod settings;
pub mod target;
pub mod trim;
pub mod vr;

pub use backend::{
    Capabilities, CaptureBackend, Frame, FullscreenApp, HdrHandling, MonitorInfo, PickMode,
    PickOutcome, Picked, PixelFormat, WindowInfo,
};
pub use settings::Settings;
pub use target::{CaptureTarget, Rect};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("capture is not supported on this platform: {0}")]
    Unsupported(&'static str),
    #[error(
        "a game is running in exclusive fullscreen, which Windows doesn't let any screenshot tool see. \
         Switch the game to borderless (or windowed fullscreen) in its video settings and try again"
    )]
    ExclusiveFullscreen,
    #[error("permission denied or dismissed by the user")]
    PermissionDenied,
    #[error("invalid hotkey: {0}")]
    InvalidHotkey(String),
    #[error("{0}")]
    Backend(String),
}

pub type Result<T> = std::result::Result<T, Error>;
