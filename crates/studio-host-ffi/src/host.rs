//! The Studio engine's composition for hosts that are not the Tauri tray app (the native macOS app).
//!
//! The switcher, the mixer, the self-tuning clean-up, the autopilot, the camera rig and the keyboard
//! map are joined into one `Surface` exactly as `snapeye-app/src/studio.rs` joins them, so the page in
//! `snapeye-app/ui/studio/` works unchanged against it. Parts that need platform glue (the virtual
//! camera and microphone, microphone capture for the autopilot) are added by the host that has it.
//! TODO(unify): this is a copy of the platform-neutral part of `studio.rs`; moving both onto one crate
//! is a follow-up for the owners of the Windows and Linux host.
#![allow(clippy::too_many_lines)]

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
use studio_clean::plugin::{CleanPlugin, Control, StereoCleanPlugin};
use studio_clean::surface::{CleanRig, MASTER};
use studio_clean::{Role, Settings};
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

const DIRECTOR_DELAY_US: Micros = 6_000_000;
const FRAME: Duration = Duration::from_millis(33);
const SIZE: (u32, u32) = (640, 360);

/// Where Studio recordings go (set by the host before the engine starts; the temp folder otherwise).
pub static RECORDINGS: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// The switcher (with the auto-director) and the mixer presented as one surface: states are merged
/// and a press goes to the first part that knows the id. (`studio-io` has the same join for the
/// control surfaces; it is not linked here because it brings in the network stack, which Studio's
/// window does not need yet.)
#[derive(Default)]
pub struct CompositeSurface {
    parts: Vec<Box<dyn Surface + Send>>,
    /// Keyboard cue input: chords to control ids, kept in a file so rebinding lasts.
    keys: Option<(studio_core::keys::KeyMap, Option<std::path::PathBuf>)>,
}

/// The control a bound key presses, by the id this engine offers.
fn key_target(press: &str) -> &str {
    match press {
        "hide_titles" => "title_off",
        p => p,
    }
}

impl CompositeSurface {
    pub fn with(mut self, part: impl Surface + Send + 'static) -> Self {
        self.parts.push(Box::new(part));
        self
    }

    /// Turn keyboard cue input on: the saved map when there is a readable one, else the usual keys
    /// for these scenes.
    pub fn with_keys(mut self, scene_ids: &[String], path: Option<std::path::PathBuf>) -> Self {
        let saved = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| studio_core::keys::KeyMap::from_json(&t).ok());
        self.keys = Some((
            saved.unwrap_or_else(|| studio_core::keys::KeyMap::defaults(scene_ids)),
            path,
        ));
        self
    }

    fn press_keys(
        &mut self,
        now: Micros,
        id: &str,
        arg: Option<&Value>,
    ) -> Option<Result<(), PressError>> {
        let refuse = |m: String| Err(PressError::Refused(m));
        let map = self.keys.as_ref()?.0.clone();
        Some(match id {
            "key" => {
                let chord = arg
                    .and_then(|a| a.get("chord").unwrap_or(a).as_str())
                    .unwrap_or("");
                match map.lookup(chord).cloned() {
                    None => Ok(()),
                    Some(b) if b.press == "key" => refuse("A key cannot press itself".into()),
                    Some(b) => match self.press(now, key_target(&b.press), b.arg.as_ref()) {
                        Err(PressError::Unknown(_)) => {
                            refuse("That key's control isn't available here".into())
                        }
                        other => other,
                    },
                }
            }
            "keys_set" => {
                let list = arg
                    .and_then(|a| a.get("bindings"))
                    .cloned()
                    .unwrap_or_default();
                match serde_json::from_value::<Vec<studio_core::keys::KeyBinding>>(list)
                    .map_err(|e| e.to_string())
                    .and_then(|b| studio_core::keys::KeyMap::new(b).map_err(|e| e.to_string()))
                {
                    Err(e) => refuse(e),
                    Ok(new) => {
                        self.save_keys(new);
                        Ok(())
                    }
                }
            }
            "keys_reset" => {
                let scenes = self.scene_ids();
                self.save_keys(studio_core::keys::KeyMap::defaults(&scenes));
                Ok(())
            }
            _ => return None,
        })
    }

    pub fn scene_ids(&self) -> Vec<String> {
        self.parts
            .iter()
            .flat_map(|p| p.state().items)
            .filter(|i| i["kind"] == "scene")
            .filter_map(|i| i["id"].as_str().map(String::from))
            .collect()
    }

    fn save_keys(&mut self, map: studio_core::keys::KeyMap) {
        if let Some((m, path)) = &mut self.keys {
            if let Some(p) = path {
                if let Some(dir) = p.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(p, map.to_json());
            }
            *m = map;
        }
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
        if let Some((map, _)) = &self.keys {
            let offered: Vec<String> = out.controls.iter().map(|c| c.id.clone()).collect();
            let unknown: Vec<&String> = map
                .bindings
                .iter()
                .map(|b| &b.press)
                .filter(|p| !offered.iter().any(|o| o == key_target(p)))
                .collect();
            out.items.push(serde_json::json!({
                "kind": "keys", "id": "keys", "bindings": map.bindings,
                "offered": offered, "unknown": unknown,
            }));
        }
        out
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        if let Some(r) = self.press_keys(now, id, arg) {
            return r;
        }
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

/// Put a clean-up on each microphone and a stereo one on the master bus; returns the surface that
/// drives them (the check boxes of the page's panel).
fn clean_chains(audio: &mut AudioEngine, feeds: &[&str]) -> CleanRig {
    let controls: Arc<Mutex<Vec<(String, Control)>>> = Arc::new(Mutex::new(vec![]));
    let mut builtin = BuiltinHost::default();
    for feed in feeds {
        let (c, f) = (controls.clone(), (*feed).to_string());
        builtin.register(&format!("builtin:clean:{feed}"), "Clean-up", move |rate| {
            let (p, ctl) = CleanPlugin::new(rate, Role::Feed, Settings::default());
            if let Ok(mut v) = c.lock() {
                v.push((f.clone(), ctl));
            }
            Box::new(p)
        });
    }
    let c = controls.clone();
    builtin.register_stereo(&format!("builtin:clean:{MASTER}"), move |rate| {
        let (p, ctl) = StereoCleanPlugin::new(rate, Role::Master, Settings::default());
        if let Ok(mut v) = c.lock() {
            v.push((MASTER.to_string(), ctl));
        }
        Box::new(p)
    });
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
    audio.set_bus_chain("master", &spec(MASTER), &mut host);
    let mut rig = CleanRig::new();
    if let Ok(v) = controls.lock() {
        for (id, ctl) in v.iter() {
            rig.add(id, ctl.clone());
        }
    }
    rig
}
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
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let root = RECORDINGS.get().cloned().unwrap_or_else(std::env::temp_dir);
        let dir = root.join(format!("SnapEye Studio {secs}"));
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
/// The newest pictures the engine produced (RGBA, top row first), for outputs the host drives itself:
/// presentation windows, a virtual camera.
#[derive(Default)]
pub struct Frames {
    pub program: Option<(u32, u32, Vec<u8>)>,
    pub preview: Option<(u32, u32, Vec<u8>)>,
    /// Set by the host when it wants the preview picture rendered too (costs a render per tick).
    pub want_preview: bool,
}

/// Everything that runs while Studio is open. Dropping it stops the tick thread, then the engines.
pub struct Running {
    pub surface: CompositeSurface,
    pub frames: Arc<Mutex<Frames>>,
    pub follow: Arc<Mutex<studio_pilot::host::PilotHost>>,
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

impl Running {
    /// Whether the autopilot wants the microphone now (it is armed and listening).
    pub fn listening(&self) -> bool {
        self.follow.lock().is_ok_and(|h| h.listening())
    }

    /// Microphone samples for the autopilot (mono, `rate` Hz).
    pub fn feed_mic(&self, mono: &[f32], rate: u32) {
        if let Ok(mut h) = self.follow.lock() {
            h.feed(mono, rate);
        }
    }

    /// One request of the wire format (`design/STUDIO-PROTOCOL.md`) against the engine.
    pub fn handle(&mut self, request: &Value) -> Value {
        let now = self.start.elapsed().as_micros() as u64;
        dispatch(&mut self.surface, now, request)
    }
}

/// Start the engine. `keys_file` is where keyboard bindings are kept (None: not saved).
pub fn start(keys_file: Option<std::path::PathBuf>) -> Running {
    let project = starter_project();
    let sources = project.sources.clone();
    let mut studio = Studio::new(project);
    let _ = studio.set_preview("wide");
    let _ = studio.cut(0, studio_core::edit::Origin::Manual);
    let _ = studio.set_preview("pulpit");
    let cameras_cfg = vec![studio_auto::Camera {
        scene: "pulpit".into(),
        mic: "mic1".into(),
    }];
    let mut pilot = Autopilot::new(
        DirectorConfig::new(cameras_cfg, "wide"),
        Grammar::default(),
        DIRECTOR_DELAY_US,
    );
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
            Err(_) => (None, Some(studio), None),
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
    let mut audio_engine = AudioEngine::new(
        48_000,
        vec![
            Channel::new("mic1", "Pulpit mic", "master"),
            Channel::new("mic2", "Room mic", "master"),
        ],
        vec![Bus::new("master", "Master")],
        "master",
    );
    let clean = clean_chains(&mut audio_engine, &["mic1", "mic2"]);
    let audio = Arc::new(Mutex::new(audio_engine));
    let store: Arc<dyn SecretStore> = Arc::from(default_store());
    let lookup_store = store.clone();
    let mut cam_rig = CameraRig::new();
    cam_rig.set_factory(studio_camera::factory::standard(Box::new(
        move |account: &str| lookup_store.get(account).ok().flatten(),
    )));
    let cameras = Arc::new(Mutex::new(cam_rig));
    let follow = Arc::new(Mutex::new(studio_pilot::host::PilotHost::default()));
    let follow_handle = follow.clone();
    let follow_tick = follow.clone();
    let frames = Arc::new(Mutex::new(Frames::default()));
    let frames_tick = frames.clone();
    let surface = CompositeSurface::default()
        .with(RigSurface(rig.clone()))
        .with(Projected::new(
            audio.clone(),
            |e: &AudioEngine| e.mixer_ref(),
            |e: &mut AudioEngine| e.mixer(),
        ))
        .with(clean)
        .with(studio_pilot::surface::PilotSurface(follow))
        .with(Projected::new(
            cameras.clone(),
            |c: &CameraRig| c,
            |c: &mut CameraRig| c,
        ))
        .with(CameraManager::new(store));
    let scene_ids = surface.scene_ids();
    let surface = surface.with_keys(&scene_ids, keys_file);

    let start = Instant::now();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::Builder::new()
        .name("studio-tick".into())
        .spawn(move || {
            let mut next = Instant::now();
            while !flag.load(Ordering::SeqCst) {
                let now = start.elapsed().as_micros() as u64;
                if let Ok(mut h) = follow_tick.lock() {
                    h.tick(now);
                    if h.listening() {
                        // Microphone capture for the autopilot is a platform step the host adds.
                        h.disarm();
                        h.error =
                            "Listening through the microphone is not wired on this host yet".into();
                    }
                }
                if let Ok(mut g) = rig.lock() {
                    let want_preview = frames_tick.lock().is_ok_and(|f| f.want_preview);
                    if let Some(v) = &mut g.video {
                        let program = v
                            .tick(now)
                            .ok()
                            .map(|o| (o.live.width, o.live.height, o.live.rgba));
                        let preview = if want_preview {
                            v.render_preview().map(|f| (f.width, f.height, f.rgba))
                        } else {
                            None
                        };
                        if let Ok(mut f) = frames_tick.lock() {
                            if program.is_some() {
                                f.program = program;
                            }
                            if preview.is_some() {
                                f.preview = preview;
                            }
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
                    let _ = a.process(&[], 1600);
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
                if let Ok(mut g) = rig.lock() {
                    for (m, db) in &levels {
                        g.pilot.mic_level(now + DIRECTOR_DELAY_US, m, *db);
                    }
                }
                next += FRAME;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        })
        .ok();
    Running {
        surface,
        frames,
        follow: follow_handle,
        start,
        stop,
        thread,
    }
}
