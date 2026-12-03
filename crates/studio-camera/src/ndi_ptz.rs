//! NDI PTZ control. The NDI runtime is loaded by `studio-io` (never linked here); this module
//! defines the small [`NdiPtzApi`] that mirrors NDI's `NDIlib_recv_ptz_*` functions and adapts it
//! to [`CameraControl`]. `studio-io` implements [`NdiPtzApi`] for its receiver handle; tests use
//! [`FakeNdi`].
//!
//! NDI offers commands only: there is no position read-back, so [`NdiPtzCamera`] reports the last
//! position it commanded.

use std::collections::BTreeMap;

use crate::control::*;

/// One method per NDI function; each returns whether the sender accepted the command.
pub trait NdiPtzApi: Send {
    fn is_supported(&mut self) -> bool;
    fn zoom(&mut self, z: f32) -> bool;
    fn zoom_speed(&mut self, s: f32) -> bool;
    fn pan_tilt(&mut self, pan: f32, tilt: f32) -> bool;
    fn pan_tilt_speed(&mut self, pan: f32, tilt: f32) -> bool;
    fn store_preset(&mut self, index: i32) -> bool;
    fn recall_preset(&mut self, index: i32, speed: f32) -> bool;
    fn auto_focus(&mut self) -> bool;
    fn focus(&mut self, v: f32) -> bool;
    fn white_balance_auto(&mut self) -> bool;
    fn white_balance_manual(&mut self, red: f32, blue: f32) -> bool;
    fn exposure_auto(&mut self) -> bool;
    fn exposure_manual(&mut self, level: f32) -> bool;
    fn exposure_manual_v2(&mut self, iris: f32, gain: f32, shutter: f32) -> bool;
}

pub struct NdiPtzCamera<T: NdiPtzApi> {
    api: T,
    name: String,
    pose: Pose,
    wb: (f32, f32),
    ae: (f32, f32, f32),
}

impl<T: NdiPtzApi> NdiPtzCamera<T> {
    pub fn new(api: T, source_name: &str) -> Self {
        NdiPtzCamera {
            api,
            name: source_name.into(),
            pose: Pose::default(),
            wb: (0.5, 0.5),
            ae: (0.5, 0.5, 0.5),
        }
    }

    fn ok(sent: bool) -> Result<()> {
        if sent {
            Ok(())
        } else {
            Err(CamError::Rejected(
                "the NDI source did not take the command".into(),
            ))
        }
    }
}

fn unit() -> Range {
    Range {
        min: 0.0,
        max: 1.0,
        step: 0.0,
        default: 0.5,
    }
}

impl<T: NdiPtzApi> CameraControl for NdiPtzCamera<T> {
    fn name(&self) -> String {
        format!("NDI {}", self.name)
    }

    fn capabilities(&mut self) -> Result<Caps> {
        let mut caps = Caps::default();
        if !self.api.is_supported() {
            return Ok(caps);
        }
        caps.ptz = PtzCaps {
            pan_tilt: true,
            zoom: true,
            velocity: true,
            absolute: true,
            presets: 100,
        };
        let mut add = |c, auto| {
            caps.controls.insert(
                c,
                Capability {
                    range: unit(),
                    auto,
                },
            );
        };
        add(Control::Focus, true);
        add(Control::WbRedGain, true);
        add(Control::WbBlueGain, true);
        add(Control::Exposure, true);
        add(Control::Iris, true);
        add(Control::Gain, true);
        Ok(caps)
    }

    fn set(&mut self, c: Control, v: f32) -> Result<()> {
        if !(0.0..=1.0).contains(&v) {
            return Err(CamError::OutOfRange {
                what: c.label(),
                min: 0.0,
                max: 1.0,
                got: v,
            });
        }
        match c {
            Control::Focus => Self::ok(self.api.focus(v)),
            Control::WbRedGain => {
                self.wb.0 = v;
                Self::ok(self.api.white_balance_manual(self.wb.0, self.wb.1))
            }
            Control::WbBlueGain => {
                self.wb.1 = v;
                Self::ok(self.api.white_balance_manual(self.wb.0, self.wb.1))
            }
            Control::Iris => {
                self.ae.0 = v;
                Self::ok(self.api.exposure_manual_v2(self.ae.0, self.ae.1, self.ae.2))
            }
            Control::Gain => {
                self.ae.1 = v;
                Self::ok(self.api.exposure_manual_v2(self.ae.0, self.ae.1, self.ae.2))
            }
            Control::Exposure => {
                self.ae.2 = v;
                Self::ok(self.api.exposure_manual_v2(self.ae.0, self.ae.1, self.ae.2))
            }
            other => Err(CamError::Unsupported(other.label())),
        }
    }

    fn set_auto(&mut self, c: Control, on: bool) -> Result<()> {
        match (c, on) {
            (Control::Focus, true) => Self::ok(self.api.auto_focus()),
            (Control::WbRedGain | Control::WbBlueGain | Control::WhiteBalance, true) => {
                Self::ok(self.api.white_balance_auto())
            }
            (Control::Exposure | Control::Iris | Control::Gain, true) => {
                Self::ok(self.api.exposure_auto())
            }
            (
                Control::Focus
                | Control::WbRedGain
                | Control::WbBlueGain
                | Control::Exposure
                | Control::Iris
                | Control::Gain,
                false,
            ) => {
                // NDI has no "auto off" command: the next manual value does it.
                let v = match c {
                    Control::WbRedGain => self.wb.0,
                    Control::WbBlueGain => self.wb.1,
                    Control::Iris => self.ae.0,
                    Control::Gain => self.ae.1,
                    Control::Exposure => self.ae.2,
                    _ => 0.5,
                };
                self.set(c, v)
            }
            _ => Err(CamError::Unsupported("auto")),
        }
    }

    fn ptz_velocity(&mut self, pan: f32, tilt: f32, zoom: f32) -> Result<()> {
        let (p, t, z) = (
            pan.clamp(-1.0, 1.0),
            tilt.clamp(-1.0, 1.0),
            zoom.clamp(-1.0, 1.0),
        );
        Self::ok(self.api.pan_tilt_speed(p, t))?;
        Self::ok(self.api.zoom_speed(z))
    }

    fn ptz_goto(&mut self, pose: Pose) -> Result<()> {
        let pose = Pose {
            pan: pose.pan.clamp(-1.0, 1.0),
            tilt: pose.tilt.clamp(-1.0, 1.0),
            zoom: pose.zoom.clamp(0.0, 1.0),
        };
        Self::ok(self.api.pan_tilt(pose.pan, pose.tilt))?;
        Self::ok(self.api.zoom(pose.zoom))?;
        self.pose = pose;
        Ok(())
    }

    fn ptz_position(&mut self) -> Result<Pose> {
        Ok(self.pose)
    }

    fn preset_store(&mut self, slot: u8) -> Result<()> {
        if slot >= 100 {
            return Err(CamError::OutOfRange {
                what: "preset",
                min: 0.0,
                max: 99.0,
                got: f32::from(slot),
            });
        }
        Self::ok(self.api.store_preset(i32::from(slot)))
    }

    fn preset_recall(&mut self, slot: u8) -> Result<()> {
        if slot >= 100 {
            return Err(CamError::OutOfRange {
                what: "preset",
                min: 0.0,
                max: 99.0,
                got: f32::from(slot),
            });
        }
        Self::ok(self.api.recall_preset(i32::from(slot), 1.0))
    }
}

/// What the fake received.
#[derive(Clone, Debug, PartialEq)]
pub enum NdiCall {
    Zoom(f32),
    ZoomSpeed(f32),
    PanTilt(f32, f32),
    PanTiltSpeed(f32, f32),
    StorePreset(i32),
    RecallPreset(i32, f32),
    AutoFocus,
    Focus(f32),
    WbAuto,
    WbManual(f32, f32),
    ExposureAuto,
    ExposureManual(f32),
    ExposureManualV2(f32, f32, f32),
}

/// A fake NDI PTZ sender: records calls, can be unsupported or refuse.
#[derive(Default)]
pub struct FakeNdi {
    pub supported: bool,
    pub refuse: bool,
    /// Shared so a test can read the calls after the fake is moved into an adapter.
    pub calls: std::sync::Arc<std::sync::Mutex<Vec<NdiCall>>>,
    pub presets: BTreeMap<i32, ()>,
}

impl FakeNdi {
    pub fn new() -> FakeNdi {
        FakeNdi {
            supported: true,
            ..FakeNdi::default()
        }
    }

    fn rec(&mut self, c: NdiCall) -> bool {
        if self.refuse {
            return false;
        }
        if let Ok(mut v) = self.calls.lock() {
            v.push(c);
        }
        true
    }
}

impl NdiPtzApi for FakeNdi {
    fn is_supported(&mut self) -> bool {
        self.supported
    }
    fn zoom(&mut self, z: f32) -> bool {
        self.rec(NdiCall::Zoom(z))
    }
    fn zoom_speed(&mut self, s: f32) -> bool {
        self.rec(NdiCall::ZoomSpeed(s))
    }
    fn pan_tilt(&mut self, p: f32, t: f32) -> bool {
        self.rec(NdiCall::PanTilt(p, t))
    }
    fn pan_tilt_speed(&mut self, p: f32, t: f32) -> bool {
        self.rec(NdiCall::PanTiltSpeed(p, t))
    }
    fn store_preset(&mut self, i: i32) -> bool {
        self.presets.insert(i, ());
        self.rec(NdiCall::StorePreset(i))
    }
    fn recall_preset(&mut self, i: i32, s: f32) -> bool {
        self.rec(NdiCall::RecallPreset(i, s))
    }
    fn auto_focus(&mut self) -> bool {
        self.rec(NdiCall::AutoFocus)
    }
    fn focus(&mut self, v: f32) -> bool {
        self.rec(NdiCall::Focus(v))
    }
    fn white_balance_auto(&mut self) -> bool {
        self.rec(NdiCall::WbAuto)
    }
    fn white_balance_manual(&mut self, r: f32, b: f32) -> bool {
        self.rec(NdiCall::WbManual(r, b))
    }
    fn exposure_auto(&mut self) -> bool {
        self.rec(NdiCall::ExposureAuto)
    }
    fn exposure_manual(&mut self, l: f32) -> bool {
        self.rec(NdiCall::ExposureManual(l))
    }
    fn exposure_manual_v2(&mut self, i: f32, g: f32, s: f32) -> bool {
        self.rec(NdiCall::ExposureManualV2(i, g, s))
    }
}
