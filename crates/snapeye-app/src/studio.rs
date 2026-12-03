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
use studio_audio_rt::engine::Engine as AudioEngine;
use studio_auto::{Autopilot, DirectorConfig, Grammar, Hypothesis};
use studio_camera::surface::CameraRig;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Micros;
use studio_core::ui::{dispatch, PressError, Projected, StateView, Surface};
use studio_io::cameras::CameraManager;
use studio_io::secrets::default_store;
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

#[cfg(windows)]
fn start_media(v: &mut VideoEngine, now: Micros, dir: &std::path::Path) -> Result<(), PressError> {
    let factory = Box::new(studio_video::win::Mp4Sinks { hardware: true });
    v.start_recording(now, dir, factory)
        .map_err(|e| PressError::Refused(e.to_string()))
}

#[cfg(not(windows))]
fn start_media(_: &mut VideoEngine, _: Micros, dir: &std::path::Path) -> Result<(), PressError> {
    let _ = std::fs::remove_dir(dir);
    Err(PressError::Refused(
        "Recording from Studio needs Windows for now".into(),
    ))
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
    let audio = Arc::new(Mutex::new(AudioEngine::new(
        48_000,
        vec![
            Channel::new("mic1", "Pulpit mic", "master"),
            Channel::new("mic2", "Room mic", "master"),
        ],
        vec![Bus::new("master", "Master")],
        "master",
    )));
    let cameras = Arc::new(Mutex::new(CameraRig::new()));
    let surface = CompositeSurface::default()
        .with(RigSurface(rig.clone()))
        .with(Projected::new(
            audio.clone(),
            |e: &AudioEngine| e.mixer_ref(),
            |e: &mut AudioEngine| e.mixer(),
        ))
        // Camera controls and colour matching (cameras are added as their back ends are set up).
        .with(Projected::new(
            cameras.clone(),
            |c: &CameraRig| c,
            |c: &mut CameraRig| c,
        ))
        // Network cameras: discover, test, add (the login goes to the OS credential store), trust.
        .with(CameraManager::new(Arc::from(default_store())));

    let start = Instant::now();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let cameras_tick = cameras.clone();
    let thread = std::thread::Builder::new()
        .name("studio-tick".into())
        .spawn(move || {
            let mut next = Instant::now();
            while !flag.load(Ordering::SeqCst) {
                let now = start.elapsed().as_micros() as u64;
                if let Ok(mut g) = rig.lock() {
                    // Frames go to outputs and recorders as those are wired in; the tick keeps the
                    // studio, transitions and the autopilot moving.
                    let ticked = match &mut g.video {
                        Some(v) => v.tick(now).map(|_| ()).map_err(|e| e.to_string()),
                        None => Ok(()),
                    };
                    if let Err(e) = ticked {
                        crate::app::log_line(&format!("studio tick: {e}"));
                    }
                    g.captions.now = now;
                    let (pilot, studio) = g.parts();
                    let _ = pilot.tick(studio, now);
                }
                let mut levels: Vec<(String, f32)> = vec![];
                if let Ok(mut a) = audio.lock() {
                    // No microphones are attached yet: silence keeps the meters and ramps moving.
                    // The levels still go to the director the way live ones will.
                    a.process(&[], 1600);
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
                if let Ok(mut c) = cameras_tick.lock() {
                    c.poll(now);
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
