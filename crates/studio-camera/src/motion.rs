//! Smooth moves: speed-limited, eased pan/tilt/zoom between two poses.
//!
//! The path along each axis follows the smootherstep curve (zero speed and acceleration at both
//! ends), stretched in time so that no axis exceeds its speed limit. Positions are monotone along
//! every axis, which the tests check.

use crate::control::{CameraControl, Pose, Result};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveLimits {
    /// Largest pan and tilt speed, in full travels per second (1.0 crosses the whole range in 1 s).
    pub pan_tilt_per_s: f32,
    /// Largest zoom speed, in full zoom ranges per second.
    pub zoom_per_s: f32,
    /// Shortest a move may take, so tiny moves are still eased.
    pub min_duration_s: f32,
}

impl Default for MoveLimits {
    fn default() -> Self {
        MoveLimits {
            pan_tilt_per_s: 0.25,
            zoom_per_s: 0.3,
            min_duration_s: 0.4,
        }
    }
}

fn smootherstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Peak of the smootherstep derivative: how much faster than the average speed the move gets.
const PEAK: f32 = 1.875;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmoothMove {
    pub from: Pose,
    pub to: Pose,
    pub duration_s: f32,
}

impl SmoothMove {
    pub fn plan(from: Pose, to: Pose, lim: MoveLimits) -> SmoothMove {
        let pt = (to.pan - from.pan).abs().max((to.tilt - from.tilt).abs()) * PEAK
            / lim.pan_tilt_per_s.max(1e-3);
        let z = (to.zoom - from.zoom).abs() * PEAK / lim.zoom_per_s.max(1e-3);
        let duration_s = pt.max(z).max(lim.min_duration_s);
        SmoothMove {
            from,
            to,
            duration_s,
        }
    }

    pub fn pose_at(&self, t: f32) -> Pose {
        let s = smootherstep(t / self.duration_s);
        let l = |a: f32, b: f32| a + (b - a) * s;
        Pose {
            pan: l(self.from.pan, self.to.pan),
            tilt: l(self.from.tilt, self.to.tilt),
            zoom: l(self.from.zoom, self.to.zoom),
        }
    }
}

/// Drives a camera along a [`SmoothMove`] by sending absolute positions every tick.
pub struct MoveRunner {
    mv: SmoothMove,
    t: f32,
}

impl MoveRunner {
    pub fn new(mv: SmoothMove) -> MoveRunner {
        MoveRunner { mv, t: 0.0 }
    }

    pub fn done(&self) -> bool {
        self.t >= self.mv.duration_s
    }

    pub fn progress(&self) -> f32 {
        (self.t / self.mv.duration_s).clamp(0.0, 1.0)
    }

    /// Advance by `dt` seconds and send the new position to the camera. Returns the pose sent.
    pub fn tick(&mut self, cam: &mut dyn CameraControl, dt: f32) -> Result<Pose> {
        self.t = (self.t + dt).min(self.mv.duration_s);
        let p = self.mv.pose_at(self.t);
        cam.ptz_goto(p)?;
        Ok(p)
    }
}
