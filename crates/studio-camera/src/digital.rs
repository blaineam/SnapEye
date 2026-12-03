//! Digital zoom and crop: the fallback when a camera has no optical zoom or pan/tilt. The picture
//! is cropped (by [`DigitalPtz::crop`], in the compositor's own `Crop` terms) and scaled up.

use std::collections::BTreeMap;

use studio_core::scene::Crop;

use crate::control::*;

/// A crop window that zooms 1x to `max_zoom` and pans/tilts inside the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DigitalPtz {
    pub max_zoom: f32,
    pub pose: Pose,
}

impl DigitalPtz {
    pub fn new(max_zoom: f32) -> DigitalPtz {
        DigitalPtz {
            max_zoom: max_zoom.max(1.0),
            pose: Pose::default(),
        }
    }

    /// The visible fraction of the picture's width and height (1 = all of it).
    pub fn visible(&self) -> f32 {
        1.0 / (1.0 + self.pose.zoom.clamp(0.0, 1.0) * (self.max_zoom - 1.0))
    }

    /// What to trim from each side. Pan and tilt -1..1 slide the window across the spare room.
    pub fn crop(&self) -> Crop {
        let w = self.visible();
        let spare = 1.0 - w;
        let left = spare * (0.5 + 0.5 * self.pose.pan.clamp(-1.0, 1.0));
        let top = spare * (0.5 + 0.5 * self.pose.tilt.clamp(-1.0, 1.0));
        Crop {
            left,
            top,
            right: spare - left,
            bottom: spare - top,
        }
    }
}

/// A camera that is only digital: zoom, pan, tilt and presets all live in software.
pub struct DigitalCamera {
    pub ptz: DigitalPtz,
    presets: BTreeMap<u8, Pose>,
    vel: (f32, f32, f32),
}

impl DigitalCamera {
    pub fn new(max_zoom: f32) -> DigitalCamera {
        DigitalCamera {
            ptz: DigitalPtz::new(max_zoom),
            presets: BTreeMap::new(),
            vel: (0.0, 0.0, 0.0),
        }
    }

    /// Advance a speed move (called by the host every frame with the frame time).
    pub fn advance(&mut self, dt: f32) {
        let p = &mut self.ptz.pose;
        p.pan = (p.pan + self.vel.0 * dt).clamp(-1.0, 1.0);
        p.tilt = (p.tilt + self.vel.1 * dt).clamp(-1.0, 1.0);
        p.zoom = (p.zoom + self.vel.2 * dt * 0.5).clamp(0.0, 1.0);
    }
}

impl CameraControl for DigitalCamera {
    fn name(&self) -> String {
        "digital zoom".into()
    }

    fn capabilities(&mut self) -> Result<Caps> {
        Ok(Caps {
            controls: BTreeMap::new(),
            ptz: PtzCaps {
                pan_tilt: true,
                zoom: true,
                velocity: true,
                absolute: true,
                presets: 16,
            },
        })
    }

    fn ptz_velocity(&mut self, pan: f32, tilt: f32, zoom: f32) -> Result<()> {
        self.vel = (
            pan.clamp(-1.0, 1.0),
            tilt.clamp(-1.0, 1.0),
            zoom.clamp(-1.0, 1.0),
        );
        Ok(())
    }

    fn ptz_goto(&mut self, pose: Pose) -> Result<()> {
        self.ptz.pose = Pose {
            pan: pose.pan.clamp(-1.0, 1.0),
            tilt: pose.tilt.clamp(-1.0, 1.0),
            zoom: pose.zoom.clamp(0.0, 1.0),
        };
        Ok(())
    }

    fn ptz_position(&mut self) -> Result<Pose> {
        Ok(self.ptz.pose)
    }

    fn preset_store(&mut self, slot: u8) -> Result<()> {
        self.presets.insert(slot, self.ptz.pose);
        Ok(())
    }

    fn preset_recall(&mut self, slot: u8) -> Result<()> {
        let p = *self
            .presets
            .get(&slot)
            .ok_or_else(|| CamError::Rejected(format!("preset {slot} is empty")))?;
        self.ptz.pose = p;
        Ok(())
    }
}

/// Wraps a real camera and fills in what it lacks digitally: no optical zoom means the zoom is a
/// crop, no pan/tilt means the crop window slides. The UI sees the union; [`Self::crop`] is what
/// the compositor applies (the identity crop when everything is optical).
pub struct WithDigitalFallback<C: CameraControl> {
    pub inner: C,
    pub digital: DigitalCamera,
    caps: Option<Caps>,
    /// Presets kept in software for cameras without hardware presets (a whole pose each).
    soft: BTreeMap<u8, Pose>,
}

impl<C: CameraControl> WithDigitalFallback<C> {
    pub fn new(inner: C, max_digital_zoom: f32) -> Self {
        WithDigitalFallback {
            inner,
            digital: DigitalCamera::new(max_digital_zoom),
            caps: None,
            soft: BTreeMap::new(),
        }
    }

    pub fn crop(&self) -> Crop {
        self.digital.ptz.crop()
    }

    fn inner_caps(&mut self) -> Result<Caps> {
        if self.caps.is_none() {
            self.caps = Some(self.inner.capabilities()?);
        }
        Ok(self.caps.clone().unwrap_or_default())
    }
}

impl<C: CameraControl> CameraControl for WithDigitalFallback<C> {
    fn name(&self) -> String {
        format!("{} (+digital)", self.inner.name())
    }

    fn capabilities(&mut self) -> Result<Caps> {
        let mut c = self.inner_caps()?;
        c.ptz.pan_tilt = true;
        c.ptz.zoom = true;
        c.ptz.absolute = true;
        c.ptz.presets = c.ptz.presets.max(16);
        Ok(c)
    }

    fn get(&mut self, c: Control) -> Result<Reading> {
        self.inner.get(c)
    }

    fn set(&mut self, c: Control, v: f32) -> Result<()> {
        self.inner.set(c, v)
    }

    fn set_auto(&mut self, c: Control, on: bool) -> Result<()> {
        self.inner.set_auto(c, on)
    }

    fn ptz_velocity(&mut self, pan: f32, tilt: f32, zoom: f32) -> Result<()> {
        let caps = self.inner_caps()?;
        let pt_opt = caps.ptz.pan_tilt && caps.ptz.velocity;
        let z_opt = caps.ptz.zoom && caps.ptz.velocity;
        if pt_opt || z_opt {
            self.inner.ptz_velocity(
                if pt_opt { pan } else { 0.0 },
                if pt_opt { tilt } else { 0.0 },
                if z_opt { zoom } else { 0.0 },
            )?;
        }
        self.digital.ptz_velocity(
            if pt_opt { 0.0 } else { pan },
            if pt_opt { 0.0 } else { tilt },
            if z_opt { 0.0 } else { zoom },
        )
    }

    fn ptz_goto(&mut self, pose: Pose) -> Result<()> {
        let caps = self.inner_caps()?;
        let (pt_opt, z_opt) = (
            caps.ptz.pan_tilt && caps.ptz.absolute,
            caps.ptz.zoom && caps.ptz.absolute,
        );
        let mut cur = if pt_opt || z_opt {
            self.inner.ptz_position()?
        } else {
            Pose::default()
        };
        if pt_opt {
            cur.pan = pose.pan;
            cur.tilt = pose.tilt;
        }
        if z_opt {
            cur.zoom = pose.zoom;
        }
        if pt_opt || z_opt {
            self.inner.ptz_goto(cur)?;
        }
        let d = self.digital.ptz.pose;
        self.digital.ptz_goto(Pose {
            pan: if pt_opt { d.pan } else { pose.pan },
            tilt: if pt_opt { d.tilt } else { pose.tilt },
            zoom: if z_opt { d.zoom } else { pose.zoom },
        })
    }

    fn ptz_position(&mut self) -> Result<Pose> {
        let caps = self.inner_caps()?;
        let d = self.digital.ptz.pose;
        let o = if caps.ptz.absolute {
            self.inner.ptz_position()?
        } else {
            Pose::default()
        };
        let pt = caps.ptz.pan_tilt && caps.ptz.absolute;
        let z = caps.ptz.zoom && caps.ptz.absolute;
        Ok(Pose {
            pan: if pt { o.pan } else { d.pan },
            tilt: if pt { o.tilt } else { d.tilt },
            zoom: if z { o.zoom } else { d.zoom },
        })
    }

    fn preset_store(&mut self, slot: u8) -> Result<()> {
        let caps = self.inner_caps()?;
        if caps.ptz.presets > 0 && slot < caps.ptz.presets {
            self.digital.preset_store(slot)?;
            self.inner.preset_store(slot)
        } else {
            let p = self.ptz_position()?;
            self.soft.insert(slot, p);
            Ok(())
        }
    }

    fn preset_recall(&mut self, slot: u8) -> Result<()> {
        let caps = self.inner_caps()?;
        if caps.ptz.presets > 0 && slot < caps.ptz.presets {
            self.inner.preset_recall(slot)?;
            let _ = self.digital.preset_recall(slot);
            Ok(())
        } else {
            let p = *self
                .soft
                .get(&slot)
                .ok_or_else(|| CamError::Rejected(format!("preset {slot} is empty")))?;
            self.ptz_goto(p)
        }
    }
}
