//! Game mode: the recording set-up that costs a running game the least, and the arithmetic for
//! measuring what it did cost.
//!
//! No hooks and no injection (see design/ARCHITECTURE.md): the game is captured by the system
//! compositor, so what is left to tune is how much work the recorder itself does while the game
//! runs. Game mode picks the lowest-overhead choices; it does not promise the cost is zero. The
//! recorder reports what it measured about itself, and CI measures the game's own frame times with
//! and without a recording.

use crate::recording::RecordOptions;
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const MIN_FPS: u32 = 24;
pub const MAX_FPS: u32 = 120;
pub const DEFAULT_FPS: u32 = 60;
/// With no GPU encoder the processor does all the encoding, so game mode records at this rate or
/// lower: half the frames is roughly half the work.
pub const SOFTWARE_ENCODER_FPS: u32 = 30;

/// Settings for game mode.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GameModeSettings {
    /// Record with the lowest-overhead set-up (see [`apply`]).
    pub enabled: bool,
    /// The one frame rate used while it is on.
    pub fps: u32,
}

impl Default for GameModeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            fps: DEFAULT_FPS,
        }
    }
}

/// Turn `options` into the lowest-overhead recording for a running game.
///
/// - GPU encoder first (software remains the fallback): the CPU stays free for the game.
/// - One fixed frame rate, never above what the game is likely to render at.
/// - No extras composited into every frame: no mouse pointer (the game draws its own), no webcam
///   overlay, and one mixed audio track instead of separate ones.
/// - The recorder backs off instead of competing: it does not spin-wait between frames and runs at
///   a lower priority than the game (a skipped frame is better than a stuttering game).
pub fn apply(options: &mut RecordOptions, game: &GameModeSettings) {
    options.game_mode = true;
    options.hardware_encode = true;
    options.fps = game.fps.clamp(MIN_FPS, MAX_FPS);
    options.show_cursor = false;
    options.webcam = None;
    options.separate_tracks = false;
}

/// The frame rate to record at: what was asked, except that game mode with no GPU encoder (the
/// processor would do all the encoding) goes no higher than [`SOFTWARE_ENCODER_FPS`].
pub fn effective_fps(game_mode: bool, asked: u32, gpu_encoder: bool) -> u32 {
    if game_mode && !gpu_encoder {
        asked.min(SOFTWARE_ENCODER_FPS)
    } else {
        asked
    }
}

/// What a recording cost the machine, as the recorder measured it about itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Overhead {
    /// Processor time the recorder used, as a percentage of one core (100 = one core busy).
    pub cpu_percent: f32,
    pub elapsed: Duration,
}

impl Overhead {
    /// From the processor time used and the time that passed.
    pub fn from_times(cpu: Duration, wall: Duration) -> Self {
        let w = wall.as_secs_f64();
        Self {
            cpu_percent: if w > 0.0 {
                (cpu.as_secs_f64() / w * 100.0) as f32
            } else {
                0.0
            },
            elapsed: wall,
        }
    }

    pub fn line(&self) -> String {
        format!(
            "recorder used {:.1}% of one processor core over {:.1}s",
            self.cpu_percent,
            self.elapsed.as_secs_f64()
        )
    }
}

/// How a game's frames were paced, from the time each took.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pacing {
    pub frames: usize,
    pub mean_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

impl Pacing {
    pub fn from_frame_times_ms(times: &[f64]) -> Option<Pacing> {
        if times.is_empty() {
            return None;
        }
        let mut s = times.to_vec();
        s.sort_by(|a, b| a.total_cmp(b));
        let at = |q: f64| s[(((s.len() - 1) as f64) * q).round() as usize];
        Some(Pacing {
            frames: s.len(),
            mean_ms: s.iter().sum::<f64>() / s.len() as f64,
            p95_ms: at(0.95),
            p99_ms: at(0.99),
            max_ms: s[s.len() - 1],
        })
    }

    /// How much slower the typical frame got, as a fraction (0.05 = 5% slower; negative = faster).
    pub fn mean_slowdown(&self, baseline: &Pacing) -> f64 {
        self.mean_ms / baseline.mean_ms - 1.0
    }

    /// The same for the slow tail (95th percentile), which is what a player feels as stutter.
    pub fn p95_slowdown(&self, baseline: &Pacing) -> f64 {
        self.p95_ms / baseline.p95_ms - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_mode_picks_the_cheapest_set_up() {
        let mut o = RecordOptions {
            fps: 144,
            show_cursor: true,
            hardware_encode: false,
            separate_tracks: true,
            webcam: Some(crate::camera::WebcamOptions {
                camera: crate::camera::CameraChoice::Default,
                corner: crate::settings::Corner::BottomRight,
                size_fraction: 0.2,
                mirror: false,
                separate_file: None,
            }),
            ..Default::default()
        };
        apply(&mut o, &GameModeSettings::default());
        assert!(o.game_mode && o.hardware_encode);
        assert_eq!(o.fps, 60);
        assert!(!o.show_cursor && o.webcam.is_none() && !o.separate_tracks);
        assert!(o.validate().is_ok());
    }

    #[test]
    fn game_mode_without_a_gpu_encoder_halves_the_rate_and_otherwise_leaves_it() {
        assert_eq!(effective_fps(true, 60, false), 30);
        assert_eq!(effective_fps(true, 24, false), 24);
        assert_eq!(effective_fps(true, 60, true), 60);
        assert_eq!(effective_fps(false, 60, false), 60);
    }

    #[test]
    fn the_frame_rate_is_kept_in_range() {
        for (asked, want) in [(1, MIN_FPS), (60, 60), (240, MAX_FPS), (0, MIN_FPS)] {
            let mut o = RecordOptions::default();
            apply(
                &mut o,
                &GameModeSettings {
                    enabled: true,
                    fps: asked,
                },
            );
            assert_eq!(o.fps, want);
        }
    }

    #[test]
    fn overhead_is_cpu_time_over_wall_time() {
        let o = Overhead::from_times(Duration::from_millis(1500), Duration::from_secs(10));
        assert!((o.cpu_percent - 15.0).abs() < 0.01);
        assert!(o.line().contains("15.0%"));
        assert_eq!(
            Overhead::from_times(Duration::from_secs(1), Duration::ZERO).cpu_percent,
            0.0
        );
        // more than one core busy reads above 100
        assert!(
            Overhead::from_times(Duration::from_secs(20), Duration::from_secs(10)).cpu_percent
                > 150.0
        );
    }

    #[test]
    fn pacing_statistics() {
        let mut t = vec![16.0; 95];
        t.extend([40.0; 5]);
        let p = Pacing::from_frame_times_ms(&t).unwrap();
        assert_eq!(p.frames, 100);
        assert!((p.mean_ms - 17.2).abs() < 1e-9);
        assert_eq!(p.p95_ms, 16.0);
        assert_eq!(p.p99_ms, 40.0);
        assert_eq!(p.max_ms, 40.0);
        assert!(Pacing::from_frame_times_ms(&[]).is_none());
    }

    #[test]
    fn slowdown_is_relative_to_the_baseline() {
        let base = Pacing::from_frame_times_ms(&[10.0; 50]).unwrap();
        let worse = Pacing::from_frame_times_ms(&[11.0; 50]).unwrap();
        let better = Pacing::from_frame_times_ms(&[9.0; 50]).unwrap();
        assert!((worse.mean_slowdown(&base) - 0.1).abs() < 1e-9);
        assert!((worse.p95_slowdown(&base) - 0.1).abs() < 1e-9);
        assert!(better.mean_slowdown(&base) < 0.0);
    }
}
