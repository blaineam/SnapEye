//! Types for screen recording. A backend turns a [`CaptureTarget`] into a video
//! file and hands back a [`Recording`] to stop it.

use crate::{camera::WebcamOptions, Error, Result};
use std::{path::PathBuf, time::Duration};

#[derive(Debug, Clone)]
pub struct RecordOptions {
    pub fps: u32,
    /// Target video bitrate in kilobits per second; `None` picks one from the
    /// resolution and frame rate.
    pub bitrate_kbps: Option<u32>,
    pub show_cursor: bool,
    /// Prefer a GPU encoder; software is the fallback either way.
    pub hardware_encode: bool,
    /// Record what the computer plays (everything you hear).
    pub system_audio: bool,
    /// Record the default microphone.
    pub microphone: bool,
    /// With both sources on, keep them on separate audio tracks instead of mixing them.
    /// Falls back to one mixed track if the file format won't take two.
    pub separate_tracks: bool,
    /// If true, a missing audio device is skipped with a warning instead of failing the
    /// recording. For audio that is on by default rather than asked for by name.
    pub audio_optional: bool,
    /// Move the sound later (positive) or earlier (negative) against the picture, in
    /// milliseconds, for setups where the screen reaches the capture later than the sound does.
    pub audio_offset_ms: i32,
    /// Overlay a webcam picture in a corner, and optionally keep its full-resolution file.
    pub webcam: Option<WebcamOptions>,
}

impl Default for RecordOptions {
    fn default() -> Self {
        Self {
            fps: 60,
            bitrate_kbps: None,
            show_cursor: true,
            hardware_encode: true,
            system_audio: false,
            microphone: false,
            separate_tracks: false,
            audio_optional: false,
            audio_offset_ms: 0,
            webcam: None,
        }
    }
}

impl RecordOptions {
    /// Reject settings no encoder would accept, before anything starts.
    pub fn validate(&self) -> Result<()> {
        if !(1..=240).contains(&self.fps) {
            return Err(Error::Backend(format!(
                "frame rate must be between 1 and 240, not {}",
                self.fps
            )));
        }
        Ok(())
    }
}

/// A sensible H.264 bitrate: about 0.1 bit per pixel per frame, within limits
/// that work for both a 720p clip and a 4K gaming capture.
pub fn auto_bitrate_kbps(width: u32, height: u32, fps: u32) -> u32 {
    let bits_per_second = u64::from(width) * u64::from(height) * u64::from(fps) / 10;
    (bits_per_second / 1000).clamp(2_000, 60_000) as u32
}

/// H.264 needs even dimensions; round down so no pixel row is invented.
pub fn even(n: u32) -> u32 {
    n & !1
}

#[derive(Debug, Clone)]
pub struct RecordingSummary {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration: Duration,
    /// Frames written to the file, including repeats of an unchanged screen.
    pub frames: u64,
    /// Ticks where the encoder could not keep up and a frame was skipped.
    pub dropped: u64,
    /// The encoder that was used, for example "H.264 (software)".
    pub encoder: String,
    /// What each audio track holds, in file order: "system", "microphone", or "system + microphone".
    pub audio_tracks: Vec<String>,
    /// Milliseconds of silence added to keep audio on the clock (a quiet loopback sends no packets).
    pub audio_silence_ms: u64,
    /// Things that didn't go as asked but didn't stop the recording, for example a missing microphone.
    pub warnings: Vec<String>,
    /// The camera used, with its picture size, if a webcam was recorded.
    pub webcam: Option<String>,
    /// The separate full-resolution webcam file, if one was asked for.
    pub webcam_file: Option<PathBuf>,
    /// Camera frames that couldn't be written to the separate file in time.
    pub webcam_frames_dropped: u64,
}

/// A recording in progress.
pub trait Recording: Send {
    /// Finish the file and report what was written.
    fn stop(self: Box<Self>) -> Result<RecordingSummary>;
    fn elapsed(&self) -> Duration;
    fn frames_written(&self) -> u64;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitrate_scales_with_pixels_and_is_bounded() {
        assert_eq!(auto_bitrate_kbps(1920, 1080, 60), 12_441);
        assert_eq!(auto_bitrate_kbps(320, 240, 10), 2_000, "floor");
        assert_eq!(auto_bitrate_kbps(7680, 4320, 120), 60_000, "ceiling");
    }

    #[test]
    fn even_rounds_down() {
        assert_eq!((even(1920), even(1081), even(1)), (1920, 1080, 0));
    }

    #[test]
    fn rejects_silly_frame_rates() {
        let mut o = RecordOptions::default();
        assert!(o.validate().is_ok());
        o.fps = 0;
        assert!(o.validate().is_err());
        o.fps = 500;
        assert!(o.validate().is_err());
    }
}
