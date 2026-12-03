//! The control surface of one camera and what it reports it can do.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Control {
    Zoom,
    Focus,
    /// Exposure time (shutter).
    Exposure,
    Iris,
    Gain,
    Brightness,
    Contrast,
    Saturation,
    Sharpness,
    /// White balance as a colour temperature in kelvin.
    WhiteBalance,
    WbRedGain,
    WbBlueGain,
    /// Absolute pan and tilt on cameras that expose them as plain controls (UVC).
    Pan,
    Tilt,
}

impl Control {
    pub const ALL: [Control; 14] = [
        Control::Zoom,
        Control::Focus,
        Control::Exposure,
        Control::Iris,
        Control::Gain,
        Control::Brightness,
        Control::Contrast,
        Control::Saturation,
        Control::Sharpness,
        Control::WhiteBalance,
        Control::WbRedGain,
        Control::WbBlueGain,
        Control::Pan,
        Control::Tilt,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Control::Zoom => "Zoom",
            Control::Focus => "Focus",
            Control::Exposure => "Exposure",
            Control::Iris => "Iris",
            Control::Gain => "Gain",
            Control::Brightness => "Brightness",
            Control::Contrast => "Contrast",
            Control::Saturation => "Saturation",
            Control::Sharpness => "Sharpness",
            Control::WhiteBalance => "White balance",
            Control::WbRedGain => "Red gain",
            Control::WbBlueGain => "Blue gain",
            Control::Pan => "Pan",
            Control::Tilt => "Tilt",
        }
    }

    /// Stable id for control surfaces (`zoom`, `wb`, ...).
    pub fn id(self) -> &'static str {
        match self {
            Control::Zoom => "zoom",
            Control::Focus => "focus",
            Control::Exposure => "exposure",
            Control::Iris => "iris",
            Control::Gain => "gain",
            Control::Brightness => "brightness",
            Control::Contrast => "contrast",
            Control::Saturation => "saturation",
            Control::Sharpness => "sharpness",
            Control::WhiteBalance => "wb",
            Control::WbRedGain => "wb_red",
            Control::WbBlueGain => "wb_blue",
            Control::Pan => "pan",
            Control::Tilt => "tilt",
        }
    }

    pub fn from_id(s: &str) -> Option<Control> {
        Control::ALL.into_iter().find(|c| c.id() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub default: f32,
}

impl Range {
    pub fn clamp(&self, v: f32) -> f32 {
        v.clamp(self.min, self.max)
    }

    /// Snap to the step grid and into range.
    pub fn snap(&self, v: f32) -> f32 {
        let v = self.clamp(v);
        if self.step > 0.0 {
            self.clamp(self.min + ((v - self.min) / self.step).round() * self.step)
        } else {
            v
        }
    }

    pub fn contains(&self, v: f32) -> bool {
        (self.min..=self.max).contains(&v)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Capability {
    pub range: Range,
    /// The camera can run this control itself (auto focus, auto exposure, auto white balance).
    pub auto: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtzCaps {
    pub pan_tilt: bool,
    pub zoom: bool,
    /// Moves by speed (a joystick) are supported.
    pub velocity: bool,
    /// Moves to a position are supported.
    pub absolute: bool,
    /// Number of hardware presets (0 = none).
    pub presets: u8,
}

/// What a camera supports. The UI hides everything not listed here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Caps {
    pub controls: BTreeMap<Control, Capability>,
    pub ptz: PtzCaps,
}

impl Caps {
    pub fn supports(&self, c: Control) -> bool {
        self.controls.contains_key(&c)
    }

    pub fn has_auto(&self, c: Control) -> bool {
        self.controls.get(&c).is_some_and(|k| k.auto)
    }

    pub fn range(&self, c: Control) -> Option<Range> {
        self.controls.get(&c).map(|k| k.range)
    }
}

/// A control's current value and whether the camera is running it itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub value: f32,
    pub auto: bool,
}

/// Where the camera points, normalised: pan and tilt -1..1 across the whole travel (0 is
/// straight ahead), zoom 0 (wide) to 1 (tele).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub pan: f32,
    pub tilt: f32,
    pub zoom: f32,
}

impl Pose {
    pub fn distance_inf(&self, o: &Pose) -> f32 {
        (self.pan - o.pan)
            .abs()
            .max((self.tilt - o.tilt).abs())
            .max((self.zoom - o.zoom).abs())
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq)]
pub enum CamError {
    #[error("this camera has no {0} control")]
    Unsupported(&'static str),
    #[error("{what} must be between {min} and {max} (got {got})")]
    OutOfRange {
        what: &'static str,
        min: f32,
        max: f32,
        got: f32,
    },
    #[error("the camera did not answer in time")]
    Timeout,
    #[error("the camera refused the command: {0}")]
    Rejected(String),
    #[error("the camera sent something unexpected: {0}")]
    Protocol(String),
    #[error("could not talk to the camera: {0}")]
    Io(String),
    #[error("the camera is busy")]
    Busy,
    #[error("sign-in to the camera failed")]
    Unauthorized,
}

pub type Result<T> = std::result::Result<T, CamError>;

/// One camera's controls. Every method has a default that says "not supported", so a back end
/// implements only what the camera offers, and [`CameraControl::capabilities`] tells the UI which.
pub trait CameraControl: Send {
    /// Short name for messages ("VISCA 10.0.0.31", "UVC Logitech BRIO").
    fn name(&self) -> String;

    /// Probe what the camera offers. Cheap enough to call when a camera is added.
    fn capabilities(&mut self) -> Result<Caps>;

    fn get(&mut self, _c: Control) -> Result<Reading> {
        Err(CamError::Unsupported("that"))
    }

    /// Set a control to a value in its own units (see [`Caps`] for the range). Turns auto off.
    fn set(&mut self, _c: Control, _value: f32) -> Result<()> {
        Err(CamError::Unsupported("that"))
    }

    fn set_auto(&mut self, _c: Control, _on: bool) -> Result<()> {
        Err(CamError::Unsupported("auto"))
    }

    /// Move at a speed: pan, tilt and zoom each -1..1 (0 stops that axis).
    fn ptz_velocity(&mut self, _pan: f32, _tilt: f32, _zoom: f32) -> Result<()> {
        Err(CamError::Unsupported("pan/tilt/zoom speed"))
    }

    fn ptz_stop(&mut self) -> Result<()> {
        self.ptz_velocity(0.0, 0.0, 0.0)
    }

    fn ptz_goto(&mut self, _pose: Pose) -> Result<()> {
        Err(CamError::Unsupported("pan/tilt/zoom position"))
    }

    fn ptz_position(&mut self) -> Result<Pose> {
        Err(CamError::Unsupported("pan/tilt/zoom position"))
    }

    fn preset_store(&mut self, _slot: u8) -> Result<()> {
        Err(CamError::Unsupported("presets"))
    }

    fn preset_recall(&mut self, _slot: u8) -> Result<()> {
        Err(CamError::Unsupported("presets"))
    }
}
