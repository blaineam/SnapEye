//! Shots: where each camera points for each scene, recalled together with the scene (a cue can
//! name a scene, and the scene brings its camera presets with it).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::control::{CamError, CameraControl, Pose};
use crate::motion::{MoveLimits, SmoothMove};

/// Where a shot comes from: the camera's own preset memory, or a stored pose (cameras with no
/// presets, digital zoom).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ShotTarget {
    Preset { slot: u8 },
    Pose { pose: Pose },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub camera: String,
    pub target: ShotTarget,
    /// Smooth move length in seconds; 0 recalls at once (the camera's own speed).
    #[serde(default)]
    pub move_s: f32,
}

/// Shots per scene id. Serialised into the project's `extensions`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShotList {
    #[serde(default)]
    pub scenes: BTreeMap<String, Vec<Shot>>,
}

#[derive(Debug, PartialEq)]
pub struct RecallReport {
    pub recalled: Vec<String>,
    /// Cameras that failed, with the reason in plain words.
    pub failed: Vec<(String, String)>,
}

impl ShotList {
    /// Set (or replace) a camera's shot for a scene.
    pub fn set(&mut self, scene: &str, shot: Shot) {
        let v = self.scenes.entry(scene.to_string()).or_default();
        v.retain(|s| s.camera != shot.camera);
        v.push(shot);
    }

    pub fn remove(&mut self, scene: &str, camera: &str) {
        if let Some(v) = self.scenes.get_mut(scene) {
            v.retain(|s| s.camera != camera);
        }
    }

    pub fn shots_for(&self, scene: &str) -> &[Shot] {
        self.scenes.get(scene).map_or(&[], Vec::as_slice)
    }

    /// Recall every shot of a scene on the cameras given (by id). A camera that is missing or
    /// fails is reported and does not stop the others. Returns the smooth moves still to run
    /// (for shots with `move_s > 0`), as (camera, move).
    pub fn recall_scene(
        &self,
        scene: &str,
        cameras: &mut [(&str, &mut dyn CameraControl)],
    ) -> (RecallReport, Vec<(String, SmoothMove)>) {
        let mut rep = RecallReport {
            recalled: vec![],
            failed: vec![],
        };
        let mut moves = vec![];
        for s in self.shots_for(scene) {
            let Some((_, cam)) = cameras.iter_mut().find(|(id, _)| *id == s.camera) else {
                rep.failed
                    .push((s.camera.clone(), "camera not connected".into()));
                continue;
            };
            let r: Result<(), CamError> = match s.target {
                ShotTarget::Preset { slot } if s.move_s <= 0.0 => cam.preset_recall(slot),
                ShotTarget::Preset { slot } => cam.preset_recall(slot),
                ShotTarget::Pose { pose } if s.move_s <= 0.0 => cam.ptz_goto(pose),
                ShotTarget::Pose { pose } => cam.ptz_position().map(|from| {
                    let mut lim = MoveLimits::default();
                    // Pick the speed that makes the move last `move_s` (never faster than the default).
                    let plan = SmoothMove::plan(from, pose, lim);
                    if plan.duration_s < s.move_s {
                        let k = plan.duration_s / s.move_s;
                        lim.pan_tilt_per_s *= k;
                        lim.zoom_per_s *= k;
                    }
                    moves.push((s.camera.clone(), SmoothMove::plan(from, pose, lim)));
                }),
            };
            match r {
                Ok(()) => rep.recalled.push(s.camera.clone()),
                Err(e) => rep.failed.push((s.camera.clone(), e.to_string())),
            }
        }
        (rep, moves)
    }
}
