//! Studio mode in the tray app: the window, and the engine behind it.
//!
//! Studio is a mode of SnapEye, not a second program. Nothing here runs until Studio is opened
//! (tray "Open Studio", the Start menu, or `SnapEye.exe --studio`): the engine is created by the
//! first request from the Studio window and dropped again when the window closes, so quick mode
//! pays nothing for it. The page (`ui/studio/`) speaks `design/STUDIO-PROTOCOL.md`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;
use studio_audio::mixer::{Bus, Channel};
use studio_audio::plugin::fake::FakeHost;
use studio_audio::plugin::{ChainSpec, SlotSpec};
use studio_audio_rt::engine::Engine as AudioEngine;
use studio_audio_rt::hosts::{BuiltinHost, CompositeHost};
use studio_auto::{Autopilot, DirectorConfig, Grammar, Hypothesis};
use studio_camera::surface::CameraRig;
use studio_clean::plugin::CleanPlugin;
use studio_clean::{Feature, LearnState, LoudnessPreset, Role, Settings, SourceKind as CleanKind};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Micros;
use studio_core::ui::{dispatch, PressError, Projected, StateView, Surface};
use studio_io::cameras::CameraManager;
use studio_io::secrets::{default_store, SecretStore};
use studio_video::caption::{CaptionCue, CaptionLayer, CaptionPosition, CaptionStyle};
use studio_video::engine::Engine as VideoEngine;
use studio_video::program::Program;
use studio_video::sources::ColorSource;
use studio_video::{Gpu, Prefer};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

/// The switcher (with the auto-director) and the mixer presented as one surface: states are merged
/// and a press goes to the first part that knows the id. (`studio-io` has the same join for the
/// control surfaces; it is not linked here because it brings in the network stack, which Studio's
/// window does not need yet.)
#[derive(Default)]
pub struct CompositeSurface {
    parts: Vec<Box<dyn Surface + Send>>,
}

impl CompositeSurface {
    fn with(mut self, part: impl Surface + Send + 'static) -> Self {
        self.parts.push(Box::new(part));
        self
    }
}

impl Surface for CompositeSurface {
    fn state(&self) -> StateView {
        let mut out = StateView::default();
        for (i, p) in self.parts.iter().enumerate() {
            let s = p.state();
            if i == 0 {
                out.title = s.title;
                out.status = s.status;
                out.preview = s.preview;
            }
            out.live |= s.live;
            out.controls.extend(s.controls);
            out.options.extend(s.options);
            out.items.extend(s.items);
        }
        out
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        for p in &mut self.parts {
            match p.press(now, id, arg) {
                Err(PressError::Unknown(_)) => continue,
                other => return other,
            }
        }
        Err(PressError::Unknown(id.into()))
    }

    fn set_option(&mut self, now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        for p in &mut self.parts {
            match p.set_option(now, id, value) {
                Err(PressError::Unknown(_)) => continue,
                other => return other,
            }
        }
        Err(PressError::Unknown(id.into()))
    }
}

/// A first project so Studio is usable the moment it opens: three scenes over test-colour
/// sources. The setup page replaces them with the real cameras.
pub fn starter_project() -> Project {
    let mut p = Project::new("My show");
    let colour = |id: &str, name: &str, rgba: [u8; 4]| Source {
        id: id.into(),
        name: name.into(),
        kind: SourceKind::Color { rgba },
    };
    p.sources = vec![
        colour("cam1", "Camera 1", [59, 111, 214, 255]),
        colour("cam2", "Camera 2", [43, 154, 138, 255]),
        colour("standby", "Standby card", [74, 85, 104, 255]),
    ];
    let scene = |id: &str, name: &str, src: &str| Scene {
        id: id.into(),
        name: name.into(),
        layers: vec![Layer::full(src)],
    };
    p.scenes = vec![
        scene("wide", "Wide", "cam2"),
        scene("pulpit", "Pulpit", "cam1"),
        scene("standby", "Please stand by", "standby"),
    ];
    p
}

/// Live captions as the page controls them. Cues arrive from a recogniser once a speech model and
/// a microphone are attached (not yet); until then they are typed in to rehearse the look.
#[derive(Clone)]
pub struct Captions {
    enabled: bool,
    burn: bool,
    hidden: bool,
    position: CaptionPosition,
    size: &'static str,
    sidecar: bool,
    stream: bool,
    delay_us: Micros,
    cues: Vec<CaptionCue>,
    next_id: u64,
    now: Micros,
}

impl Default for Captions {
    fn default() -> Self {
        Captions {
            enabled: false,
            burn: true,
            hidden: false,
            position: CaptionPosition::Bottom,
            size: "medium",
            sidecar: true,
            stream: false,
            delay_us: 6_000_000,
            cues: vec![],
            next_id: 1,
            now: 0,
        }
    }
}

impl Captions {
    fn layer(&self) -> Option<CaptionLayer> {
        if !(self.enabled && self.burn && !self.hidden) {
            return None;
        }
        let style = CaptionStyle {
            position: self.position,
            text_height_pct: match self.size {
                "small" => 3.5,
                "large" => 7.0,
                _ => 5.0,
            },
            ..CaptionStyle::default()
        };
        let mut l = CaptionLayer::new(style, self.delay_us);
        for c in &self.cues {
            l.push(c.clone());
        }
        Some(l)
    }

    fn item(&self) -> Value {
        let shift = self.delay_us;
        let on_air = self
            .cues
            .iter()
            .rev()
            .find(|c| c.start + shift <= self.now && self.now < c.end + shift)
            .map(|c| c.text.clone())
            .unwrap_or_default();
        let hearing = self
            .cues
            .iter()
            .rev()
            .find(|c| c.start <= self.now && self.now < c.end)
            .map(|c| c.text.clone())
            .unwrap_or_default();
        serde_json::json!({
            "kind": "captions", "enabled": self.enabled, "burn": self.burn, "hidden": self.hidden,
            "position": match self.position { CaptionPosition::Top => "top", _ => "bottom" },
            "size": self.size, "sidecar": self.sidecar, "stream": self.stream,
            "delayMs": self.delay_us / 1000,
            "model": {"present": false, "name": "", "why": "No speech model is installed yet: type lines to rehearse the look"},
            "hearing": hearing, "onAir": on_air,
            "cues": self.cues.iter().map(|c| serde_json::json!({"id": c.id, "start": c.start / 1000, "end": c.end / 1000, "text": c.text, "fixed": false})).collect::<Vec<_>>(),
        })
    }
}

fn start_media(v: &mut VideoEngine, now: Micros, dir: &std::path::Path) -> Result<(), PressError> {
    let Some(factory) = studio_video::default_sinks(true) else {
        let _ = std::fs::remove_dir(dir);
        return Err(PressError::Refused(
            "No H.264 encoder found (install GStreamer with x264 or VideoToolbox)".into(),
        ));
    };
    v.start_recording(now, dir, factory)
        .map_err(|e| PressError::Refused(e.to_string()))
}

/// One clean-up instance per feed (two on the master bus, one per side), controlled together.
type CleanControls = Arc<Mutex<Vec<(String, studio_clean::plugin::Control)>>>;

/// The clean-up check boxes of every feed as a surface: items and presses of the page's panel.
struct CleanSurface {
    controls: CleanControls,
    feeds: Vec<String>,
}

fn kind_name(k: CleanKind) -> &'static str {
    match k {
        CleanKind::Voice => "voice",
        CleanKind::Music => "music",
        CleanKind::Instrument => "instrument",
        CleanKind::Room => "room",
        CleanKind::Auto => "unknown",
    }
}

fn feature_of<'a>(s: &'a mut Settings, id: &str) -> Option<&'a mut Feature> {
    Some(match id {
        "tone" => &mut s.tone,
        "level" => &mut s.level,
        "noise" => &mut s.noise,
        "hum" => &mut s.hum,
        "gate" => &mut s.gate,
        "deess" => &mut s.deess,
        "room" => &mut s.room,
        "feedback" => &mut s.feedback,
        "ducking" => &mut s.ducking,
        "masking" => &mut s.masking,
        "loudness" => &mut s.loudness,
        "limiter" => &mut s.limiter,
        _ => return None,
    })
}

impl CleanSurface {
    fn of(&self, feed: &str) -> Vec<studio_clean::plugin::Control> {
        self.controls
            .lock()
            .map(|c| {
                c.iter()
                    .filter(|(f, _)| f == feed)
                    .map(|(_, c)| c.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn edit(
        &self,
        feed: &str,
        f: impl Fn(&mut Settings) -> Result<(), PressError>,
    ) -> Result<(), PressError> {
        let cs = self.of(feed);
        let first = cs
            .first()
            .ok_or_else(|| PressError::Refused(format!("no channel '{feed}'")))?;
        let mut s = first.settings();
        f(&mut s)?;
        for c in &cs {
            c.set_settings(s.clone());
        }
        Ok(())
    }
}

impl Surface for CleanSurface {
    fn state(&self) -> StateView {
        let mut items = vec![];
        for feed in &self.feeds {
            let cs = self.of(feed);
            let Some(c) = cs.first() else { continue };
            let mut s = c.settings();
            let status = c.status();
            let master = feed == "master";
            let ids: &[&str] = if master {
                &["tone", "level", "loudness", "limiter"]
            } else {
                &[
                    "tone", "level", "noise", "hum", "gate", "deess", "room", "feedback", "masking",
                ]
            };
            let mut features = serde_json::Map::new();
            for id in ids {
                let f = *feature_of(&mut s, id).expect("a known feature");
                let working = status.map_or(0.0, |st| st.working(id));
                features.insert(
                    (*id).into(),
                    serde_json::json!({"on": f.on, "strength": f.strength, "working": working}),
                );
            }
            let mut item = serde_json::json!({
                "kind": "cleanup", "channel": feed, "bypass": s.bypass,
                "frozen": status.is_some_and(|st| st.frozen),
                "source": status.map_or("unknown", |st| kind_name(st.kind)),
                "learn": match c.learn_state() { LearnState::Idle => "idle", LearnState::Learning => "learning", LearnState::Learned => "learned" },
                "features": features,
            });
            if master {
                let (preset, lufs) = match s.master.preset {
                    LoudnessPreset::Broadcast => ("broadcast", -23.0),
                    LoudnessPreset::Web => ("web", -16.0),
                    LoudnessPreset::WebLoud => ("webloud", -14.0),
                    LoudnessPreset::Podcast => ("podcast", -16.0),
                    LoudnessPreset::Custom(l) => ("custom", f64::from(l)),
                };
                item["loudness"] = serde_json::json!({"preset": preset, "lufs": lufs, "truePeak": s.master.ceiling_dbtp});
            }
            items.push(item);
        }
        StateView {
            items,
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        if !id.starts_with("cleanup_") {
            return Err(PressError::Unknown(id.into()));
        }
        let a = arg.ok_or_else(|| PressError::Refused("Say which feed".into()))?;
        let feed = a
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let feature = a
            .get("feature")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let no_feature = || PressError::Refused("This feed doesn't have that clean-up".into());
        // only the controls this feed shows can be pressed
        let master = feed == "master";
        let offered: &[&str] = if master {
            &["tone", "level", "loudness", "limiter"]
        } else {
            &[
                "tone", "level", "noise", "hum", "gate", "deess", "room", "feedback", "masking",
            ]
        };
        if matches!(id, "cleanup_feature" | "cleanup_strength")
            && !offered.contains(&feature.as_str())
        {
            return Err(no_feature());
        }
        match id {
            "cleanup_feature" => {
                let on = a.get("on").and_then(Value::as_bool);
                self.edit(&feed, |s| {
                    let f = feature_of(s, &feature).ok_or_else(no_feature)?;
                    f.on = on.unwrap_or(!f.on);
                    Ok(())
                })
            }
            "cleanup_strength" => {
                let v = a
                    .get("value")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| PressError::Refused("Give a strength from 0 to 1".into()))?;
                self.edit(&feed, |s| {
                    feature_of(s, &feature).ok_or_else(no_feature)?.strength =
                        v.clamp(0.0, 1.0) as f32;
                    Ok(())
                })
            }
            "cleanup_bypass" => {
                let on = a.get("on").and_then(Value::as_bool);
                self.edit(&feed, |s| {
                    s.bypass = on.unwrap_or(!s.bypass);
                    Ok(())
                })
            }
            "cleanup_learn" => {
                let cs = self.of(&feed);
                if cs.is_empty() {
                    return Err(PressError::Refused(format!("no channel '{feed}'")));
                }
                let any_on = cs[0].settings().clone();
                let mut any_on = any_on;
                let ticked = [
                    "tone", "level", "noise", "hum", "gate", "deess", "room", "feedback",
                    "loudness", "limiter",
                ]
                .iter()
                .any(|f| feature_of(&mut any_on, f).is_some_and(|f| f.on));
                if !ticked {
                    return Err(PressError::Refused(
                        "Tick at least one clean-up first".into(),
                    ));
                }
                cs.iter().for_each(|c| c.learn());
                Ok(())
            }
            "cleanup_freeze" => {
                let cs = self.of(&feed);
                let first = cs
                    .first()
                    .ok_or_else(|| PressError::Refused(format!("no channel '{feed}'")))?;
                if first.learn_state() != LearnState::Learned {
                    return Err(PressError::Refused(
                        "Press Learn first: there is nothing to hold yet".into(),
                    ));
                }
                let now = first.status().is_some_and(|st| st.frozen);
                let on = a.get("on").and_then(Value::as_bool).unwrap_or(!now);
                cs.iter().for_each(|c| c.set_frozen(on));
                Ok(())
            }
            "cleanup_loudness" => {
                let p = match a.get("preset").and_then(Value::as_str) {
                    Some("broadcast") => LoudnessPreset::Broadcast,
                    Some("web") => LoudnessPreset::Web,
                    Some("webloud") => LoudnessPreset::WebLoud,
                    Some("podcast") => LoudnessPreset::Podcast,
                    _ => return Err(PressError::Refused("Pick broadcast, web or podcast".into())),
                };
                if feed != "master" {
                    return Err(PressError::Refused("Loudness is set on the master".into()));
                }
                self.edit(&feed, |s| {
                    s.master.preset = p;
                    Ok(())
                })
            }
            _ => Err(PressError::Unknown(id.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _value: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}

/// Put a clean-up on each microphone and on the master bus; returns the surface that drives them.
fn clean_chains(audio: &mut AudioEngine, feeds: &[&str]) -> CleanSurface {
    let controls: CleanControls = Arc::new(Mutex::new(vec![]));
    let mut builtin = BuiltinHost::default();
    let mut ids: Vec<String> = feeds.iter().map(|f| (*f).to_string()).collect();
    ids.push("master".into());
    for feed in &ids {
        let (c, f) = (controls.clone(), feed.clone());
        let role = if feed == "master" {
            Role::Master
        } else {
            Role::Feed
        };
        builtin.register(&format!("builtin:clean:{feed}"), "Clean-up", move |rate| {
            let (p, ctl) = CleanPlugin::new(rate, role, Settings::default());
            if let Ok(mut v) = c.lock() {
                v.push((f.clone(), ctl));
            }
            Box::new(p)
        });
    }
    let mut other = FakeHost;
    let mut host = CompositeHost {
        builtin: &mut builtin,
        other: &mut other,
    };
    let spec = |feed: &str| ChainSpec {
        slots: vec![SlotSpec {
            plugin: format!("builtin:clean:{feed}"),
            bypass: false,
            state: None,
        }],
    };
    for f in feeds {
        audio.set_input_chain(f, &spec(f), &mut host);
    }
    audio.set_bus_chain("master", &spec("master"), &mut host);
    CleanSurface {
        controls,
        feeds: ids,
    }
}

/// The virtual camera and microphone as the page controls them. The camera runs on Windows (the
/// Media Foundation virtual camera fed from the program); elsewhere the card says what is missing.
struct VcamHost {
    ctl: studio_vcam::controller::Controller,
    #[cfg(windows)]
    running: Option<WinVcam>,
    #[cfg(target_os = "linux")]
    lin: Option<studio_vcam::platform::linux::LinuxCamera>,
    #[cfg(target_os = "linux")]
    lmic: Option<studio_vcam::platform::linux::LinuxMic>,
}

/// The virtual camera is created in the multithreaded COM apartment (`VirtualCamera::start`), where
/// its interface may be used and released from any thread; it is only ever dropped, never called.
#[cfg(windows)]
#[allow(dead_code)] // held only to keep the camera alive until it is dropped
pub(crate) struct CamHandle(pub(crate) studio_vcam::platform::windows::VirtualCamera);
#[cfg(windows)]
// SAFETY: see above; the handle is only held to keep the camera alive and dropped once.
unsafe impl Send for CamHandle {}

#[cfg(windows)]
struct WinVcam {
    session: studio_vcam::session::Session,
    cam: Option<CamHandle>,
    ring_file: std::path::PathBuf,
}

#[cfg(windows)]
impl Drop for WinVcam {
    fn drop(&mut self) {
        drop(self.cam.take());
        let _ = studio_vcam::platform::windows::unregister_source(
            studio_vcam::platform::windows::Scope::CurrentUser,
        );
        studio_vcam::platform::windows::remove_ring_dir(&self.ring_file);
    }
}

fn this_os() -> studio_vcam::capability::Os {
    #[cfg(windows)]
    return studio_vcam::capability::Os::Windows {
        build: studio_vcam::platform::windows::build_number(),
    };
    #[cfg(target_os = "linux")]
    return studio_vcam::capability::Os::Linux {
        pipewire: studio_vcam::platform::linux::pipewire_running(),
        v4l2loopback: studio_vcam::platform::linux::v4l2loopback_present(),
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    studio_vcam::capability::Os::Linux {
        pipewire: false,
        v4l2loopback: false,
    }
}

impl VcamHost {
    fn new() -> Self {
        VcamHost {
            ctl: studio_vcam::controller::Controller::new(this_os()),
            #[cfg(windows)]
            running: None,
            #[cfg(target_os = "linux")]
            lin: None,
            #[cfg(target_os = "linux")]
            lmic: None,
        }
    }

    #[cfg(windows)]
    fn start(&mut self) -> Result<(), String> {
        use studio_vcam::platform::windows as w;
        if !w::supported() {
            return Err(studio_vcam::capability::capability(this_os()).camera_text);
        }
        let dll = std::env::current_exe()
            .ok()
            .map(|p| p.with_file_name("studio_vcam_mf.dll"))
            .filter(|d| d.exists())
            .ok_or("The camera component (studio_vcam_mf.dll) is not next to SnapEye.")?;
        let pd = std::env::var_os("ProgramData")
            .map(std::path::PathBuf::from)
            .ok_or("ProgramData is not set")?;
        let ring_file = studio_vcam::platform::windows_layout::ring_path(&pd, "camera");
        w::prepare_ring_dir(&ring_file).map_err(|e| e.to_string())?;
        let fmt = self.ctl.cfg.format;
        let ring = studio_vcam::ring::Ring::create_file(
            &ring_file,
            studio_vcam::ring::DEFAULT_SLOTS,
            studio_vcam::config::VcamFormat::MAX,
            fmt,
        )
        .map_err(|e| e.to_string())?;
        w::register_source(&dll, w::Scope::CurrentUser).map_err(|e| e.to_string())?;
        let cam = w::VirtualCamera::start("SnapEye Camera").map_err(|e| {
            let _ = w::unregister_source(w::Scope::CurrentUser);
            e.to_string()
        })?;
        let session =
            studio_vcam::session::Session::start(ring, self.ctl.cfg.clone(), Instant::now())
                .map_err(|e| e.to_string())?;
        self.running = Some(WinVcam {
            session,
            cam: Some(CamHandle(cam)),
            ring_file,
        });
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn start(&mut self) -> Result<(), String> {
        self.lin = Some(studio_vcam::platform::linux::LinuxCamera::start(
            self.ctl.cfg.clone(),
        )?);
        Ok(())
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    fn start(&mut self) -> Result<(), String> {
        Err("The virtual camera from Studio needs Windows or Linux for now; on a Mac it comes with the signed app".into())
    }

    fn stop(&mut self) {
        #[cfg(windows)]
        {
            self.running = None;
        }
        #[cfg(target_os = "linux")]
        {
            self.lin = None;
        }
    }

    /// Only the program and the preview have pictures to send; a layout or slides-only camera
    /// needs the compositor to render them for the camera and is not built.
    fn source_available(&self) -> bool {
        matches!(
            self.ctl.cfg.source,
            studio_vcam::config::VcamSource::Program
                | studio_vcam::config::VcamSource::Preview
                | studio_vcam::config::VcamSource::QuickOverlay
        )
    }

    fn wants_preview(&self) -> bool {
        self.ctl.enabled
            && matches!(
                self.ctl.cfg.source,
                studio_vcam::config::VcamSource::Preview
            )
    }

    #[cfg(target_os = "linux")]
    fn start_mic(&mut self) -> Result<(), String> {
        self.lmic = Some(
            studio_vcam::platform::linux::LinuxMic::start("SnapEye Microphone").map_err(|e| {
                format!(
                    "The virtual microphone needs PipeWire or PulseAudio with pactl and pacat: {e}"
                )
            })?,
        );
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    fn start_mic(&mut self) -> Result<(), String> {
        Err(studio_vcam::capability::capability(this_os()).microphone_text)
    }

    fn stop_mic(&mut self) {
        #[cfg(target_os = "linux")]
        {
            self.lmic = None;
        }
    }

    /// One block of program audio for the virtual microphone.
    fn send_audio(&mut self, l: &[f32], r: &[f32]) {
        #[cfg(target_os = "linux")]
        if let Some(m) = &mut self.lmic {
            if m.push(l, r).is_err() {
                self.lmic = None;
                self.ctl.mic_on = false;
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = (l, r);
    }

    fn press(&mut self, id: &str, arg: &Value) -> Result<(), PressError> {
        use studio_vcam::controller::Effect;
        let before = self.ctl.cfg.source.clone();
        let effect = self.ctl.press(id, arg);
        if !self.source_available() {
            self.ctl.cfg.source = before;
            return Err(PressError::Refused(
                "That camera source is not available yet: the camera can send the program or the preview".into(),
            ));
        }
        match effect {
            Effect::CameraChanged => {
                if self.ctl.enabled {
                    if let Err(e) = self.start() {
                        self.ctl.enabled = false;
                        return Err(PressError::Refused(e));
                    }
                } else {
                    self.stop();
                }
            }
            Effect::ConfigChanged => {
                #[cfg(windows)]
                if let Some(r) = &mut self.running {
                    let now = Instant::now();
                    let _ = r.session.set_format(self.ctl.cfg.format, now);
                    r.session.set_mirror(self.ctl.cfg.mirror);
                }
                #[cfg(target_os = "linux")]
                if let Some(c) = &mut self.lin {
                    let now = Instant::now();
                    let _ = c.session().set_format(self.ctl.cfg.format, now);
                    c.session().set_mirror(self.ctl.cfg.mirror);
                }
            }
            Effect::MicChanged => {
                if self.ctl.mic_on {
                    if let Err(e) = self.start_mic() {
                        self.ctl.mic_on = false;
                        return Err(PressError::Refused(e));
                    }
                } else {
                    self.stop_mic();
                }
            }
            Effect::None => {}
        }
        Ok(())
    }

    fn health(&mut self) -> studio_vcam::health::Health {
        #[cfg(windows)]
        if let Some(r) = &mut self.running {
            return r.session.health(Instant::now());
        }
        #[cfg(target_os = "linux")]
        if let Some(c) = &mut self.lin {
            return c.session().health(Instant::now());
        }
        studio_vcam::health::Health::Off
    }

    /// One program picture for the camera (only when the camera sends the program).
    fn send(&mut self, rgba: &[u8], w: u32, h: u32, preview: Option<&(u32, u32, Vec<u8>)>) {
        let picture: (&[u8], u32, u32) = match (&self.ctl.cfg.source, preview) {
            (studio_vcam::config::VcamSource::Preview, Some((pw, ph, px))) => (px, *pw, *ph),
            _ => (rgba, w, h),
        };
        let (rgba, w, h) = picture;
        #[cfg(target_os = "linux")]
        if let Some(c) = &mut self.lin {
            let now = Instant::now();
            let _ = c.session().send_rgba(rgba, w, h, now);
            let _ = c.session().tick(now);
        }
        #[cfg(windows)]
        let available = self.source_available();
        #[cfg(windows)]
        if let Some(r) = &mut self.running {
            let now = Instant::now();
            if available {
                let _ = r.session.send_rgba(rgba, w, h, now);
            }
            let _ = r.session.tick(now);
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = (rgba, w, h);
    }
}

struct VcamSurface(Arc<Mutex<VcamHost>>);

impl Surface for VcamSurface {
    fn state(&self) -> StateView {
        let Ok(mut h) = self.0.lock() else {
            return StateView::default();
        };
        let health = h.health();
        StateView {
            items: vec![h.ctl.item(health, &[])],
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        if !(id.starts_with("vcam_") || id == "vmic_on") {
            return Err(PressError::Unknown(id.into()));
        }
        let null = Value::Null;
        self.0
            .lock()
            .map_err(|_| PressError::Refused("The engine stopped".into()))?
            .press(id, arg.unwrap_or(&null))
    }

    fn set_option(&mut self, _now: Micros, id: &str, _value: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}

/// The video engine (when the machine has a graphics adapter) with the autopilot beside it, in
/// one lock so the tick thread and the page's requests take turns.
pub struct Rig {
    video: Option<VideoEngine>,
    /// The studio when there is no video engine to own it.
    bare: Option<Studio>,
    pilot: Autopilot,
    captions: Captions,
    /// What the page should say about the last thing that finished (a saved recording).
    note: String,
    recording_dir: Option<std::path::PathBuf>,
    /// The adapter in use, `None` without video; software rendering is said so.
    adapter: Option<(String, bool)>,
}

impl Rig {
    fn studio(&self) -> &Studio {
        match &self.video {
            Some(v) => &v.studio,
            None => self.bare.as_ref().expect("a studio"),
        }
    }
    /// Record from the page: every camera to its own file plus the program, in a new folder next
    /// to the screenshots, and the edit list and manifest when it stops.
    fn press_record(&mut self, now: Micros) -> Result<(), PressError> {
        let refuse = |m: String| PressError::Refused(m);
        let Some(v) = &mut self.video else {
            return Err(refuse("There is no video engine to record".into()));
        };
        if v.studio.recording() {
            let m = v.stop_recording(now).map_err(|e| refuse(e.to_string()))?;
            let place = self
                .recording_dir
                .take()
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            self.note = format!(
                "Saved {} camera files and the program to {place}",
                m.sources.len()
            );
            if !m.problems.is_empty() {
                self.note.push_str(&format!(
                    ". {} problems: {}",
                    m.problems.len(),
                    m.problems.join("; ")
                ));
            }
            return Ok(());
        }
        let settings = snapeye_output::load_settings();
        let base = snapeye_output::new_file_path(&settings, "studio")
            .map_err(|e| refuse(e.to_string()))?;
        let dir = base.with_extension("");
        std::fs::create_dir_all(&dir)
            .map_err(|e| refuse(format!("Could not make {}: {e}", dir.display())))?;
        start_media(v, now, &dir)?;
        self.recording_dir = Some(dir);
        Ok(())
    }

    fn refresh_captions(&mut self) {
        let layer = self.captions.layer();
        if let Some(v) = &mut self.video {
            v.set_captions(layer);
        }
    }

    fn press_captions(
        &mut self,
        now: Micros,
        id: &str,
        arg: Option<&Value>,
    ) -> Result<(), PressError> {
        let bad = |m: &str| PressError::Refused(m.into());
        let flag = |c: bool| arg.and_then(Value::as_bool).unwrap_or(!c);
        let c = &mut self.captions;
        match id {
            "captions_on" => {
                c.enabled = flag(c.enabled);
                if c.enabled {
                    c.hidden = false;
                }
            }
            "captions_burn" => c.burn = flag(c.burn),
            "captions_hide" => c.hidden = flag(c.hidden),
            "captions_sidecar" => c.sidecar = flag(c.sidecar),
            "captions_stream" => c.stream = flag(c.stream),
            "caption_position" => {
                c.position = match arg.and_then(Value::as_str) {
                    Some("top") => CaptionPosition::Top,
                    Some("bottom") => CaptionPosition::Bottom,
                    _ => return Err(bad("Captions go at the top or the bottom")),
                }
            }
            "caption_size" => {
                c.size = match arg.and_then(Value::as_str) {
                    Some("small") => "small",
                    Some("medium") => "medium",
                    Some("large") => "large",
                    _ => return Err(bad("Pick small, medium or large")),
                }
            }
            "captions_delay" => {
                let ms = arg
                    .and_then(Value::as_f64)
                    .ok_or_else(|| bad("Give the delay in milliseconds"))?;
                c.delay_us = (ms.clamp(0.0, 30_000.0) as u64) * 1000;
            }
            "captions_model" => {
                return Err(bad("Installing a speech model from here isn't built yet"))
            }
            "caption_say" => {
                let text = arg.and_then(Value::as_str).unwrap_or("").trim().to_string();
                if text.is_empty() {
                    return Err(bad("Type a line to caption"));
                }
                if !c.enabled {
                    return Err(bad("Turn captions on first"));
                }
                let id = c.next_id;
                c.next_id += 1;
                c.cues.push(CaptionCue {
                    id,
                    start: now,
                    end: now + 3_000_000 + text.len() as u64 * 40_000,
                    text,
                });
            }
            "caption_correct" => {
                let cid = arg
                    .and_then(|a| a.get("id"))
                    .and_then(Value::as_u64)
                    .ok_or_else(|| bad("No such caption"))?;
                let text = arg
                    .and_then(|a| a.get("text"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let cue = c
                    .cues
                    .iter_mut()
                    .find(|q| q.id == cid)
                    .ok_or_else(|| bad("No such caption"))?;
                if !text.is_empty() {
                    cue.text = text;
                }
            }
            _ => return Err(PressError::Unknown(id.into())),
        }
        self.captions.now = now;
        self.refresh_captions();
        Ok(())
    }

    fn parts(&mut self) -> (&mut Autopilot, &mut Studio) {
        let studio = match &mut self.video {
            Some(v) => &mut v.studio,
            None => self.bare.as_mut().expect("a studio"),
        };
        (&mut self.pilot, studio)
    }
}

/// The page's switcher surface: the studio and autopilot, plus the chroma controls when video is
/// running.
struct RigSurface(Arc<Mutex<Rig>>);

impl Surface for RigSurface {
    fn state(&self) -> StateView {
        let Ok(g) = self.0.lock() else {
            return StateView {
                status: "The engine stopped".into(),
                ..Default::default()
            };
        };
        let mut s = g.studio().state();
        g.pilot.decorate(&mut s, g.studio());
        if let Some(v) = &g.video {
            s.items.extend(v.chroma_items());
        }
        s.items.push(g.captions.item());
        if !g.note.is_empty() {
            s.status = g.note.clone();
        }
        if let Some(obj) = s.preview.as_mut().and_then(Value::as_object_mut) {
            obj.insert(
                "video".into(),
                match &g.adapter {
                    Some((name, software)) => {
                        serde_json::json!({"adapter": name, "software": software})
                    }
                    None => Value::Null,
                },
            );
        }
        s
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let mut g = self
            .0
            .lock()
            .map_err(|_| PressError::Refused("The engine stopped".into()))?;
        if let Some(v) = &mut g.video {
            if let Some(r) = v.chroma_surface_press(id, arg) {
                return r;
            }
        }
        g.note.clear();
        if id.starts_with("caption") {
            return g.press_captions(now, id, arg);
        }
        if id == "record" && g.video.is_some() {
            return g.press_record(now);
        }
        if id == "standby_heard" {
            // What a speech recogniser reports (or the page's rehearsal buttons): the phrase and
            // how sure it is, through the same path as a heard command.
            let a = arg.ok_or_else(|| PressError::Refused("Say what was heard".into()))?;
            let text = a
                .get("phrase")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let confidence = a.get("confidence").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let (pilot, studio) = g.parts();
            pilot.hear(
                studio,
                now,
                &Hypothesis {
                    text,
                    confidence,
                    at: now,
                },
            );
            return Ok(());
        }
        let (pilot, studio) = g.parts();
        pilot.press(studio, now, id, arg)
    }

    fn set_option(&mut self, now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        let mut g = self
            .0
            .lock()
            .map_err(|_| PressError::Refused("The engine stopped".into()))?;
        let (pilot, studio) = g.parts();
        pilot.set_option(studio, now, id, value)
    }
}

/// Everything that runs while Studio is open. Dropping it stops the tick thread, then the engines.
pub struct Running {
    surface: CompositeSurface,
    start: Instant,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The engine and its clock (the show clock starts when the engine does).
#[derive(Default)]
pub struct StudioState(Mutex<Option<Running>>);

impl StudioState {
    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }
}

const DIRECTOR_DELAY_US: Micros = 6_000_000;
const FRAME: Duration = Duration::from_millis(33);
const SIZE: (u32, u32) = (640, 360);

fn start() -> Running {
    let project = starter_project();
    let sources = project.sources.clone();
    let mut studio = Studio::new(project);
    let _ = studio.set_preview("wide");
    let _ = studio.cut(0, studio_core::edit::Origin::Manual);
    let _ = studio.set_preview("pulpit");
    let cameras = vec![studio_auto::Camera {
        scene: "pulpit".into(),
        mic: "mic1".into(),
    }];
    let pilot = Autopilot::new(
        DirectorConfig::new(cameras, "wide"),
        Grammar::default(),
        DIRECTOR_DELAY_US,
    );
    let mut pilot = pilot;
    // Auto layout: the rules are set once; the tick thread reports what is playing and who is live.
    pilot.set_layout_rules(Some(studio_auto::LayoutRules::default()));
    let feeds: Vec<String> = sources
        .iter()
        .filter(|s| s.id.starts_with("cam"))
        .map(|s| s.id.clone())
        .collect();
    let (video, bare, adapter) =
        match Gpu::new(Prefer::Fastest).or_else(|_| Gpu::new(Prefer::Software)) {
            Ok(gpu) => {
                let adapter = Some((gpu.adapter_name.clone(), gpu.software));
                let mut engine = VideoEngine::new(studio, Program::new(gpu, SIZE.0, SIZE.1));
                for s in &sources {
                    if let SourceKind::Color { rgba } = &s.kind {
                        engine.add_source(&s.id, Box::new(ColorSource::new(SIZE.0, SIZE.1, *rgba)));
                    }
                }
                (Some(engine), None, adapter)
            }
            Err(e) => {
                crate::app::log_line(&format!(
                    "studio: no graphics adapter, running without pictures: {e}"
                ));
                (None, Some(studio), None)
            }
        };
    let rig = Arc::new(Mutex::new(Rig {
        video,
        bare,
        pilot,
        captions: Captions::default(),
        note: String::new(),
        recording_dir: None,
        adapter,
    }));
    // The mixer lives in the real-time audio engine; the page's faders are its mixer's controls.
    let mut audio_engine = AudioEngine::new(
        48_000,
        vec![
            Channel::new("mic1", "Pulpit mic", "master"),
            Channel::new("mic2", "Room mic", "master"),
        ],
        vec![Bus::new("master", "Master")],
        "master",
    );
    // Self-tuning clean-up on each microphone and the master, driven by the page's check boxes.
    let clean = clean_chains(&mut audio_engine, &["mic1", "mic2"]);
    let audio = Arc::new(Mutex::new(audio_engine));
    // One credential store for the network cameras and the camera control back ends.
    let store: Arc<dyn SecretStore> = Arc::from(default_store());
    let lookup_store = store.clone();
    let mut cam_rig = CameraRig::new();
    cam_rig.set_factory(studio_camera::factory::standard(Box::new(
        move |account: &str| lookup_store.get(account).ok().flatten(),
    )));
    let cameras = Arc::new(Mutex::new(cam_rig));
    let vcam = Arc::new(Mutex::new(VcamHost::new()));
    let vcam_tick = vcam.clone();
    let surface = CompositeSurface::default()
        .with(RigSurface(rig.clone()))
        .with(Projected::new(
            audio.clone(),
            |e: &AudioEngine| e.mixer_ref(),
            |e: &mut AudioEngine| e.mixer(),
        ))
        .with(clean)
        .with(VcamSurface(vcam.clone()))
        // Camera controls and colour matching (cameras are added as their back ends are set up).
        .with(Projected::new(
            cameras.clone(),
            |c: &CameraRig| c,
            |c: &mut CameraRig| c,
        ))
        // Network cameras: discover, test, add (the login goes to the OS credential store), trust.
        .with(CameraManager::new(store));

    let start = Instant::now();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let cameras_tick = cameras.clone();
    let thread = std::thread::Builder::new()
        .name("studio-tick".into())
        .spawn(move || {
            let mut next = Instant::now();
            let mut applied: std::collections::HashMap<String, studio_color::Grade> =
                std::collections::HashMap::new();
            while !flag.load(Ordering::SeqCst) {
                let now = start.elapsed().as_micros() as u64;
                let mut live: Option<(u32, u32, Vec<u8>)> = None;
                let mut preview: Option<(u32, u32, Vec<u8>)> = None;
                let want_preview = vcam_tick.lock().map(|v| v.wants_preview()).unwrap_or(false);
                if let Ok(mut g) = rig.lock() {
                    // Frames go to outputs and recorders as those are wired in; the tick keeps the
                    // studio, transitions and the autopilot moving.
                    let ticked = match &mut g.video {
                        Some(v) => v
                            .tick(now)
                            .map(|out| {
                                live = Some((out.live.width, out.live.height, out.live.rgba));
                            })
                            .map_err(|e| e.to_string()),
                        None => Ok(()),
                    };
                    if let Err(e) = ticked {
                        crate::app::log_line(&format!("studio tick: {e}"));
                    }
                    if want_preview {
                        if let Some(v) = &mut g.video {
                            preview = v.render_preview().map(|f| (f.width, f.height, f.rgba));
                        }
                    }
                    g.captions.now = now;
                    g.pilot.set_layout_inputs(studio_auto::LayoutInputs {
                        content_playing: false,
                        content: None,
                        feeds: feeds.clone(),
                        speaking: std::collections::BTreeSet::new(),
                    });
                    let (pilot, studio) = g.parts();
                    let _ = pilot.tick(studio, now);
                }
                let mut levels: Vec<(String, f32)> = vec![];
                if let Ok(mut a) = audio.lock() {
                    // No microphones are attached yet: silence keeps the meters and ramps moving.
                    // The levels still go to the director the way live ones will.
                    let out = a.process(&[], 1600);
                    if let Ok(mut v) = vcam_tick.lock() {
                        v.send_audio(&out.program.l, &out.program.r);
                    }
                    levels = ["mic1", "mic2"]
                        .iter()
                        .map(|m| {
                            (
                                (*m).to_string(),
                                a.mixer_ref()
                                    .channel_levels(m)
                                    .map_or(-100.0, |l| l.peak_db),
                            )
                        })
                        .collect();
                }
                if let Some((w, h, px)) = live {
                    if let Ok(mut v) = vcam_tick.lock() {
                        v.send(&px, w, h, preview.as_ref());
                    }
                }
                // Cameras: pictures in for matching, who is on air, the grade back out, shots recalled
                // when a scene goes to the program.
                let (mut thumbs, mut on_air, mut changes) = (vec![], vec![], vec![]);
                if let Ok(mut g) = rig.lock() {
                    if let Some(v) = &mut g.video {
                        thumbs = v.source_thumbs(160, 90);
                        on_air = v.on_air_sources(now);
                    }
                    changes = g.parts().1.take_scene_changes();
                }
                let mut ids: Vec<String> = vec![];
                if let Ok(mut c) = cameras_tick.lock() {
                    for t in thumbs {
                        c.set_on_air(&t.id, on_air.contains(&t.id));
                        ids.push(t.id.clone());
                        c.feed(
                            &t.id,
                            studio_camera::surface::Thumb {
                                width: t.width,
                                height: t.height,
                                rgba: t.rgba,
                            },
                        );
                    }
                    c.poll(now);
                    for ch in changes
                        .iter()
                        .filter(|x| x.target == studio_core::SceneTarget::Program)
                    {
                        let _ = c.recall_scene(&ch.scene);
                    }
                    let next: Vec<(String, studio_color::Grade)> =
                        ids.iter().map(|id| (id.clone(), c.grade(id))).collect();
                    drop(c);
                    if let Ok(mut g) = rig.lock() {
                        if let Some(v) = &mut g.video {
                            for (id, grade) in next {
                                if applied.get(&id) != Some(&grade) {
                                    v.set_source_grade(&id, Some(grade.clone()));
                                    applied.insert(id, grade);
                                }
                            }
                        }
                    }
                }
                if let Ok(mut g) = rig.lock() {
                    // The director looks ahead by the program delay: levels are stamped live.
                    for (m, db) in &levels {
                        g.pilot.mic_level(now + DIRECTOR_DELAY_US, m, *db);
                    }
                }
                next += FRAME;
                let wait = next.saturating_duration_since(Instant::now());
                std::thread::sleep(wait);
            }
        })
        .ok();
    Running {
        surface,
        start,
        stop,
        thread,
    }
}

/// Run one request of the wire format against the engine, starting it if this is the first.
pub fn handle(state: &StudioState, request: &Value) -> Value {
    let mut guard = state.0.lock().unwrap();
    let running = guard.get_or_insert_with(start);
    let now = running.start.elapsed().as_micros() as u64;
    dispatch(&mut running.surface, now, request)
}

impl StudioState {
    /// For the phone remote: answer only if Studio is already open.
    pub fn handle_if_running(&self, request: &Value) -> Value {
        if self.0.lock().unwrap().is_none() {
            return serde_json::json!({"ok": false, "error": "Studio isn't open on the computer. Open it from the SnapEye tray menu."});
        }
        handle(self, request)
    }
}

/// Dispatch from the Studio window.
#[tauri::command]
pub fn studio_dispatch(state: tauri::State<'_, StudioState>, request: Value) -> Value {
    handle(&state, &request)
}

/// Whether Studio opens at sign-in; `None` where that is not supported.
#[tauri::command]
pub fn studio_login_get() -> Option<bool> {
    #[cfg(windows)]
    return Some(crate::install::studio_login_enabled());
    #[cfg(not(windows))]
    None
}

/// Turn "open Studio when I sign in" on or off.
#[tauri::command]
pub fn studio_login_set(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        crate::install::set_studio_login(&exe, on)
    }
    #[cfg(not(windows))]
    {
        let _ = on;
        Err("Starting Studio at sign-in is not available on this system yet".into())
    }
}

/// Open the Studio window (or bring it forward). The engine starts with its first request.
pub fn open_studio(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("studio") {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let built =
        WebviewWindowBuilder::new(app, "studio", WebviewUrl::App("studio/index.html".into()))
            .title("SnapEye Studio")
            .inner_size(1360.0, 860.0)
            .min_inner_size(900.0, 600.0)
            .build();
    match built {
        Ok(w) => {
            let app = app.clone();
            w.on_window_event(move |e| {
                if matches!(e, tauri::WindowEvent::Destroyed) {
                    // Leaving Studio returns the app to the tray: stop the engine.
                    *app.state::<StudioState>().0.lock().unwrap() = None;
                }
            });
        }
        Err(e) => crate::app::log_line(&format!("studio window failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_engine_starts_on_the_first_request_and_answers_the_protocol() {
        let s = StudioState::default();
        assert!(!s.running(), "idle until Studio is opened");
        let r = handle(&s, &json!({"op": "state"}));
        assert!(s.running());
        assert_eq!(r["ok"], true);
        assert_eq!(r["state"]["preview"]["program"], "wide");
        let r = handle(&s, &json!({"op": "press", "id": "take"}));
        assert_eq!(r["state"]["preview"]["program"], "pulpit");
        let r = handle(&s, &json!({"op": "press", "id": "auto"}));
        assert_eq!(r["state"]["preview"]["auto"]["on"], true);
        assert_eq!(
            handle(&s, &json!({"op": "press", "id": "nope"}))["ok"],
            false
        );
    }

    #[test]
    fn captions_are_controlled_and_rehearsed_through_the_engine() {
        let s = StudioState::default();
        let caps = |r: &Value| {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "captions")
                .unwrap()
                .clone()
        };
        let r = handle(
            &s,
            &json!({"op": "press", "id": "caption_say", "arg": "too early"}),
        );
        assert_eq!(r["ok"], false, "a line needs captions on first");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "captions_on", "arg": true}),
        );
        assert_eq!(caps(&r)["enabled"], true);
        let r = handle(
            &s,
            &json!({"op": "press", "id": "caption_say", "arg": "Welcome everyone"}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let c = caps(&r);
        assert_eq!(c["cues"][0]["text"], "Welcome everyone");
        let id = c["cues"][0]["id"].clone();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "caption_correct", "arg": {"id": id, "text": "Welcome, everyone"}}),
        );
        assert_eq!(caps(&r)["cues"][0]["text"], "Welcome, everyone");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "caption_position", "arg": "top"}),
        );
        assert_eq!(caps(&r)["position"], "top");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "caption_size", "arg": "huge"}),
        );
        assert_eq!(r["ok"], false);
        let r = handle(
            &s,
            &json!({"op": "press", "id": "captions_hide", "arg": true}),
        );
        assert_eq!(caps(&r)["hidden"], true);
    }

    #[test]
    fn a_heard_phrase_goes_through_the_autopilots_confirm_window() {
        let s = StudioState::default();
        let heard = |text: &str, conf: f64| {
            handle(
                &s,
                &json!({"op": "press", "id": "standby_heard", "arg": {"phrase": text, "confidence": conf}}),
            )
        };
        let r = heard("studio cut the feed", 0.4);
        assert_eq!(
            r["state"]["preview"]["voice"]["pending"], false,
            "too unsure: nothing pending"
        );
        let r = heard("studio cut the feed", 0.95);
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(
            r["state"]["preview"]["voice"]["pending"], true,
            "sure enough: a cancel window opens"
        );
        let r = handle(&s, &json!({"op": "press", "id": "voice_cancel"}));
        assert_eq!(r["state"]["preview"]["voice"]["pending"], false);
        assert_eq!(
            handle(&s, &json!({"op": "press", "id": "standby_heard"}))["ok"],
            false
        );
    }

    #[test]
    fn the_clean_up_check_boxes_reach_the_real_chains() {
        let s = StudioState::default();
        let clean = |r: &Value, ch: &str| {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "cleanup" && i["channel"] == ch)
                .unwrap()
                .clone()
        };
        let r = handle(&s, &json!({"op": "state"}));
        assert_eq!(clean(&r, "mic1")["features"]["noise"]["on"], false);
        assert!(clean(&r, "master")["loudness"]["lufs"].is_number());
        let arg = json!({"id": "mic1", "feature": "noise", "on": true});
        let r = handle(
            &s,
            &json!({"op": "press", "id": "cleanup_feature", "arg": arg}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(clean(&r, "mic1")["features"]["noise"]["on"], true);
        assert_eq!(
            clean(&r, "mic2")["features"]["noise"]["on"],
            false,
            "per feed"
        );
        let arg = json!({"id": "mic1", "feature": "noise", "value": 0.9});
        let r = handle(
            &s,
            &json!({"op": "press", "id": "cleanup_strength", "arg": arg}),
        );
        assert!(
            (clean(&r, "mic1")["features"]["noise"]["strength"]
                .as_f64()
                .unwrap()
                - 0.9)
                .abs()
                < 1e-6
        );
        let arg = json!({"id": "mic1", "feature": "ducking", "on": true});
        let r = handle(
            &s,
            &json!({"op": "press", "id": "cleanup_feature", "arg": arg}),
        );
        assert_eq!(r["ok"], false, "a microphone has no ducking");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "cleanup_freeze", "arg": {"id": "mic1"}}),
        );
        assert_eq!(r["ok"], false, "freeze needs a learn first");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "cleanup_loudness", "arg": {"id": "master", "preset": "web"}}),
        );
        assert_eq!(clean(&r, "master")["loudness"]["preset"], "web");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "cleanup_bypass", "arg": {"id": "mic2"}}),
        );
        assert_eq!(clean(&r, "mic2")["bypass"], true);
    }

    #[test]
    fn the_virtual_camera_card_comes_from_the_real_controller() {
        let s = StudioState::default();
        let vcam = |r: &Value| {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "vcam")
                .unwrap()
                .clone()
        };
        let r = handle(&s, &json!({"op": "state"}));
        assert_eq!(vcam(&r)["enabled"], false);
        assert!(vcam(&r)["formats"].as_array().unwrap().len() >= 3);
        let r = handle(&s, &json!({"op": "press", "id": "vcam_mirror"}));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(vcam(&r)["mirror"], true);
        let r = handle(
            &s,
            &json!({"op": "press", "id": "vcam_format", "arg": "1920x1080@30"}),
        );
        assert_eq!(vcam(&r)["format"], "1920x1080@30");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "vcam_format", "arg": "999x1@1"}),
        );
        assert_eq!(
            vcam(&r)["format"],
            "1920x1080@30",
            "an unknown size changes nothing"
        );
    }

    #[test]
    fn closing_studio_stops_the_engine_and_its_thread() {
        let s = StudioState::default();
        handle(&s, &json!({"op": "state"}));
        assert!(s.running());
        *s.0.lock().unwrap() = None; // what the window's close does; Drop joins the tick thread
        assert!(!s.running());
        // and it starts again from scratch when Studio is reopened
        let r = handle(&s, &json!({"op": "state"}));
        assert_eq!(r["ok"], true);
    }
}
