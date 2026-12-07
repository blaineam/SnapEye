use crate::{game::GameModeSettings, hotkey::Hotkey, replay};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    Desktop,
    Clipboard,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSettings {
    pub system_audio: bool,
    pub microphone: bool,
    /// Clean up the microphone while recording (noise, hum, level), with the same self-tuning
    /// engine Studio uses. Off by default: the recording is the sound as the device heard it.
    #[serde(default)]
    pub clean_microphone: bool,
    /// With both on, keep them on separate audio tracks.
    pub separate_tracks: bool,
    /// Record only this application's sound (a program name such as `spotify`) instead of
    /// everything the computer plays. `None` records everything.
    #[serde(default)]
    pub app: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebcamSettings {
    pub overlay: bool,
    pub corner: Corner,
    /// Overlay width as a fraction of the capture width.
    pub size_fraction: f32,
    /// Also write the untouched full-resolution webcam stream to its own file.
    pub save_separate_full_res: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoSettings {
    pub fps: u32,
    pub show_cursor: bool,
    pub audio: AudioSettings,
    pub webcam: WebcamSettings,
    /// Prefer GPU encoders (NVENC / AMF / QSV / VAAPI); fall back to software.
    pub hardware_encode: bool,
    /// The lowest-overhead recording set-up for use while a game runs.
    #[serde(default)]
    pub game_mode: GameModeSettings,
}

/// The replay buffer: the last N seconds of the screen, kept in memory and saved on demand.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ReplaySettings {
    /// Keep the buffer running whenever SnapEye runs.
    pub enabled: bool,
    pub seconds: u32,
}

impl Default for ReplaySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            seconds: replay::DEFAULT_SECONDS,
        }
    }
}

/// Live captions while recording: a caption window over the screen, and `.srt` and `.vtt` files
/// beside the video. Recognition runs on this computer with Vosk (Apache-2.0) and a speech model
/// the user downloads; SnapEye ships neither.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct CaptionSettings {
    pub enabled: bool,
    /// The Vosk library (`libvosk.dll`).
    pub library: Option<PathBuf>,
    /// The unpacked speech model folder.
    pub model: Option<PathBuf>,
}

fn default_replay_hotkey() -> Hotkey {
    "Ctrl+Shift+7".parse().expect("default hotkey is valid")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hotkeys {
    pub screen: Hotkey,
    pub window: Hotkey,
    pub region: Hotkey,
    pub record: Hotkey,
    /// Save the replay buffer.
    #[serde(default = "default_replay_hotkey")]
    pub replay: Hotkey,
}

/// The phone remote: paired phones on the local network drive the app. Off until turned on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteSettings {
    pub enabled: bool,
    pub port: u16,
    /// Unused: the one shared secret of earlier builds, cleared when read. Each phone has its own now.
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// Start with the computer (the app lives in the tray).
    pub start_at_login: bool,
    /// Show a small preview after each capture.
    pub show_thumbnail: bool,
    /// Wait this many seconds after choosing a capture, to arrange the screen first.
    pub capture_delay_seconds: u32,
    pub destination: Destination,
    pub folder: Option<PathBuf>,
    pub image_format: ImageFormat,
    pub video: VideoSettings,
    #[serde(default)]
    pub replay: ReplaySettings,
    #[serde(default)]
    pub captions: CaptionSettings,
    pub hotkeys: Hotkeys,
    pub remote: RemoteSettings,
}

impl Settings {
    /// How long to wait between choosing a capture and taking it: a moment for the toolbar to
    /// get out of the way, plus the countdown the user chose.
    pub fn capture_wait(&self) -> Duration {
        Duration::from_millis(250 + 1000 * u64::from(self.capture_delay_seconds.min(30)))
    }
}

impl Default for Settings {
    fn default() -> Self {
        let hk = |s: &str| s.parse().expect("default hotkey is valid");
        Self {
            start_at_login: true,
            show_thumbnail: true,
            capture_delay_seconds: 0,
            destination: Destination::Desktop,
            folder: None,
            image_format: ImageFormat::Png,
            video: VideoSettings {
                fps: 60,
                show_cursor: true,
                audio: AudioSettings {
                    system_audio: true,
                    microphone: false,
                    clean_microphone: false,
                    separate_tracks: false,
                    app: None,
                },
                webcam: WebcamSettings {
                    overlay: false,
                    corner: Corner::BottomRight,
                    size_fraction: 0.2,
                    save_separate_full_res: false,
                },
                hardware_encode: true,
                game_mode: GameModeSettings::default(),
            },
            replay: ReplaySettings::default(),
            captions: CaptionSettings::default(),
            // Windows/Linux analogues of Cmd+Shift+3/4/5.
            hotkeys: Hotkeys {
                screen: hk("Ctrl+Shift+3"),
                region: hk("Ctrl+Shift+4"),
                window: hk("Ctrl+Shift+5"),
                record: hk("Ctrl+Shift+6"),
                replay: hk("Ctrl+Shift+7"),
            },
            remote: RemoteSettings {
                enabled: false,
                port: 7878,
                token: String::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_roundtrip_json() {
        let s = Settings::default();
        let j = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(back.video.fps, 60);
        assert_eq!(back.hotkeys.region.to_string(), "Ctrl+Shift+4");
        assert_eq!(back.hotkeys.replay.to_string(), "Ctrl+Shift+7");
        assert_eq!(back.replay, ReplaySettings::default());
        assert_eq!(back.replay.seconds, 30);
        assert!(!back.video.game_mode.enabled && back.video.audio.app.is_none());
    }

    #[test]
    fn settings_saved_by_an_older_version_still_load() {
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v["video"].as_object_mut().unwrap().remove("game_mode");
        v["video"]["audio"].as_object_mut().unwrap().remove("app");
        v.as_object_mut().unwrap().remove("replay");
        v.as_object_mut().unwrap().remove("captions");
        v["hotkeys"].as_object_mut().unwrap().remove("replay");
        let s: Settings = serde_json::from_value(v).unwrap();
        assert_eq!(s.replay.seconds, 30);
        assert_eq!(s.hotkeys.replay.to_string(), "Ctrl+Shift+7");
    }

    #[test]
    fn the_capture_countdown_adds_to_the_moment_for_the_toolbar_to_leave() {
        let mut s = Settings::default();
        assert_eq!(s.capture_wait(), Duration::from_millis(250));
        s.capture_delay_seconds = 3;
        assert_eq!(s.capture_wait(), Duration::from_millis(3250));
        s.capture_delay_seconds = 9999;
        assert_eq!(
            s.capture_wait(),
            Duration::from_millis(30_250),
            "capped at 30 s like the toolbar"
        );
    }
}
