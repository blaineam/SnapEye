//! Camera control for SnapEye Studio.
//!
//! One [`CameraControl`] trait, many routes to a camera, each reporting what it can do so the UI
//! shows only what a camera has:
//!
//! * [`visca`]: Sony-style VISCA over UDP (VISCA-over-IP) and serial, for broadcast PTZ cameras.
//! * [`onvif`]: ONVIF PTZ and imaging over SOAP with WS-Security.
//! * [`ndi_ptz`]: NDI's PTZ commands, through the NDI runtime that `studio-io` loads.
//! * [`uvc`]: UVC controls through the operating system (Media Foundation on Windows; V4L2 and
//!   AVFoundation back ends are skeletons the platform workers finish).
//! * [`digital`]: the digital zoom/crop fallback for cameras with no optical control.
//!
//! On top: [`motion`] (smooth, speed-limited, eased moves), [`presets`] (shots per scene, recalled
//! by cues) and [`hwmatch`] (colour matching that adjusts the camera first and the picture second).
//! Everything is tested without a camera: [`visca::sim`], [`onvif::sim`] and [`fake`] are
//! protocol simulators that keep state and are used by the tests.

pub mod control;
pub mod digital;
pub mod factory;
pub mod fake;
pub mod http;
pub mod hwmatch;
pub mod motion;
pub mod ndi_ptz;
pub mod onvif;
pub mod presets;
pub mod serial;
pub mod surface;
pub mod uvc;
pub mod v4l2;
pub mod vendor;
pub mod visca;

pub use control::{
    CamError, CameraControl, Capability, Caps, Control, Pose, PtzCaps, Range, Reading,
};
