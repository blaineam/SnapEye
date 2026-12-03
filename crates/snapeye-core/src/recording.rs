//! Types for screen recording. A backend turns a [`CaptureTarget`] into a video
//! file and hands back a [`Recording`] to stop it.

use crate::{camera::WebcamOptions, game::Overhead, Error, Result};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// A listener on the sound being recorded, for things that work from it as it happens (live
/// captions). Called for every block of every audio track with the track number, the block's time
/// in 100 ns ticks since recording began, and 48 kHz stereo 16-bit PCM. It runs on the audio
/// thread, so it must be quick and must not block.
#[derive(Clone)]
pub struct AudioTap(pub Arc<AudioTapFn>);

/// The callback an [`AudioTap`] holds.
pub type AudioTapFn = dyn Fn(usize, i64, &[u8]) + Send + Sync;

impl std::fmt::Debug for AudioTap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AudioTap")
    }
}

/// One application whose sound is recorded on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioApp {
    /// A process id, as `snapeye audio-apps` lists.
    Pid(u32),
    /// A program name such as `spotify` or `spotify.exe`, matched without regard to case.
    Name(String),
}

impl AudioApp {
    /// `--audio-app 1234` is a process id; anything else is a name.
    pub fn parse(s: &str) -> Option<AudioApp> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        Some(match s.parse::<u32>() {
            Ok(pid) if pid != 0 => AudioApp::Pid(pid),
            _ => AudioApp::Name(s.to_owned()),
        })
    }

    /// Does a program called `exe` (for example `Spotify.exe`) match this name?
    pub fn matches_name(&self, exe: &str) -> bool {
        let AudioApp::Name(n) = self else {
            return false;
        };
        let strip = |s: &str| {
            let s = s.trim().to_ascii_lowercase();
            s.strip_suffix(".exe").map(str::to_owned).unwrap_or(s)
        };
        strip(n) == strip(exe)
    }
}

/// An application that is playing, or could play, sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioAppInfo {
    pub pid: u32,
    /// The program's name without `.exe`.
    pub name: String,
    /// It has an audio session open on the default output right now.
    pub playing: bool,
}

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
    /// Run the microphone through the self-tuning clean-up (`snapeye_core::micclean`).
    pub clean_microphone: bool,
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
    /// Record only this application's sound instead of everything the computer plays.
    /// Takes the place of `system_audio`.
    pub audio_app: Option<AudioApp>,
    /// Hear the sound as it is recorded (see [`AudioTap`]).
    pub audio_tap: Option<AudioTap>,
    /// Game mode: the recorder backs off to cost a running game the least (see `game::apply`).
    pub game_mode: bool,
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
            clean_microphone: false,
            separate_tracks: false,
            audio_optional: false,
            audio_offset_ms: 0,
            webcam: None,
            audio_app: None,
            audio_tap: None,
            game_mode: false,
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
    /// What the recording has cost the machine so far, if the backend can measure it.
    fn overhead(&self) -> Option<Overhead> {
        None
    }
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
    fn audio_app_numbers_are_process_ids_and_words_are_names() {
        assert_eq!(AudioApp::parse("1234"), Some(AudioApp::Pid(1234)));
        assert_eq!(
            AudioApp::parse(" spotify "),
            Some(AudioApp::Name("spotify".into()))
        );
        assert_eq!(AudioApp::parse("0"), Some(AudioApp::Name("0".into())));
        assert_eq!(AudioApp::parse("  "), None);
        let n = AudioApp::parse("Spotify").unwrap();
        assert!(n.matches_name("spotify.exe") && n.matches_name("SPOTIFY"));
        assert!(!n.matches_name("spotify-helper.exe"));
        assert!(AudioApp::parse("tone-a.EXE")
            .unwrap()
            .matches_name("tone-a"));
        assert!(!AudioApp::Pid(5).matches_name("5"));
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
