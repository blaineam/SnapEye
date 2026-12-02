use crate::hotkey::Hotkey;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
    /// With both on, keep them on separate audio tracks.
    pub separate_tracks: bool,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hotkeys {
    pub screen: Hotkey,
    pub window: Hotkey,
    pub region: Hotkey,
    pub record: Hotkey,
}

/// The phone remote: a page on the local network that drives the app. Off until turned on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteSettings {
    pub enabled: bool,
    pub port: u16,
    /// The secret in the pairing link. Made by the app the first time the remote is switched on.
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
    pub hotkeys: Hotkeys,
    pub remote: RemoteSettings,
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
                    separate_tracks: false,
                },
                webcam: WebcamSettings {
                    overlay: false,
                    corner: Corner::BottomRight,
                    size_fraction: 0.2,
                    save_separate_full_res: false,
                },
                hardware_encode: true,
            },
            // Windows/Linux analogues of Cmd+Shift+3/4/5.
            hotkeys: Hotkeys {
                screen: hk("Ctrl+Shift+3"),
                region: hk("Ctrl+Shift+4"),
                window: hk("Ctrl+Shift+5"),
                record: hk("Ctrl+Shift+6"),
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
    }
}
