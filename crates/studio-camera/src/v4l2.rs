//! V4L2 (Linux webcam) controls.
//!
//! The mapping from [`Control`] to V4L2 controls, ranges, auto switches and pan/tilt/zoom lives here
//! and runs on any OS against a [`V4l2Io`]; [`FakeV4l2`] is a device in memory for tests. The real
//! device ([`dev::V4l2Device`], Linux only) is three `ioctl`s (`VIDIOC_QUERYCTRL`, `G_CTRL`, `S_CTRL`),
//! with request numbers built by [`ioc`] and checked against the kernel header values in tests.
//! A real webcam is the one thing CI cannot offer; see `design/STUDIO-CAMERA.md`.

use std::collections::BTreeMap;

use crate::control::*;
use crate::uvc::{v4l2_auto_cid, v4l2_cid};

pub const TYPE_INTEGER: u32 = 1;
pub const TYPE_BOOLEAN: u32 = 2;
pub const TYPE_MENU: u32 = 3;

pub const CID_PAN_SPEED: u32 = 0x009a_0900 + 32;
pub const CID_TILT_SPEED: u32 = 0x009a_0900 + 33;
pub const CID_ZOOM_CONTINUOUS: u32 = 0x009a_0900 + 15;
/// `V4L2_EXPOSURE_MANUAL` and `V4L2_EXPOSURE_APERTURE_PRIORITY`.
pub const EXPOSURE_MANUAL: i32 = 1;
pub const EXPOSURE_AUTO: i32 = 3;

/// `_IOC` from `asm-generic/ioctl.h` (x86, Arm and RISC-V Linux share it).
pub const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | nr as u32
}
pub const IOC_READ_WRITE: u32 = 3;
pub const VIDIOC_QUERYCTRL: u32 = ioc(IOC_READ_WRITE, b'V', 36, 68);
pub const VIDIOC_G_CTRL: u32 = ioc(IOC_READ_WRITE, b'V', 27, 8);
pub const VIDIOC_S_CTRL: u32 = ioc(IOC_READ_WRITE, b'V', 28, 8);

/// What `VIDIOC_QUERYCTRL` says about one control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CtrlInfo {
    pub kind: u32,
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub default: i32,
    pub disabled: bool,
}

/// The three calls a V4L2 device needs.
pub trait V4l2Io: Send {
    /// `None` when the device has no such control.
    fn query(&mut self, id: u32) -> Result<Option<CtrlInfo>>;
    fn get(&mut self, id: u32) -> Result<i32>;
    fn set(&mut self, id: u32, value: i32) -> Result<()>;
}

pub struct V4l2Camera<I: V4l2Io> {
    io: I,
    name: String,
    caps: Option<Caps>,
}

impl<I: V4l2Io> V4l2Camera<I> {
    pub fn new(io: I, name: &str) -> Self {
        V4l2Camera {
            io,
            name: name.into(),
            caps: None,
        }
    }

    pub fn io(&mut self) -> &mut I {
        &mut self.io
    }

    fn info(&mut self, id: u32) -> Result<Option<CtrlInfo>> {
        Ok(self.io.query(id)?.filter(|i| !i.disabled))
    }

    fn range_of(i: &CtrlInfo) -> Range {
        Range {
            min: i.min as f32,
            max: i.max as f32,
            step: i.step.max(1) as f32,
            default: i.default as f32,
        }
    }

    fn auto_on(c: Control, v: i32) -> bool {
        match c {
            Control::Exposure => v == EXPOSURE_AUTO,
            _ => v != 0,
        }
    }

    fn auto_value(c: Control, on: bool) -> i32 {
        match (c, on) {
            (Control::Exposure, true) => EXPOSURE_AUTO,
            (Control::Exposure, false) => EXPOSURE_MANUAL,
            (_, on) => on as i32,
        }
    }

    fn cid(c: Control) -> Result<u32> {
        v4l2_cid(c).ok_or(CamError::Unsupported(c.label()))
    }

    fn speed(&mut self, id: u32, v: f32) -> Result<()> {
        let info = self.info(id)?.ok_or(CamError::Unsupported("speed"))?;
        let top = if v >= 0.0 { info.max } else { info.min };
        self.io
            .set(id, (top as f32 * v.abs().min(1.0)).round() as i32)
    }
}

impl<I: V4l2Io> CameraControl for V4l2Camera<I> {
    fn name(&self) -> String {
        format!("V4L2 {}", self.name)
    }

    fn capabilities(&mut self) -> Result<Caps> {
        if let Some(c) = &self.caps {
            return Ok(c.clone());
        }
        let mut controls = BTreeMap::new();
        for c in Control::ALL {
            if matches!(c, Control::Pan | Control::Tilt) {
                continue;
            }
            let Some(id) = v4l2_cid(c) else { continue };
            let Some(info) = self.info(id)? else { continue };
            if info.kind != TYPE_INTEGER {
                continue;
            }
            let auto = match v4l2_auto_cid(c) {
                Some(a) => self.info(a)?.is_some(),
                None => false,
            };
            controls.insert(
                c,
                Capability {
                    range: Self::range_of(&info),
                    auto,
                },
            );
        }
        let pan = self.info(v4l2_cid(Control::Pan).unwrap_or(0))?;
        let tilt = self.info(v4l2_cid(Control::Tilt).unwrap_or(0))?;
        let pan_speed = self.info(CID_PAN_SPEED)?;
        let tilt_speed = self.info(CID_TILT_SPEED)?;
        let zoom_speed = self.info(CID_ZOOM_CONTINUOUS)?;
        let zoom = controls.contains_key(&Control::Zoom);
        let ptz = PtzCaps {
            pan_tilt: (pan.is_some() && tilt.is_some())
                || (pan_speed.is_some() && tilt_speed.is_some()),
            zoom: zoom || zoom_speed.is_some(),
            velocity: pan_speed.is_some() || tilt_speed.is_some() || zoom_speed.is_some(),
            absolute: (pan.is_some() && tilt.is_some()) || zoom,
            presets: 0,
        };
        let caps = Caps { controls, ptz };
        self.caps = Some(caps.clone());
        Ok(caps)
    }

    fn get(&mut self, c: Control) -> Result<Reading> {
        let id = Self::cid(c)?;
        self.info(id)?.ok_or(CamError::Unsupported(c.label()))?;
        let value = self.io.get(id)? as f32;
        let auto = match v4l2_auto_cid(c) {
            Some(a) if self.info(a)?.is_some() => Self::auto_on(c, self.io.get(a)?),
            _ => false,
        };
        Ok(Reading { value, auto })
    }

    fn set(&mut self, c: Control, value: f32) -> Result<()> {
        let caps = self.capabilities()?;
        let cap = caps
            .controls
            .get(&c)
            .ok_or(CamError::Unsupported(c.label()))?;
        if !cap.range.contains(value) {
            return Err(CamError::OutOfRange {
                what: c.label(),
                min: cap.range.min,
                max: cap.range.max,
                got: value,
            });
        }
        // Absolute values only take effect with the automatic mode off.
        if cap.auto {
            if let Some(a) = v4l2_auto_cid(c) {
                self.io.set(a, Self::auto_value(c, false))?;
            }
        }
        self.io.set(Self::cid(c)?, cap.range.snap(value) as i32)
    }

    fn set_auto(&mut self, c: Control, on: bool) -> Result<()> {
        let caps = self.capabilities()?;
        if !caps.has_auto(c) {
            return Err(CamError::Unsupported("auto"));
        }
        let a = v4l2_auto_cid(c).ok_or(CamError::Unsupported("auto"))?;
        self.io.set(a, Self::auto_value(c, on))
    }

    fn ptz_velocity(&mut self, pan: f32, tilt: f32, zoom: f32) -> Result<()> {
        let caps = self.capabilities()?;
        if !caps.ptz.velocity {
            return Err(CamError::Unsupported("pan/tilt/zoom speed"));
        }
        if self.info(CID_PAN_SPEED)?.is_some() {
            self.speed(CID_PAN_SPEED, pan)?;
        }
        if self.info(CID_TILT_SPEED)?.is_some() {
            self.speed(CID_TILT_SPEED, tilt)?;
        }
        if self.info(CID_ZOOM_CONTINUOUS)?.is_some() {
            self.speed(CID_ZOOM_CONTINUOUS, zoom)?;
        }
        Ok(())
    }

    fn ptz_goto(&mut self, pose: Pose) -> Result<()> {
        let caps = self.capabilities()?;
        if !caps.ptz.absolute {
            return Err(CamError::Unsupported("pan/tilt/zoom position"));
        }
        let lerp =
            |t: f32, i: &CtrlInfo| (i.min as f32 + t * (i.max - i.min) as f32).round() as i32;
        let pan = v4l2_cid(Control::Pan).unwrap_or(0);
        let tilt = v4l2_cid(Control::Tilt).unwrap_or(0);
        if let (Some(p), Some(t)) = (self.info(pan)?, self.info(tilt)?) {
            self.io
                .set(pan, lerp((pose.pan.clamp(-1.0, 1.0) + 1.0) / 2.0, &p))?;
            self.io
                .set(tilt, lerp((pose.tilt.clamp(-1.0, 1.0) + 1.0) / 2.0, &t))?;
        }
        if caps.controls.contains_key(&Control::Zoom) {
            let id = Self::cid(Control::Zoom)?;
            if let Some(z) = self.info(id)? {
                self.io.set(id, lerp(pose.zoom.clamp(0.0, 1.0), &z))?;
            }
        }
        Ok(())
    }

    fn ptz_position(&mut self) -> Result<Pose> {
        let caps = self.capabilities()?;
        if !caps.ptz.absolute {
            return Err(CamError::Unsupported("pan/tilt/zoom position"));
        }
        let unlerp = |v: i32, i: &CtrlInfo| {
            if i.max > i.min {
                (v - i.min) as f32 / (i.max - i.min) as f32
            } else {
                0.0
            }
        };
        let mut p = Pose::default();
        let pan = v4l2_cid(Control::Pan).unwrap_or(0);
        let tilt = v4l2_cid(Control::Tilt).unwrap_or(0);
        if let (Some(pi), Some(ti)) = (self.info(pan)?, self.info(tilt)?) {
            p.pan = unlerp(self.io.get(pan)?, &pi) * 2.0 - 1.0;
            p.tilt = unlerp(self.io.get(tilt)?, &ti) * 2.0 - 1.0;
        }
        let zid = Self::cid(Control::Zoom)?;
        if let Some(zi) = self.info(zid)? {
            p.zoom = unlerp(self.io.get(zid)?, &zi);
        }
        Ok(p)
    }
}

/// A V4L2 device in memory: controls with ranges, a log of every `set`, and the driver's habit
/// of ignoring absolute exposure while auto exposure is on.
#[derive(Default)]
pub struct FakeV4l2 {
    pub controls: BTreeMap<u32, (CtrlInfo, i32)>,
    pub log: Vec<(u32, i32)>,
    pub fail_next: Option<CamError>,
}

impl FakeV4l2 {
    pub fn add(&mut self, id: u32, kind: u32, min: i32, max: i32, step: i32, default: i32) {
        self.controls.insert(
            id,
            (
                CtrlInfo {
                    kind,
                    min,
                    max,
                    step,
                    default,
                    disabled: false,
                },
                default,
            ),
        );
    }

    /// A typical UVC webcam as the `uvcvideo` driver shows it.
    pub fn webcam() -> FakeV4l2 {
        let mut f = FakeV4l2::default();
        let (base, cam) = (0x0098_0900u32, 0x009a_0900u32);
        f.add(base, TYPE_INTEGER, 0, 255, 1, 128); // brightness
        f.add(base + 1, TYPE_INTEGER, 0, 255, 1, 128); // contrast
        f.add(base + 2, TYPE_INTEGER, 0, 255, 1, 128); // saturation
        f.add(base + 12, TYPE_BOOLEAN, 0, 1, 1, 1); // auto white balance
        f.add(base + 19, TYPE_INTEGER, 0, 255, 1, 0); // gain
        f.add(base + 24, TYPE_INTEGER, 0, 255, 1, 128); // sharpness
        f.add(base + 26, TYPE_INTEGER, 2800, 6500, 1, 4600); // white balance temperature
        f.add(cam + 1, TYPE_MENU, 0, 3, 1, 3); // exposure auto
        f.add(cam + 2, TYPE_INTEGER, 3, 2047, 1, 250); // exposure absolute
        f.add(cam + 10, TYPE_INTEGER, 0, 250, 5, 0); // focus absolute
        f.add(cam + 12, TYPE_BOOLEAN, 0, 1, 1, 1); // focus auto
        f.add(cam + 13, TYPE_INTEGER, 100, 500, 1, 100); // zoom absolute
        f
    }
}

impl V4l2Io for FakeV4l2 {
    fn query(&mut self, id: u32) -> Result<Option<CtrlInfo>> {
        if let Some(e) = self.fail_next.take() {
            return Err(e);
        }
        Ok(self.controls.get(&id).map(|c| c.0))
    }

    fn get(&mut self, id: u32) -> Result<i32> {
        self.controls
            .get(&id)
            .map(|c| c.1)
            .ok_or_else(|| CamError::Io("EINVAL".into()))
    }

    fn set(&mut self, id: u32, value: i32) -> Result<()> {
        let auto_exposure = self.controls.get(&(0x009a_0900 + 1)).map(|c| c.1);
        let c = self
            .controls
            .get_mut(&id)
            .ok_or_else(|| CamError::Io("EINVAL".into()))?;
        if value < c.0.min || value > c.0.max {
            return Err(CamError::Io("ERANGE".into()));
        }
        // uvcvideo answers EACCES for absolute exposure while the camera is in auto mode.
        if id == 0x009a_0900 + 2 && auto_exposure == Some(EXPOSURE_AUTO) {
            return Err(CamError::Io("EACCES".into()));
        }
        c.1 = value;
        self.log.push((id, value));
        Ok(())
    }
}

/// The real device: Linux only.
#[cfg(target_os = "linux")]
pub mod dev {
    use super::*;
    use std::os::fd::AsRawFd;

    #[repr(C)]
    struct QueryCtrl {
        id: u32,
        kind: u32,
        name: [u8; 32],
        min: i32,
        max: i32,
        step: i32,
        default: i32,
        flags: u32,
        reserved: [u32; 2],
    }

    #[repr(C)]
    struct Ctrl {
        id: u32,
        value: i32,
    }

    const FLAG_DISABLED: u32 = 1;

    pub struct V4l2Device {
        file: std::fs::File,
    }

    impl V4l2Device {
        pub fn open(path: &str) -> Result<V4l2Device> {
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .map_err(|e| CamError::Io(format!("{path}: {e}")))?;
            Ok(V4l2Device { file })
        }

        fn ioctl<T>(&self, req: u32, arg: &mut T) -> std::io::Result<()> {
            // SAFETY: `arg` is a live, correctly sized `repr(C)` struct for this request.
            let r = unsafe { libc::ioctl(self.file.as_raw_fd(), req as _, arg as *mut T) };
            if r < 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        }
    }

    impl V4l2Io for V4l2Device {
        fn query(&mut self, id: u32) -> Result<Option<CtrlInfo>> {
            let mut q = QueryCtrl {
                id,
                kind: 0,
                name: [0; 32],
                min: 0,
                max: 0,
                step: 0,
                default: 0,
                flags: 0,
                reserved: [0; 2],
            };
            match self.ioctl(VIDIOC_QUERYCTRL, &mut q) {
                Ok(()) => Ok(Some(CtrlInfo {
                    kind: q.kind,
                    min: q.min,
                    max: q.max,
                    step: q.step,
                    default: q.default,
                    disabled: q.flags & FLAG_DISABLED != 0,
                })),
                Err(e) if e.raw_os_error() == Some(libc::EINVAL) => Ok(None),
                Err(e) => Err(CamError::Io(e.to_string())),
            }
        }

        fn get(&mut self, id: u32) -> Result<i32> {
            let mut c = Ctrl { id, value: 0 };
            self.ioctl(VIDIOC_G_CTRL, &mut c)
                .map_err(|e| CamError::Io(e.to_string()))?;
            Ok(c.value)
        }

        fn set(&mut self, id: u32, value: i32) -> Result<()> {
            let mut c = Ctrl { id, value };
            self.ioctl(VIDIOC_S_CTRL, &mut c)
                .map_err(|e| CamError::Io(e.to_string()))
        }
    }

    /// Open `/dev/videoN` as a camera.
    pub fn open(path: &str) -> Result<V4l2Camera<V4l2Device>> {
        Ok(V4l2Camera::new(V4l2Device::open(path)?, path))
    }
}
