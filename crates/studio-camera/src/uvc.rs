//! UVC (webcam) controls through the operating system.
//!
//! * Windows: [`win::WinUvc`] reads and sets `IAMCameraControl` (zoom, focus, exposure, iris, pan,
//!   tilt) and `IAMVideoProcAmp` (brightness, contrast, saturation, sharpness, white balance, gain)
//!   on the Media Foundation capture source. Built and compiled in CI; only a real webcam can
//!   exercise it (the runners have none), so what it does on hardware is manual to check.
//! * Linux (V4L2): the tables below and [`crate::v4l2`] (control mapping, auto switches, pan/tilt/zoom,
//!   tested against a fake driver on every OS; the real `ioctl` device is Linux only).
//! * macOS: not built. AVFoundation offers no exposure, focus, white balance or zoom control for a USB
//!   webcam on macOS (those are iPhone and iPad only); the real route is UVC control transfers through
//!   IOKit USB, which is unbuilt. [`NotYet`] reports no controls there, so the UI shows none.
//!
//! The tables are plain data so every platform agrees on which control maps to what.

use crate::control::*;

/// V4L2 control ids (`linux/v4l2-controls.h`, a public kernel header) for each [`Control`].
/// `None` means V4L2 has no standard control for it (pan/tilt use the PTZ absolute ids).
pub fn v4l2_cid(c: Control) -> Option<u32> {
    const BASE: u32 = 0x0098_0900; // V4L2_CID_BASE (user class)
    const CAMERA: u32 = 0x009a_0900; // V4L2_CID_CAMERA_CLASS_BASE
    Some(match c {
        Control::Brightness => BASE,
        Control::Contrast => BASE + 1,
        Control::Saturation => BASE + 2,
        Control::WhiteBalance => BASE + 26, // V4L2_CID_WHITE_BALANCE_TEMPERATURE (user class)
        Control::Gain => BASE + 19,
        Control::Sharpness => BASE + 24,
        Control::Exposure => CAMERA + 2, // EXPOSURE_ABSOLUTE
        Control::Focus => CAMERA + 10,   // FOCUS_ABSOLUTE
        Control::Iris => CAMERA + 17,    // IRIS_ABSOLUTE
        Control::Zoom => CAMERA + 13,    // ZOOM_ABSOLUTE
        Control::Pan => CAMERA + 8,      // PAN_ABSOLUTE
        Control::Tilt => CAMERA + 9,     // TILT_ABSOLUTE
        Control::WbRedGain | Control::WbBlueGain => return None,
    })
}

/// The control that switches a V4L2 control between automatic and manual, if there is one.
pub fn v4l2_auto_cid(c: Control) -> Option<u32> {
    const BASE: u32 = 0x0098_0900;
    const CAMERA: u32 = 0x009a_0900;
    Some(match c {
        Control::WhiteBalance => BASE + 12, // V4L2_CID_AUTO_WHITE_BALANCE
        Control::Exposure => CAMERA + 1,    // V4L2_CID_EXPOSURE_AUTO
        Control::Focus => CAMERA + 12,      // V4L2_CID_FOCUS_AUTO
        _ => return None,
    })
}

/// What a skeleton back end says until its platform worker finishes it.
pub struct NotYet {
    pub platform: &'static str,
    pub device: String,
}

impl CameraControl for NotYet {
    fn name(&self) -> String {
        format!("{} camera {}", self.platform, self.device)
    }

    fn capabilities(&mut self) -> Result<Caps> {
        // No controls are reported, so the UI shows none; nothing pretends to work.
        Ok(Caps::default())
    }
}

#[cfg(windows)]
pub mod win {
    use super::*;
    use std::collections::BTreeMap;

    use windows::core::{Interface, PWSTR};
    use windows::Win32::Media::DirectShow::{IAMCameraControl, IAMVideoProcAmp};
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, IMFMediaSource, MFCreateAttributes, MFEnumDeviceSources, MFShutdown,
        MFStartup, MFSTARTUP_FULL, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_VERSION,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

    const AUTO: i32 = 0x1;
    const MANUAL: i32 = 0x2;

    #[derive(Clone, Copy)]
    enum Iface {
        Camera,
        ProcAmp,
    }

    /// (our control, which interface, property id) from `strmif.h`.
    const MAP: [(Control, Iface, i32); 11] = [
        (Control::Zoom, Iface::Camera, 3),
        (Control::Focus, Iface::Camera, 6),
        (Control::Exposure, Iface::Camera, 4),
        (Control::Iris, Iface::Camera, 5),
        (Control::Brightness, Iface::ProcAmp, 0),
        (Control::Contrast, Iface::ProcAmp, 1),
        (Control::Saturation, Iface::ProcAmp, 3),
        (Control::Sharpness, Iface::ProcAmp, 4),
        (Control::WhiteBalance, Iface::ProcAmp, 7),
        (Control::Gain, Iface::ProcAmp, 9),
        (Control::Pan, Iface::Camera, 0),
    ];
    const TILT: i32 = 1;

    fn io<E: std::fmt::Display>(e: E) -> CamError {
        CamError::Io(e.to_string())
    }

    pub struct WinUvc {
        name: String,
        _source: IMFMediaSource,
        cam: Option<IAMCameraControl>,
        proc: Option<IAMVideoProcAmp>,
        caps: Option<Caps>,
        pt_ranges: Option<((i32, i32), (i32, i32))>,
        z_range: Option<(i32, i32)>,
    }

    // SAFETY: the interfaces belong to a media source created on a multithreaded-apartment (MTA)
    // thread (`COINIT_MULTITHREADED` in `open`); MTA objects may be called from any thread, and
    // `WinUvc` only calls them through `&self`/`&mut self`, one thread at a time.
    unsafe impl Send for WinUvc {}

    impl Drop for WinUvc {
        fn drop(&mut self) {
            // SAFETY: pairs with the MFStartup in `open`.
            unsafe {
                let _ = MFShutdown();
            }
        }
    }

    fn string_attr(a: &IMFActivate, key: &windows::core::GUID) -> String {
        let (mut p, mut len) = (PWSTR::null(), 0u32);
        // SAFETY: GetAllocatedString allocates; freed below.
        unsafe {
            if a.GetAllocatedString(key, &mut p, &mut len).is_ok() && !p.is_null() {
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len as usize));
                CoTaskMemFree(Some(p.0 as *const _));
                return s;
            }
        }
        String::new()
    }

    impl WinUvc {
        /// Open the camera whose symbolic link or friendly name contains `wanted` (case
        /// insensitive); `None` takes the first camera.
        pub fn open(wanted: Option<&str>) -> Result<WinUvc> {
            // SAFETY: balanced by MFShutdown in Drop (or below on failure).
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(io)?;
            }
            let r = Self::open_inner(wanted);
            if r.is_err() {
                // SAFETY: undo our MFStartup.
                unsafe {
                    let _ = MFShutdown();
                }
            }
            r
        }

        fn open_inner(wanted: Option<&str>) -> Result<WinUvc> {
            // SAFETY: standard device enumeration; the array MF allocates is freed after copying.
            let acts: Vec<IMFActivate> = unsafe {
                let mut attrs = None;
                MFCreateAttributes(&mut attrs, 1).map_err(io)?;
                let attrs = attrs.ok_or_else(|| CamError::Io("no attributes".into()))?;
                attrs
                    .SetGUID(
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                    )
                    .map_err(io)?;
                let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
                let mut count = 0u32;
                MFEnumDeviceSources(&attrs, &mut list, &mut count).map_err(io)?;
                let mut out = Vec::new();
                if !list.is_null() {
                    for i in 0..count as usize {
                        if let Some(a) = (*list.add(i)).clone() {
                            out.push(a);
                        }
                    }
                    CoTaskMemFree(Some(list as *const _));
                }
                out
            };
            let w = wanted.map(str::to_lowercase);
            let act = acts
                .iter()
                .find(|a| {
                    w.as_ref().is_none_or(|w| {
                        string_attr(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)
                            .to_lowercase()
                            .contains(w)
                            || string_attr(a, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                                .to_lowercase()
                                .contains(w)
                    })
                })
                .ok_or_else(|| {
                    CamError::Io(format!(
                        "no camera found{}",
                        wanted
                            .map(|w| format!(" matching \"{w}\""))
                            .unwrap_or_default()
                    ))
                })?;
            let name = string_attr(act, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME);
            // SAFETY: activating the media source of a camera we just enumerated.
            let source: IMFMediaSource = unsafe { act.ActivateObject() }.map_err(io)?;
            let cam = source.cast::<IAMCameraControl>().ok();
            let proc = source.cast::<IAMVideoProcAmp>().ok();
            Ok(WinUvc {
                name,
                _source: source,
                cam,
                proc,
                caps: None,
                pt_ranges: None,
                z_range: None,
            })
        }

        fn range(&self, i: Iface, prop: i32) -> Option<(Range, bool)> {
            let (mut min, mut max, mut step, mut def, mut flags) = (0i32, 0i32, 0i32, 0i32, 0i32);
            // SAFETY: out parameters are valid for the call.
            let ok = unsafe {
                match i {
                    Iface::Camera => self
                        .cam
                        .as_ref()?
                        .GetRange(prop, &mut min, &mut max, &mut step, &mut def, &mut flags),
                    Iface::ProcAmp => self
                        .proc
                        .as_ref()?
                        .GetRange(prop, &mut min, &mut max, &mut step, &mut def, &mut flags),
                }
            };
            ok.ok()?;
            Some((
                Range {
                    min: min as f32,
                    max: max as f32,
                    step: step.max(1) as f32,
                    default: def as f32,
                },
                flags & AUTO != 0,
            ))
        }

        fn get_raw(&self, i: Iface, prop: i32) -> Result<(i32, i32)> {
            let (mut v, mut f) = (0i32, 0i32);
            // SAFETY: out parameters are valid for the call.
            unsafe {
                match i {
                    Iface::Camera => self
                        .cam
                        .as_ref()
                        .ok_or(CamError::Unsupported("camera controls"))?
                        .Get(prop, &mut v, &mut f),
                    Iface::ProcAmp => self
                        .proc
                        .as_ref()
                        .ok_or(CamError::Unsupported("image controls"))?
                        .Get(prop, &mut v, &mut f),
                }
            }
            .map_err(io)?;
            Ok((v, f))
        }

        fn set_raw(&self, i: Iface, prop: i32, v: i32, flags: i32) -> Result<()> {
            // SAFETY: plain value call.
            unsafe {
                match i {
                    Iface::Camera => self
                        .cam
                        .as_ref()
                        .ok_or(CamError::Unsupported("camera controls"))?
                        .Set(prop, v, flags),
                    Iface::ProcAmp => self
                        .proc
                        .as_ref()
                        .ok_or(CamError::Unsupported("image controls"))?
                        .Set(prop, v, flags),
                }
            }
            .map_err(io)
        }

        fn entry(c: Control) -> Option<(Iface, i32)> {
            MAP.iter()
                .find(|(k, _, _)| *k == c)
                .map(|(_, i, p)| (*i, *p))
        }
    }

    impl CameraControl for WinUvc {
        fn name(&self) -> String {
            format!("UVC {}", self.name)
        }

        fn capabilities(&mut self) -> Result<Caps> {
            if let Some(c) = &self.caps {
                return Ok(c.clone());
            }
            let mut controls = BTreeMap::new();
            for (c, i, p) in MAP {
                if matches!(c, Control::Pan) {
                    continue;
                }
                if let Some((range, auto)) = self.range(i, p) {
                    controls.insert(c, Capability { range, auto });
                }
            }
            let pan = self.range(Iface::Camera, 0);
            let tilt = self.range(Iface::Camera, TILT);
            self.pt_ranges = pan.zip(tilt).map(|(p, t)| {
                (
                    (p.0.min as i32, p.0.max as i32),
                    (t.0.min as i32, t.0.max as i32),
                )
            });
            self.z_range = controls
                .get(&Control::Zoom)
                .map(|z| (z.range.min as i32, z.range.max as i32));
            let ptz = PtzCaps {
                pan_tilt: self.pt_ranges.is_some(),
                zoom: self.z_range.is_some(),
                velocity: false,
                absolute: self.pt_ranges.is_some() || self.z_range.is_some(),
                presets: 0,
            };
            let caps = Caps { controls, ptz };
            self.caps = Some(caps.clone());
            Ok(caps)
        }

        fn get(&mut self, c: Control) -> Result<Reading> {
            let (i, p) = Self::entry(c).ok_or(CamError::Unsupported(c.label()))?;
            let (v, f) = self.get_raw(i, p)?;
            Ok(Reading {
                value: v as f32,
                auto: f & AUTO != 0,
            })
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
            let (i, p) = Self::entry(c).ok_or(CamError::Unsupported(c.label()))?;
            self.set_raw(i, p, cap.range.snap(value) as i32, MANUAL)
        }

        fn set_auto(&mut self, c: Control, on: bool) -> Result<()> {
            let caps = self.capabilities()?;
            if !caps.has_auto(c) {
                return Err(CamError::Unsupported("auto"));
            }
            let (i, p) = Self::entry(c).ok_or(CamError::Unsupported(c.label()))?;
            let (v, _) = self.get_raw(i, p)?;
            self.set_raw(i, p, v, if on { AUTO } else { MANUAL })
        }

        fn ptz_goto(&mut self, pose: Pose) -> Result<()> {
            self.capabilities()?;
            let lerp =
                |t: f32, (lo, hi): (i32, i32)| (lo as f32 + t * (hi - lo) as f32).round() as i32;
            if let Some((pr, tr)) = self.pt_ranges {
                self.set_raw(
                    Iface::Camera,
                    0,
                    lerp((pose.pan.clamp(-1.0, 1.0) + 1.0) / 2.0, pr),
                    MANUAL,
                )?;
                self.set_raw(
                    Iface::Camera,
                    TILT,
                    lerp((pose.tilt.clamp(-1.0, 1.0) + 1.0) / 2.0, tr),
                    MANUAL,
                )?;
            }
            if let Some(zr) = self.z_range {
                self.set_raw(
                    Iface::Camera,
                    3,
                    lerp(pose.zoom.clamp(0.0, 1.0), zr),
                    MANUAL,
                )?;
            }
            if self.pt_ranges.is_none() && self.z_range.is_none() {
                return Err(CamError::Unsupported("pan/tilt/zoom position"));
            }
            Ok(())
        }

        fn ptz_position(&mut self) -> Result<Pose> {
            self.capabilities()?;
            let unlerp = |v: i32, (lo, hi): (i32, i32)| {
                if hi > lo {
                    (v - lo) as f32 / (hi - lo) as f32
                } else {
                    0.0
                }
            };
            let mut p = Pose::default();
            if let Some((pr, tr)) = self.pt_ranges {
                p.pan = unlerp(self.get_raw(Iface::Camera, 0)?.0, pr) * 2.0 - 1.0;
                p.tilt = unlerp(self.get_raw(Iface::Camera, TILT)?.0, tr) * 2.0 - 1.0;
            }
            if let Some(zr) = self.z_range {
                p.zoom = unlerp(self.get_raw(Iface::Camera, 3)?.0, zr);
            }
            Ok(p)
        }
    }
}
