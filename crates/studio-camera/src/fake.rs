//! A fake UVC-style device behind the trait: controls with ranges and auto flags, recorded calls
//! and injectable faults. Stands in for a webcam in tests (no hardware needed).

use std::collections::BTreeMap;

use crate::control::*;

pub struct FakeUvc {
    name: String,
    caps: Caps,
    values: BTreeMap<Control, Reading>,
    pub pose: Pose,
    presets: BTreeMap<u8, Pose>,
    /// Every successful `set`, in order.
    pub log: Vec<(Control, f32)>,
    /// Make the next call fail with this.
    pub fail_next: Option<CamError>,
}

impl FakeUvc {
    /// A webcam: brightness, contrast, saturation, sharpness, gain, exposure (with auto), focus
    /// (with auto), white balance in kelvin (with auto), digital-less zoom; no pan/tilt.
    pub fn webcam() -> FakeUvc {
        let mut f = FakeUvc::empty("fake webcam");
        let r = |min, max, step, default| Range {
            min,
            max,
            step,
            default,
        };
        f.add(Control::Brightness, r(0.0, 255.0, 1.0, 128.0), false);
        f.add(Control::Contrast, r(0.0, 255.0, 1.0, 128.0), false);
        f.add(Control::Saturation, r(0.0, 255.0, 1.0, 128.0), false);
        f.add(Control::Sharpness, r(0.0, 255.0, 1.0, 128.0), false);
        f.add(Control::Gain, r(0.0, 255.0, 1.0, 0.0), false);
        f.add(Control::Exposure, r(-11.0, -2.0, 1.0, -6.0), true);
        f.add(Control::Focus, r(0.0, 250.0, 5.0, 0.0), true);
        f.add(
            Control::WhiteBalance,
            r(2800.0, 6500.0, 100.0, 4600.0),
            true,
        );
        f.add(Control::Zoom, r(100.0, 500.0, 1.0, 100.0), false);
        f.caps.ptz = PtzCaps {
            zoom: true,
            absolute: true,
            ..PtzCaps::default()
        };
        f
    }

    pub fn empty(name: &str) -> FakeUvc {
        FakeUvc {
            name: name.into(),
            caps: Caps::default(),
            values: BTreeMap::new(),
            pose: Pose::default(),
            presets: BTreeMap::new(),
            log: vec![],
            fail_next: None,
        }
    }

    pub fn add(&mut self, c: Control, range: Range, auto: bool) {
        self.caps.controls.insert(c, Capability { range, auto });
        self.values.insert(
            c,
            Reading {
                value: range.default,
                auto,
            },
        );
    }

    fn check(&mut self) -> Result<()> {
        match self.fail_next.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl CameraControl for FakeUvc {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn capabilities(&mut self) -> Result<Caps> {
        self.check()?;
        Ok(self.caps.clone())
    }

    fn get(&mut self, c: Control) -> Result<Reading> {
        self.check()?;
        self.values
            .get(&c)
            .copied()
            .ok_or(CamError::Unsupported(c.label()))
    }

    fn set(&mut self, c: Control, value: f32) -> Result<()> {
        self.check()?;
        let cap = *self
            .caps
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
        let v = cap.range.snap(value);
        self.values.insert(
            c,
            Reading {
                value: v,
                auto: false,
            },
        );
        self.log.push((c, v));
        Ok(())
    }

    fn set_auto(&mut self, c: Control, on: bool) -> Result<()> {
        self.check()?;
        let cap = *self
            .caps
            .controls
            .get(&c)
            .ok_or(CamError::Unsupported(c.label()))?;
        if !cap.auto {
            return Err(CamError::Unsupported("auto"));
        }
        if let Some(r) = self.values.get_mut(&c) {
            r.auto = on;
        }
        Ok(())
    }

    fn ptz_goto(&mut self, pose: Pose) -> Result<()> {
        self.check()?;
        if !self.caps.ptz.absolute {
            return Err(CamError::Unsupported("pan/tilt/zoom position"));
        }
        if !self.caps.ptz.pan_tilt && (pose.pan != 0.0 || pose.tilt != 0.0) {
            return Err(CamError::Unsupported("pan and tilt"));
        }
        self.pose = pose;
        // Keep the zoom control in step with the normalised zoom.
        if let Some(cap) = self.caps.controls.get(&Control::Zoom).copied() {
            let v = cap
                .range
                .snap(cap.range.min + pose.zoom.clamp(0.0, 1.0) * (cap.range.max - cap.range.min));
            self.values.insert(
                Control::Zoom,
                Reading {
                    value: v,
                    auto: false,
                },
            );
        }
        Ok(())
    }

    fn ptz_position(&mut self) -> Result<Pose> {
        self.check()?;
        Ok(self.pose)
    }

    fn preset_store(&mut self, slot: u8) -> Result<()> {
        self.check()?;
        if self.caps.ptz.presets == 0 {
            return Err(CamError::Unsupported("presets"));
        }
        self.presets.insert(slot, self.pose);
        Ok(())
    }

    fn preset_recall(&mut self, slot: u8) -> Result<()> {
        self.check()?;
        let p = *self
            .presets
            .get(&slot)
            .ok_or_else(|| CamError::Rejected("empty preset".into()))?;
        self.pose = p;
        Ok(())
    }
}
