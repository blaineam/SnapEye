//! The state behind the Studio window's virtual camera card: what is chosen, what a press changes,
//! and the item the UI draws (see `design/STUDIO-UI.md`, "Virtual camera presses"). It holds no
//! devices: the app starts and stops the real camera when `enabled` changes and feeds frames.

use serde_json::{json, Value};

use crate::cable::{self, Platform};
use crate::capability::{capability, Os};
use crate::config::{Mirror, VcamConfig, VcamFormat, VcamSource};
use crate::health::Health;

#[derive(Clone, Debug)]
pub struct Controller {
    pub enabled: bool,
    pub mic_on: bool,
    pub cfg: VcamConfig,
    pub os: Os,
    /// macOS: the system extension is waiting for the user's approval.
    pub approval_pending: bool,
}

/// What a press asks the app to do besides updating the state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// Start or stop the camera (`enabled` already updated).
    CameraChanged,
    MicChanged,
    /// Restart or reconfigure with the new format/mirror/source.
    ConfigChanged,
}

pub fn format_id(f: VcamFormat) -> String {
    format!("{}x{}@{}", f.width, f.height, f.fps)
}

fn parse_format(id: &str) -> Option<VcamFormat> {
    let (size, fps) = id.split_once('@')?;
    let (w, h) = size.split_once('x')?;
    let f = VcamFormat {
        width: w.parse().ok()?,
        height: h.parse().ok()?,
        fps: fps.parse().ok()?,
    };
    VcamFormat::presets().contains(&f).then_some(f)
}

impl Controller {
    pub fn new(os: Os) -> Self {
        Controller {
            enabled: false,
            mic_on: false,
            cfg: VcamConfig::default(),
            os,
            approval_pending: false,
        }
    }

    pub fn press(&mut self, name: &str, arg: &Value) -> Effect {
        match name {
            "vcam_on" => {
                self.enabled = arg.as_bool().unwrap_or(!self.enabled);
                Effect::CameraChanged
            }
            "vcam_source" => {
                let layout = arg
                    .get("layout")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let src = match arg
                    .get("source")
                    .and_then(Value::as_str)
                    .or_else(|| arg.as_str())
                {
                    Some("program") => VcamSource::Program,
                    Some("preview") => VcamSource::Preview,
                    Some("slides") => VcamSource::SlidesOnly,
                    Some("layout") if !layout.is_empty() => VcamSource::Layout(layout),
                    _ => return Effect::None,
                };
                self.cfg.source = src;
                Effect::ConfigChanged
            }
            "vcam_format" => match arg.as_str().and_then(parse_format) {
                Some(f) => {
                    self.cfg.format = f;
                    Effect::ConfigChanged
                }
                None => Effect::None,
            },
            "vcam_mirror" => {
                self.cfg.mirror = Mirror {
                    horizontal: !self.cfg.mirror.horizontal,
                    ..self.cfg.mirror
                };
                Effect::ConfigChanged
            }
            "vcam_flip" => {
                self.cfg.mirror = Mirror {
                    vertical: !self.cfg.mirror.vertical,
                    ..self.cfg.mirror
                };
                Effect::ConfigChanged
            }
            "vmic_on" => {
                self.mic_on = arg.as_bool().unwrap_or(!self.mic_on);
                Effect::MicChanged
            }
            _ => Effect::None,
        }
    }

    /// The item for the UI. `health` is the running camera's, `outputs` the system's output device names.
    pub fn item(&self, health: Health, outputs: &[String]) -> Value {
        let cap = capability(self.os);
        let (source, layout) = match &self.cfg.source {
            VcamSource::Program | VcamSource::QuickOverlay => ("program", String::new()),
            VcamSource::Preview => ("preview", String::new()),
            VcamSource::SlidesOnly => ("slides", String::new()),
            VcamSource::Layout(n) => ("layout", n.clone()),
        };
        let state = match health {
            Health::Off | Health::Unavailable => "off",
            Health::Idle => "idle",
            Health::Live => "serving",
            Health::NoSignal => "nosignal",
        };
        let text = if self.approval_pending {
            "Waiting for you to approve SnapEye Camera in System Settings.".to_string()
        } else if self.enabled {
            format!("{}. {}", health.text(), cap.camera_text)
        } else {
            cap.camera_text.clone()
        };
        let mic = match self.os {
            Os::Linux { .. } => {
                json!({"mode": "switch", "on": self.mic_on, "guidance": cap.microphone_text})
            }
            Os::Windows { .. } | Os::MacOs => {
                let p = if matches!(self.os, Os::MacOs) {
                    Platform::MacOs
                } else {
                    Platform::Windows
                };
                let found = cable::find_cable(p, outputs);
                let guidance = cable::guidance(p, found.as_ref());
                json!({"mode": "cable", "cable": {"found": found.is_some(), "name": found.map(|c| c.send_to).unwrap_or_default()}, "guidance": guidance})
            }
            _ => {
                json!({"mode": "cable", "cable": {"found": false, "name": ""}, "guidance": cap.microphone_text})
            }
        };
        json!({
            "kind": "vcam",
            "available": cap.camera,
            "enabled": self.enabled,
            "state": if self.enabled { state } else { "off" },
            "source": source,
            "layout": layout,
            "format": format_id(self.cfg.format),
            "formats": VcamFormat::presets().iter().map(|f| json!([format_id(*f), format!("{}p{}", f.height, f.fps)])).collect::<Vec<_>>(),
            "mirror": self.cfg.mirror.horizontal,
            "flip": self.cfg.mirror.vertical,
            "capabilityText": text,
            "approval": self.approval_pending,
            "mic": mic,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_change_state() {
        let mut c = Controller::new(Os::Linux {
            pipewire: true,
            v4l2loopback: false,
        });
        assert_eq!(c.press("vcam_on", &Value::Null), Effect::CameraChanged);
        assert!(c.enabled);
        c.press(
            "vcam_source",
            &json!({"source": "layout", "layout": "Main Layout"}),
        );
        assert_eq!(c.cfg.source, VcamSource::Layout("Main Layout".into()));
        assert_eq!(
            c.press("vcam_source", &json!({"source": "layout"})),
            Effect::None
        );
        c.press("vcam_format", &json!("1920x1080@60"));
        assert_eq!(c.cfg.format, VcamFormat::MAX);
        assert_eq!(c.press("vcam_format", &json!("9999x1@1")), Effect::None);
        c.press("vcam_mirror", &Value::Null);
        c.press("vcam_flip", &Value::Null);
        assert!(c.cfg.mirror.horizontal && c.cfg.mirror.vertical);
        assert_eq!(c.press("vmic_on", &json!(true)), Effect::MicChanged);
        assert!(c.mic_on);
    }

    #[test]
    fn item_has_what_the_ui_needs() {
        let mut c = Controller::new(Os::Windows { build: 26100 });
        let off = c.item(Health::Off, &[]);
        assert_eq!(off["kind"], "vcam");
        assert_eq!(off["state"], "off");
        assert_eq!(off["format"], "1280x720@30");
        assert_eq!(off["formats"].as_array().unwrap().len(), 5);
        assert_eq!(off["mic"]["mode"], "cable");
        assert_eq!(off["mic"]["cable"]["found"], false);
        c.enabled = true;
        let on = c.item(
            Health::Live,
            &["CABLE Input (VB-Audio Virtual Cable)".into()],
        );
        assert_eq!(on["state"], "serving");
        assert_eq!(on["mic"]["cable"]["found"], true);
        assert!(on["capabilityText"].as_str().unwrap().contains("live"));
        let old = Controller::new(Os::Windows { build: 19045 }).item(Health::Off, &[]);
        assert_eq!(old["available"], false);
        let mut m = Controller::new(Os::MacOs);
        m.approval_pending = true;
        assert!(m.item(Health::Off, &[])["capabilityText"]
            .as_str()
            .unwrap()
            .contains("approve"));
        let phone = Controller::new(Os::Ios).item(Health::Off, &[]);
        assert_eq!(phone["available"], false);
    }
}
