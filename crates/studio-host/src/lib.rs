//! The Studio engine host shared by the desktop apps: the switcher, mixer, clean-up, cameras,
//! captions, autopilot, virtual camera, recording and key map joined into one `Surface` behind
//! the JSON protocol of `design/STUDIO-PROTOCOL.md`.
//!
//! Studio is a mode of SnapEye, not a second program. Nothing here runs until the first request:
//! the engine is created then and dropped by [`StudioState::stop`], so quick mode pays nothing for
//! it. This crate has no window toolkit and no settings folder of its own; the host app passes in
//! a [`HostConfig`] (where the key map is kept, where recordings go, where messages are logged).

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub mod capture;
mod chat;
pub mod clips;
mod cues;
pub mod demo;
pub mod entitlement;
mod extras;
mod guests;
pub mod playback;
pub use studio_audio_rt::inputs;
mod media;
mod phone;
pub mod present;
mod projects;
pub mod stream;
pub mod sync;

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

/// Set by tests to make the host record with the WebM writer, as on a machine with no H.264 encoder.
#[cfg(test)]
static FORCE_WEBM: AtomicBool = AtomicBool::new(false);

/// Set by tests to make every writer fail from its Nth picture (0: off), as an app's writer does
/// when its encoder is starved.
#[cfg(test)]
static FAIL_WRITES_FROM: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The platform's writer, failing from a picture on (tests only).
#[cfg(test)]
struct FailingSinks(Box<dyn studio_video::record::SinkFactory>, usize);

#[cfg(test)]
struct FailingSink(Box<dyn studio_video::record::FrameSink>, usize, usize);

#[cfg(test)]
impl studio_video::record::FrameSink for FailingSink {
    fn write(&mut self, f: &studio_video::Frame) -> Result<(), studio_video::record::RecordError> {
        self.2 += 1;
        if self.2 >= self.1 {
            return Err(studio_video::record::RecordError::Sink(
                "the test writer gave up".into(),
            ));
        }
        self.0.write(f)
    }
    fn write_audio(
        &mut self,
        b: &studio_core::audio_track::AudioBlock,
    ) -> Result<(), studio_video::record::RecordError> {
        self.0.write_audio(b)
    }
    fn carries_audio(&self) -> bool {
        self.0.carries_audio()
    }
    fn finish(self: Box<Self>) -> Result<u64, studio_video::record::RecordError> {
        self.0.finish()
    }
}

#[cfg(test)]
impl studio_video::record::SinkFactory for FailingSinks {
    fn create_av(
        &mut self,
        path: &std::path::Path,
        w: u32,
        h: u32,
        fps: studio_core::time::Fps,
        audio: Option<studio_video::record::AudioFormat>,
    ) -> Result<Box<dyn studio_video::record::FrameSink>, studio_video::record::RecordError> {
        Ok(Box::new(FailingSink(
            self.0.create_av(path, w, h, fps, audio)?,
            self.1,
            0,
        )))
    }
    fn create(
        &mut self,
        path: &std::path::Path,
        w: u32,
        h: u32,
        fps: studio_core::time::Fps,
    ) -> Result<Box<dyn studio_video::record::FrameSink>, studio_video::record::RecordError> {
        self.create_av(path, w, h, fps, None)
    }
    fn extension(&self) -> &'static str {
        self.0.extension()
    }
}

/// The recording writer: the platform's own, or (in tests) the forced WebM one.
fn host_sinks() -> Option<Box<dyn studio_video::record::SinkFactory>> {
    #[cfg(test)]
    {
        let from = FAIL_WRITES_FROM.load(Ordering::SeqCst);
        if from > 0 {
            return studio_video::default_sinks(true).map(|s| {
                Box::new(FailingSinks(s, from)) as Box<dyn studio_video::record::SinkFactory>
            });
        }
    }
    #[cfg(test)]
    if FORCE_WEBM.load(Ordering::SeqCst) {
        return studio_video::gstmedia::GstSinks::webm()
            .map(|s| Box::new(s) as Box<dyn studio_video::record::SinkFactory>);
    }
    studio_video::default_sinks(true)
}
use studio_io::cameras::CameraManager;
use studio_io::secrets::{default_store, SecretStore};
use studio_video::caption::{CaptionCue, CaptionLayer, CaptionPosition, CaptionStyle};
use studio_video::engine::Engine as VideoEngine;
use studio_video::sources::ColorSource;
use studio_video::{Gpu, Prefer};

/// What the host app decides: the platform glue the engine must not guess.
#[derive(Clone)]
pub struct HostConfig {
    /// Where the key map is saved; `None` keeps it in memory only.
    pub keys_file: Option<std::path::PathBuf>,
    /// The folder for a new recording (created by the engine). Called each time Record starts.
    pub recordings: Arc<dyn Fn() -> Result<std::path::PathBuf, String> + Send + Sync>,
    /// Where the engine's own messages go (a log file, the console).
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
    /// Called on the engine's tick (about 30 times a second) with the time and the program picture,
    /// so a host can send it somewhere of its own (a virtual camera, NDI). `None` when there is no
    /// picture this tick.
    pub on_tick: Option<TickHook>,
    /// Called with each block of program sound (left, right) at [`AUDIO_RATE`], for a virtual
    /// microphone or a stream.
    pub on_audio: Option<AudioHook>,
    /// Called with each block of the monitor bus (the channels switched to monitor), for headphones
    /// or a talkback return: the host plays it on whatever output it chose. Not delayed.
    pub on_monitor: Option<AudioHook>,
    /// Open the inputs the channels are bound to and feed them (see [`capture`]). The Windows and
    /// Linux apps turn this on; apps that capture themselves (macOS, iOS, Android) leave it off.
    pub capture_inputs: bool,
    /// Play the monitor bus on this computer (see [`playback`]): the Windows and Linux apps turn
    /// this on. With neither this nor `on_monitor` there is no monitor bus, and no switch.
    pub monitor_playback: bool,
    /// The local address a paired phone's WebRTC connection listens on.
    pub phone_bind: String,
    /// Start on the colour test rig ([`starter_project`]: two flat colour "cameras", three scenes,
    /// three cues and two microphones bound to nothing) instead of a blank studio. For tests and
    /// tools that drive the engine by those ids; a person's Studio never starts on it.
    pub starter_rig: bool,
}

/// The sample rate of the program sound given to [`HostConfig::on_audio`].
pub const AUDIO_RATE: u32 = 48_000;

/// See [`HostConfig::on_audio`].
pub type AudioHook = Arc<dyn Fn(&[f32], &[f32]) + Send + Sync>;

/// See [`HostConfig::on_tick`].
pub type TickHook = Arc<dyn Fn(Micros, Option<&Frame>) + Send + Sync>;

/// A picture: RGBA, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The newest pictures, written by the tick thread and read by the host.
#[derive(Default)]
struct Outputs {
    program: Mutex<Option<Arc<Frame>>>,
    preview: Mutex<Option<Arc<Frame>>>,
    /// Render the preview picture on each tick (set when a host asks for it).
    want_preview: AtomicBool,
    /// The newest thumbnails for the shells' strip.
    thumbs: extras::ThumbStore,
    /// How long the last tick's parts took, in microseconds: begin (the lock and the plan), render
    /// (no lock), finish_tick itself, and the whole locked part after the render. For the log line
    /// of a slow press.
    phase_us: [std::sync::atomic::AtomicU64; 4],
    /// How old the newest camera picture in the operator's view was at the last tick, since it
    /// reached the host (µs; `u64::MAX` when no camera has sent one). For the diary.
    view_age_us: std::sync::atomic::AtomicU64,
    /// Pictures the tick thread has finished (the program picture is stored with it).
    ticks: std::sync::atomic::AtomicU64,
    /// Tests only: how long each draw takes besides its own work (ms), the slow ticks of a runner
    /// with no graphics card (a software renderer takes a second a picture).
    #[cfg(test)]
    render_stall_ms: std::sync::atomic::AtomicU64,
    /// For tests (it is always built, so integration tests can use it): the tick thread is asked to stand still between ticks (`park`) and says it has
    /// (`parked`), so a press can be answered with no tick running anywhere.
    park: AtomicBool,
    parked: AtomicBool,
    /// Mono samples the host's own capture has delivered to channels.
    captured: Arc<std::sync::atomic::AtomicU64>,
}

/// What the host's own capture and monitor playback have done (see [`StudioState::audio_io`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioIo {
    /// Mono 48 kHz samples delivered to channels by the host's capture.
    pub captured_samples: u64,
    pub outputs_opened: u64,
    pub outputs_closed: u64,
    /// The most callbacks a monitor output made (WASAPI; 0 where the backend cannot tell).
    pub output_callbacks: u64,
}

impl Default for HostConfig {
    /// For tests and tools: nothing saved, recordings under the temporary folder, messages to
    /// standard error.
    fn default() -> Self {
        HostConfig {
            keys_file: None,
            recordings: Arc::new(|| {
                let n = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos());
                Ok(std::env::temp_dir().join(format!("SnapEye Studio {n}")))
            }),
            log: Arc::new(|m| eprintln!("{m}")),
            on_tick: None,
            on_audio: None,
            on_monitor: None,
            capture_inputs: false,
            monitor_playback: false,
            phone_bind: "0.0.0.0:0".into(),
            starter_rig: true,
        }
    }
}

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
    fn with(mut self, part: impl Surface + Send + 'static) -> Self {
        self.parts.push(Box::new(part));
        self
    }

    /// Turn keyboard cue input on: the saved map when there is a readable one, else the usual keys
    /// for these scenes.
    fn with_keys(mut self, scene_ids: &[String], path: Option<std::path::PathBuf>) -> Self {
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

    /// The press a key would make: what the chord in a `key` press's `arg` is bound to. The plan's
    /// gate asks this, so a key bound to a paid control is that control's press and not a free one.
    fn key_press(&self, arg: &Value) -> Option<(String, Value)> {
        let chord = arg.get("chord").unwrap_or(arg).as_str()?;
        let b = self.keys.as_ref()?.0.lookup(chord)?;
        Some((
            key_target(&b.press).to_string(),
            b.arg.clone().unwrap_or(Value::Null),
        ))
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

    fn scene_ids(&self) -> Vec<String> {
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

/// The editor of a finished recording: the edit session (cuts, trims, titles, undo) and the last
/// export. Empty until a recording ends.
#[derive(Default)]
pub struct EditorPart {
    session: Option<studio_core::editor::EditSession>,
    exported: Option<(String, String)>,
    /// The recording's folder and project, for re-rendering the edited cut.
    dir: Option<std::path::PathBuf>,
    project: Option<Project>,
    /// The re-render in progress or last finished, and how many edits had been made when it began.
    job: Option<studio_video::rerender_job::RerenderJob>,
    job_at_edit: u32,
    edits: u32,
}

type SharedEditor = Arc<Mutex<EditorPart>>;

impl EditorPart {
    /// Open the editor on a finished recording.
    fn load(
        &mut self,
        list: studio_core::edit::EditList,
        end: Micros,
        project: &Project,
        dir: Option<std::path::PathBuf>,
    ) {
        self.session = Some(studio_core::editor::EditSession::new(list, end, project));
        self.exported = None;
        self.dir = dir;
        self.project = Some(project.clone());
        self.job = None;
        self.edits = 0;
        self.job_at_edit = 0;
    }

    /// Start building the edited cut into a new file next to the recording.
    fn start_rerender(&mut self) -> Result<(), PressError> {
        use studio_video::rerender_job::{
            platform_open, RerenderJob, RerenderRequest, RerenderStatus,
        };
        let refuse = |m: &str| PressError::Refused(m.into());
        if let Some(j) = &self.job {
            if !j.status().finished() {
                return Err(refuse("Already re-rendering"));
            }
        }
        let (Some(ed), Some(dir), Some(project)) = (
            self.session.as_ref(),
            self.dir.clone(),
            self.project.clone(),
        ) else {
            return Err(refuse("Record a show first, then edit it here"));
        };
        let sinks = host_sinks().ok_or_else(|| {
            refuse("No H.264 encoder found (install GStreamer with x264 or VideoToolbox)")
        })?;
        let gpu = Gpu::shared(Prefer::Fastest)
            .or_else(|_| Gpu::shared(Prefer::Software))
            .map_err(|e| PressError::Refused(format!("No graphics adapter: {e}")))?;
        let mut n = 1;
        let out = loop {
            // The file's type follows the writer: WebM when there is no H.264 encoder.
            let ext = sinks.extension();
            let name = if n == 1 {
                format!("program-edited.{ext}")
            } else {
                format!("program-edited-{n}.{ext}")
            };
            let p = dir.join(name);
            if !p.exists() {
                break p;
            }
            n += 1;
        };
        let req = RerenderRequest {
            dir,
            project,
            edit: ed.list().clone(),
            length_us: ed.end(),
            out,
        };
        self.job = Some(RerenderJob::start(req, gpu, sinks, platform_open()));
        self.job_at_edit = self.edits;
        let _ = RerenderStatus::Starting;
        Ok(())
    }

    fn rerender_item(&self) -> Value {
        use studio_video::rerender_job::RerenderStatus;
        let Some(j) = &self.job else {
            return Value::Null;
        };
        let st = j.status();
        let (state, path, error) = match &st {
            RerenderStatus::Starting => ("running", None, None),
            RerenderStatus::Running { .. } => ("running", None, None),
            RerenderStatus::Done { path, .. } => ("done", Some(path.display().to_string()), None),
            RerenderStatus::Cancelled => ("cancelled", None, None),
            RerenderStatus::Failed(m) => ("failed", None, Some(m.clone())),
        };
        serde_json::json!({
            "state": state, "fraction": st.fraction(), "path": path, "error": error,
            "upToDate": state == "done" && self.job_at_edit == self.edits,
        })
    }

    fn item(&self) -> Option<Value> {
        let ed = self.session.as_ref()?;
        let list = ed.list();
        let end = ed.end();
        let ms = |t: Micros| t / 1000;
        let st = ed.state();
        let shots: Vec<Value> = st
            .items
            .iter()
            .filter(|i| i["kind"] == "shot")
            .map(|i| {
                let t = &i["transition"];
                let kind = t
                    .as_str()
                    .or_else(|| t["kind"].as_str())
                    .unwrap_or("cut")
                    .to_lowercase();
                serde_json::json!({
                    "at": ms(i["start"].as_u64().unwrap_or(0)), "scene": i["scene"],
                    "origin": i["origin"].as_str().map(str::to_lowercase),
                    "transition": kind,
                })
            })
            .collect();
        let titles: Vec<Value> = st
            .items
            .iter()
            .filter(|i| i["kind"] == "title")
            .map(|i| {
                serde_json::json!({
                    "at": ms(i["start"].as_u64().unwrap_or(0)),
                    "until": ms(i["end"].as_u64().unwrap_or(0)),
                    "template": i["template"], "values": i["values"],
                })
            })
            .collect();
        Some(serde_json::json!({
            "kind": "edit", "id": "edit", "editable": true,
            "canUndo": ed.can_undo(), "canRedo": ed.can_redo(),
            "canSetShot": true, "canRender": true,
            "rerender": self.rerender_item(),
            "rendered": self.rerender_item()["upToDate"] == true,
            "duration": ms(end).max(1000), "events": shots, "titles": titles,
            "removed": list.removed.iter().map(|r| serde_json::json!({"from": ms(r.from_us), "to": ms(r.to_us)})).collect::<Vec<_>>(),
            "exported": self.exported.as_ref().map(|(f, t)| serde_json::json!({"format": f, "text": t})),
        }))
    }
}

struct EditorSurface(SharedEditor);

impl Surface for EditorSurface {
    fn state(&self) -> StateView {
        let Ok(g) = self.0.lock() else {
            return StateView::default();
        };
        let mut v = g.session.as_ref().map(Surface::state).unwrap_or_default();
        v.items = g.item().into_iter().collect();
        v.title = String::new();
        v.status = String::new();
        v.preview = None;
        v
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let mut g = self
            .0
            .lock()
            .map_err(|_| PressError::Refused("The engine stopped".into()))?;
        if id == "edit_export" {
            let Some(ed) = g.session.as_ref() else {
                return Err(PressError::Refused(
                    "Record a show first, then edit it here".into(),
                ));
            };
            let fmt = arg.and_then(Value::as_str).unwrap_or("fcpxml").to_string();
            let text = match fmt.as_str() {
                "edl" => ed.to_edl(&studio_core::edl::EdlOptions::default()),
                "fcpxml" => ed.to_fcpxml(&studio_core::fcpxml::FcpxmlOptions {
                    name: "SnapEye Studio".into(),
                    width: 1920,
                    height: 1080,
                    media: Default::default(),
                }),
                _ => return Err(PressError::Refused("Export FCPXML or EDL".into())),
            };
            g.exported = Some((fmt, text));
            return Ok(());
        }
        if id == "rerender" {
            return g.start_rerender();
        }
        if id == "rerender_cancel" {
            if let Some(j) = &g.job {
                j.cancel();
            }
            return Ok(());
        }
        if !id.starts_with("edit:") {
            return Err(PressError::Unknown(id.into()));
        }
        match g.session.as_mut() {
            Some(ed) => {
                let r = ed.press(now, id, arg);
                if r.is_ok() {
                    g.exported = None; // an export of the old cuts would be stale
                    g.edits += 1;
                }
                r
            }
            None => Err(PressError::Refused(
                "Record a show first, then edit it here".into(),
            )),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _value: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}

/// The shots and titles of the recording in progress, in milliseconds, for the timeline. It
/// cannot be edited until the recording ends ([`EditorPart`]).
fn edit_item(e: &studio_core::edit::EditList) -> Value {
    let ms = |t: Micros| t / 1000;
    let end = e
        .events
        .iter()
        .map(|x| x.at)
        .chain(e.title_events.iter().map(|x| x.at))
        .max()
        .unwrap_or(0);
    let events: Vec<Value> = e
        .events
        .iter()
        .map(|x| {
            serde_json::json!({
                "at": ms(x.at), "scene": x.scene,
                "origin": format!("{:?}", x.origin).to_lowercase(),
                "transition": "cut",
            })
        })
        .collect();
    serde_json::json!({
        "kind": "edit", "id": "edit", "editable": false,
        "duration": ms(end).max(1000), "events": events,
        "titles": title_spans(e),
    })
}

/// When each title was up: from the moment it was shown until it was hidden or replaced
/// (`until` is null while it is still up).
fn title_spans(e: &studio_core::edit::EditList) -> Vec<Value> {
    type Span<'a> = (
        Micros,
        Option<Micros>,
        &'a str,
        &'a std::collections::BTreeMap<String, String>,
    );
    let mut spans: Vec<Span> = vec![];
    for ev in &e.title_events {
        for sp in spans.iter_mut().filter(|sp| sp.1.is_none()) {
            if ev.template.is_empty() || sp.2 == ev.template {
                sp.1 = Some(ev.at);
            }
        }
        if ev.shown && !ev.template.is_empty() {
            spans.push((ev.at, None, &ev.template, &ev.values));
        }
    }
    spans
        .into_iter()
        .map(|(at, until, t, v)| {
            serde_json::json!({
                "at": at / 1000, "until": until.map(|u| u / 1000), "template": t, "values": v,
            })
        })
        .collect()
}

/// The colour test rig: three scenes over test-colour sources and a short rundown, for tests and
/// tools ([`HostConfig::starter_rig`]). A person's Studio starts blank instead: one empty scene, no
/// channels, nothing made up.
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
        scene("closeup", "Close-up", "cam1"),
        scene("standby", "Please stand by", "standby"),
    ];
    // A rundown to start from, so the Rundown page has something to go through.
    let cue = |id: &str, name: &str, scene: &str| studio_core::rundown::Cue {
        id: id.into(),
        name: name.into(),
        actions: vec![studio_core::rundown::CueAction::Scene {
            scene: scene.into(),
            transition: None,
        }],
        timer_us: None,
    };
    p.rundown.cues = vec![
        cue("welcome", "Welcome", "wide"),
        cue("message", "Message", "closeup"),
        cue("close", "Closing", "wide"),
    ];
    // The holding card and the audio-only scene exist from the start (the strip leaves them out
    // until they are used).
    p.add_builtin_scenes();
    p
}

/// `SNAPEYE_STUDIO_CANVAS=640x360` and `SNAPEYE_STUDIO_FPS=15` make the starter project smaller
/// and slower: for a test machine with no real graphics card (a simulator renders in software, and
/// a full-size 30 fps canvas takes most of a core). Anything else in the variables is ignored.
pub fn apply_env_overrides(p: &mut Project) {
    if program_fps() == Some(60) {
        p.fps = studio_core::time::Fps::F60;
    }
    if let Some((w, h)) = canvas_override() {
        p.canvas.width = w;
        p.canvas.height = h;
    }
    if let Some((w, h)) = std::env::var("SNAPEYE_STUDIO_CANVAS")
        .ok()
        .and_then(|v| parse_canvas(&v))
    {
        p.canvas.width = w;
        p.canvas.height = h;
    }
    if let Some(n) = std::env::var("SNAPEYE_STUDIO_FPS")
        .ok()
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|n| (1..=60).contains(n))
    {
        p.fps = studio_core::time::Fps { num: n, den: 1 };
    }
}

/// The output size the person chose (Studio settings, "Output size"): packed width << 32 | height, 0 = none.
static CANVAS_CHOICE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Choose the size the Studio's program is made at, and so what is recorded and streamed (zero for either goes back to the
/// project's own canvas). It takes effect on the next engine turn, or when a running recording ends. Destinations
/// that are streaming are sent at this size too, from the next time each starts. Sides are made even and kept within 7680 by
/// 4320.
pub fn set_canvas_override(width: u32, height: u32) {
    let ok = (16..=7680).contains(&width) && (16..=4320).contains(&height);
    let v = if ok {
        (u64::from(width & !1) << 32) | u64::from(height & !1)
    } else {
        0
    };
    CANVAS_CHOICE.store(v, Ordering::Relaxed);
    studio_io::broadcast::set_size_override((v >> 32) as u32, v as u32);
    OUTPUT_DIRTY.store(true, Ordering::Relaxed);
}

/// The person's chosen program rate (Studio settings, camera quality 60 pictures a second): 60 or 0 for "as before". Only 60 changes
/// anything: Automatic, 24 and 30 keep the 33 ms turn and the project's 30.
static PROGRAM_FPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Choose 60 pictures a second for the program, its recording and the streams (anything but 60 clears it). It takes effect when the
/// engine next starts, like the output size. It is never the default and never set by the engine itself.
pub fn set_program_fps(fps: u32) {
    PROGRAM_FPS.store(if fps == 60 { 60 } else { 0 }, Ordering::Relaxed);
    studio_io::broadcast::set_fps_override(if fps == 60 { 60 } else { 0 });
    OUTPUT_DIRTY.store(true, Ordering::Relaxed);
}

/// The chosen program rate, if any.
pub fn program_fps() -> Option<u32> {
    match PROGRAM_FPS.load(Ordering::Relaxed) {
        0 => None,
        n => Some(n),
    }
}

/// The length of one engine turn: 16.7 ms at the chosen 60, otherwise the 33 ms it has always been.
pub fn tick_period_for(fps: Option<u32>) -> Duration {
    match fps {
        Some(60) => Duration::from_micros(16_667),
        _ => FRAME,
    }
}

/// When the next turn is due. A turn that ran far over (more than four turns late: a heavy picture size or rate on a device that
/// cannot keep up) does not leave a debt that the engine then runs flat out to repay: the missed turns are dropped and the engine
/// goes on from now, so it never works harder because it is behind.
pub fn next_tick(due: Instant, now: Instant, period: Duration) -> Instant {
    let next = due + period;
    if now.saturating_duration_since(next) > period * 4 {
        now + period
    } else {
        next
    }
}

// ---- the program's size and rate, live -------------------------------------------------------------------------------------

/// A size or rate was chosen and the engine has not taken it yet (it waits for a recording to end, or for the next turn).
static OUTPUT_DIRTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The engine is making the program at 60 now (what the turn length follows; the choice may be waiting).
static ACTIVE_60: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Why a chosen size or rate is waiting, in words ("a recording is running").
static OUTPUT_WAIT: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);
static FALLBACK: std::sync::Mutex<Option<OutputFallback>> = std::sync::Mutex::new(None);

/// What the watchdog did when the chosen size and rate gave no picture: the choice is kept (the app stores it), the engine runs at
/// `to` and says why, and the person can try the choice again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFallback {
    pub from: ((u32, u32), u32),
    pub to: ((u32, u32), u32),
    pub reason: String,
}

/// For tests: act as if the program made no picture (the watchdog's input), without stopping the engine.
static WITHHOLD_PICTURES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[doc(hidden)]
pub fn test_withhold_pictures(on: bool) {
    WITHHOLD_PICTURES.store(on, Ordering::Relaxed);
}

/// Why a chosen size or rate has not been applied yet, if it has not (shown as "Applies when this recording ends").
pub fn output_waiting() -> Option<&'static str> {
    OUTPUT_WAIT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .filter(|_| OUTPUT_DIRTY.load(Ordering::Relaxed))
}

/// The fall-back the watchdog made, until it is cleared.
pub fn output_fallback() -> Option<OutputFallback> {
    FALLBACK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The app has shown the fall-back (or the person chose again): forget it.
pub fn clear_output_fallback() {
    *FALLBACK.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// How long the program may go without a first picture, after the engine starts or the size or rate changes, before the watchdog
/// falls back.
pub const FIRST_PICTURE_WITHIN: Duration = Duration::from_secs(3);

/// Whether the program has been without a picture for too long. `since` is the later of the last picture and the last start or change.
pub fn first_picture_overdue(since: Duration) -> bool {
    since > FIRST_PICTURE_WITHIN
}

/// The next lighter combination below `(size, fps)`, or `None` at the lightest. Weight is pixels times rate. Steps go
/// 2160p 60, 2160p 30, 1080p 60, 1080p 30, 720p 30, 540p 30: the rate is lowered before the size, because the picture the
/// person sees at their chosen size matters more than the rate.
pub fn next_lower_output(size: (u32, u32), fps: u32) -> Option<((u32, u32), u32)> {
    const STEPS: [((u32, u32), u32); 6] = [
        ((3840, 2160), 60),
        ((3840, 2160), 30),
        ((1920, 1080), 60),
        ((1920, 1080), 30),
        ((1280, 720), 30),
        ((960, 540), 30),
    ];
    let weight = |(w, h): (u32, u32), f: u32| u64::from(w) * u64::from(h) * u64::from(f);
    let here = weight(size, fps);
    STEPS.iter().copied().find(|(s, f)| weight(*s, *f) < here)
}

/// What the mixer does on one engine turn: how many 1600-frame blocks to mix and how many frames of the show clock to give up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioPlan {
    pub run: u64,
    pub skip: u64,
}

/// The mixer is counted off the show clock, one block per 1600 frames, and a late turn owes the blocks it missed. While a
/// recording is running every owed block is mixed (up to two seconds' worth) and recorded in order: the sound is never answered
/// with silence because the picture was slow. Otherwise (no recording) at most three blocks are mixed per turn and the rest are
/// given up, as before, so live outputs never get a burst.
pub fn audio_catch_up(done: u64, target: u64, recording: bool) -> AudioPlan {
    let due = target.saturating_sub(done) / 1600;
    let cap = if recording { 60 } else { 3 };
    let run = due.min(cap);
    AudioPlan {
        run,
        skip: (due - run) * 1600,
    }
}

/// The chosen output size, if any.
pub fn canvas_override() -> Option<(u32, u32)> {
    match CANVAS_CHOICE.load(Ordering::Relaxed) {
        0 => None,
        v => Some(((v >> 32) as u32, v as u32)),
    }
}

fn parse_canvas(v: &str) -> Option<(u32, u32)> {
    let (w, h) = v.trim().split_once(['x', 'X'])?;
    let (w, h) = (w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?);
    // Even and sane: the encoders need even sides.
    ((16..=7680).contains(&w) && (16..=4320).contains(&h)).then_some((w & !1, h & !1))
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

/// A way to play the monitor on this platform, if there is one.
fn start_playback() -> Option<playback::Playback> {
    #[cfg(windows)]
    {
        if studio_audio_rt::device::list_outputs().is_empty() {
            return None;
        }
        playback::Playback::start(playback::wasapi::Wasapi)
    }
    #[cfg(target_os = "linux")]
    {
        let pulse = playback::pulse::Pulse::default();
        pulse
            .available()
            .then(|| playback::Playback::start(pulse))
            .flatten()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

/// Where the captured sound goes: the mixer's input queues, through the input's clock like every
/// other sound without capture times (`feed_audio`). The clock is what bounds the queue, and what
/// lets the start of a recording let go of the sound a stalled mixer left waiting
/// ([`sync::InputClock::remeasure`]): without one, a quarter of a second stayed for good.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
fn capture_feed(
    queues: phone::PhoneAudio,
    clocks: InputClocks,
    captured: Arc<std::sync::atomic::AtomicU64>,
) -> capture::Feed {
    Arc::new(move |channel, mono| {
        captured.fetch_add(mono.len() as u64, Ordering::SeqCst);
        feed_untimed(&queues, &clocks, channel, mono)
    })
}

/// Put sound without capture times (mono, 48 kHz) into a mixer input's queue, through the input's
/// clock; how much waits there now.
fn feed_untimed(
    queues: &phone::PhoneAudio,
    clocks: &InputClocks,
    input: &str,
    mono: &[f32],
) -> usize {
    // (the input queues are locked before the clocks, as everywhere else)
    let Ok(mut all) = queues.lock() else { return 0 };
    let Ok(mut clocks) = clocks.lock() else {
        return 0;
    };
    let q = all.entry(input.to_string()).or_default();
    clocks
        .entry(input.to_string())
        .or_default()
        .feed_untimed(q, mono);
    q.len()
}

/// Capture the bound inputs into the mixer's input queues (the same ones `feed_audio` fills).
fn start_capture(wiring: inputs::Wiring, feed: capture::Feed) -> Option<capture::CaptureThread> {
    #[cfg(windows)]
    {
        capture::spawn(capture::wasapi::Wasapi::default, wiring, feed)
    }
    #[cfg(target_os = "linux")]
    {
        capture::spawn(capture::pulse::Pulse::default, wiring, feed)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (wiring, feed);
        None
    }
}

/// The plug-in format this platform hosts: Audio Units on macOS; elsewhere none yet.
fn plugin_host() -> Box<dyn studio_audio::plugin::PluginHost + Send> {
    #[cfg(target_os = "macos")]
    {
        Box::new(studio_au::AuHost::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(inputs::NoPlugins)
    }
}

/// The virtual camera and microphone as the page controls them. The camera runs on Windows (the
/// Media Foundation virtual camera fed from the program); elsewhere the card says what is missing.
/// A picture the camera wants from the studio instead of the program.
enum CamWant {
    Preview,
    Scene(String),
}

struct VcamHost {
    ctl: studio_vcam::controller::Controller,
    #[cfg(windows)]
    running: Option<WinVcam>,
    #[cfg(target_os = "linux")]
    lin: Option<studio_vcam::platform::linux::LinuxCamera>,
    #[cfg(target_os = "linux")]
    lmic: Option<studio_vcam::platform::linux::LinuxMic>,
    #[cfg(windows)]
    wmic: Option<studio_vcam::cable_out::CableOut>,
    /// Output device names, for finding a virtual audio cable (refreshed when the switch is used).
    outputs: Vec<String>,
}

/// The virtual camera is created in the multithreaded COM apartment (`VirtualCamera::start`), where
/// its interface may be used and released from any thread; it is only ever dropped, never called.
#[cfg(windows)]
#[allow(dead_code)] // held only to keep the camera alive until it is dropped
pub struct CamHandle(pub studio_vcam::platform::windows::VirtualCamera);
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

/// Output device names where a virtual cable could show up (Windows).
#[cfg(windows)]
fn win_outputs() -> Vec<String> {
    studio_vcam::cable_out::output_device_names()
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
            #[cfg(windows)]
            wmic: None,
            // Enumerated when the virtual microphone is switched on, never on the engine-start path.
            outputs: Vec::new(),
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

    /// What the camera needs drawn besides the program: the preview, or a scene on its own (a
    /// chosen layout, or the slides scene for slides-only). `None` sends the program.
    fn wanted(&self) -> Option<CamWant> {
        use studio_vcam::config::VcamSource as S;
        if !self.ctl.enabled {
            return None;
        }
        match &self.ctl.cfg.source {
            S::Preview => Some(CamWant::Preview),
            S::Layout(n) => Some(CamWant::Scene(n.clone())),
            S::SlidesOnly => Some(CamWant::Scene("slides".into())),
            S::Program | S::QuickOverlay => None,
        }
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

    #[cfg(windows)]
    fn start_mic(&mut self) -> Result<(), String> {
        use studio_vcam::cable::{find_cable, guidance, Platform};
        self.outputs = win_outputs();
        let Some(cable) = find_cable(Platform::Windows, &self.outputs) else {
            return Err(guidance(Platform::Windows, None));
        };
        self.wmic = Some(studio_vcam::cable_out::CableOut::start(&cable.send_to)?);
        Ok(())
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    fn start_mic(&mut self) -> Result<(), String> {
        Err(studio_vcam::capability::capability(this_os()).microphone_text)
    }

    fn stop_mic(&mut self) {
        #[cfg(target_os = "linux")]
        {
            self.lmic = None;
        }
        #[cfg(windows)]
        {
            self.wmic = None;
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
        #[cfg(windows)]
        if let Some(m) = &mut self.wmic {
            m.push(l, r);
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = (l, r);
    }

    fn press(&mut self, id: &str, arg: &Value) -> Result<(), PressError> {
        use studio_vcam::controller::Effect;
        let effect = self.ctl.press(id, arg);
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

    /// The camera is on and sends the program (so the tick should dress a program picture for it).
    fn sends_program(&self) -> bool {
        #[allow(unused_mut)]
        let mut on = false;
        #[cfg(target_os = "linux")]
        {
            on |= self.lin.is_some();
        }
        #[cfg(windows)]
        {
            on |= self.running.is_some();
        }
        on && self.wanted().is_none()
    }

    /// One program picture for the camera (only when the camera sends the program).
    fn send(&mut self, rgba: &[u8], w: u32, h: u32, alt: Option<&(u32, u32, Vec<u8>)>) {
        // A preview, layout or slides camera sends its own picture; when that scene has none the
        // camera sends nothing and the no-signal card says so.
        let program = self.wanted().is_none();
        let picture: Option<(&[u8], u32, u32)> = if program {
            Some((rgba, w, h))
        } else {
            alt.map(|(pw, ph, px)| (px.as_slice(), *pw, *ph))
        };
        #[cfg(target_os = "linux")]
        if let Some(c) = &mut self.lin {
            let now = Instant::now();
            if let Some((px, pw, ph)) = picture {
                let _ = c.session().send_rgba(px, pw, ph, now);
            }
            let _ = c.session().tick(now);
        }
        #[cfg(windows)]
        if let Some(r) = &mut self.running {
            let now = Instant::now();
            if let Some((px, pw, ph)) = picture {
                let _ = r.session.send_rgba(px, pw, ph, now);
            }
            let _ = r.session.tick(now);
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = picture;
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
            items: vec![{
                let outputs = h.outputs.clone();
                h.ctl.item(health, &outputs)
            }],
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
    /// What the last finished recording left, for the app's "Recording saved" card and Recordings list (state item `recording.last`).
    last_recording: Option<Value>,
    recording_seq: u64,
    /// The folder of a recording whose files are still being opened.
    pending: Option<std::path::PathBuf>,
    /// The editor of the recording that just ended.
    editor: SharedEditor,
    /// The clips opened for the show's media sources.
    clip_host: clips::ClipHost,
    /// The pause card, the visualizer, the formats and the thumbnails (see `extras`).
    extras: extras::Extras,
    /// Brand mark pictures already read, by path.
    pictures: Mutex<std::collections::HashMap<String, String>>,
    /// The real-time audio engine, for recording the program mix and the inputs.
    audio: Option<Arc<Mutex<AudioEngine>>>,
    /// The instant the show clock counts from (recording time zero is this plus the press time).
    clock: Instant,
    /// Where a new recording goes (from the host).
    recordings: Arc<dyn Fn() -> Result<std::path::PathBuf, String> + Send + Sync>,
    /// The adapter in use, `None` without video; software rendering is said so.
    adapter: Option<(String, bool)>,
    /// What the subscription allows; recording is checked again where the files are opened.
    entitlements: Arc<entitlement::Entitlements>,
    /// What the file of the `media_import` being answered was found to be, read before any lock was
    /// taken (see `handle_inner`).
    probed: Option<Result<Value, PressError>>,
}

impl Rig {
    /// A recording is under way or being prepared (stopping or cancelling it is always allowed).
    fn recording_started(&self) -> bool {
        self.video.as_ref().is_some_and(|v| {
            v.studio.recording()
                || v.recording_phase() != studio_video::engine::RecordingPhase::Idle
        }) || self.pending.is_some()
    }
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
            // The audio ends first, so every sink has its last block before the files are finished.
            let mut audio_note = String::new();
            if let Some(a) = &self.audio {
                if let Ok(mut a) = a.lock() {
                    if let Err(e) = a.stop_audio_recording() {
                        audio_note = format!(". The sound could not be finished: {e}");
                    }
                }
            }
            let m = v.stop_recording(now).map_err(|e| refuse(e.to_string()))?;
            self.finish_note(&m, &audio_note);
            return Ok(());
        }
        // Starting: opening the files takes a moment, so it runs on a thread while the show goes
        // on; the tick thread starts the clock when it is ready (see `poll_recording`).
        if v.recording_phase() != studio_video::engine::RecordingPhase::Idle {
            v.cancel_prepare();
            self.pending = None;
            self.note = "Recording cancelled".into();
            return Ok(());
        }
        // Cancelling and stopping are above; a new recording needs the plan (the press gate refuses
        // earlier, this is the door the files are opened at).
        if self.entitlements.enforced() && !self.entitlements.plan().paid() {
            return Err(PressError::Coded {
                code: "paid_feature".into(),
                message: entitlement::REASON.into(),
            });
        }
        let dir = (self.recordings)().map_err(refuse)?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| refuse(format!("Could not make {}: {e}", dir.display())))?;
        let Some(factory) = host_sinks() else {
            let _ = std::fs::remove_dir(&dir);
            return Err(refuse(
                "No H.264 encoder found (install GStreamer with x264 or VideoToolbox)".into(),
            ));
        };
        // Media Foundation (Windows) must declare the sound's AAC stream before the first
        // picture; the other writers mux it in at the end.
        let audio = cfg!(windows).then_some(studio_video::record::AudioFormat {
            rate: 48_000,
            channels: 2,
        });
        v.begin_prepare(&dir, factory, audio)
            .map_err(|e| refuse(e.to_string()))?;
        self.pending = Some(dir);
        Ok(())
    }

    /// Say what a finished recording left: the note, the editor and the problems.
    fn finish_note(&mut self, m: &studio_video::record::Manifest, audio_note: &str) {
        let folder = self.recording_dir.take();
        let place = folder
            .as_ref()
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        self.note = format!(
            "Saved {} camera files and the program to {place}",
            m.sources.len()
        );
        if let Some(v) = &self.video {
            if let Some(list) = v.studio.edit_list().cloned() {
                if let Ok(mut e) = self.editor.lock() {
                    e.load(list, m.length_us, v.studio.project(), folder.clone());
                }
            }
        }
        self.recording_seq += 1;
        self.last_recording = Some(serde_json::json!({
            "seq": self.recording_seq,
            "folder": place,
            "program": m.program,
            "length_us": m.length_us,
            "sources": m.sources.len(),
            "problems": m.problems,
            "notes": m.notes,
        }));
        self.note.push_str(audio_note);
        // Things to know that are not problems (for example: the files are WebM because no
        // H.264 encoder is installed).
        for n in &m.notes {
            self.note.push_str(". ");
            self.note.push_str(n.trim_end_matches('.'));
        }
        if !m.problems.is_empty() {
            self.note.push_str(&format!(
                ". {} problems: {}",
                m.problems.len(),
                m.problems.join("; ")
            ));
        }
    }

    /// Called on every tick: a recording whose file writer failed has been stopped by the engine
    /// (the files that could be finished are finished). Stop the sound too and say so: the page
    /// must not keep showing "recording" while nothing more is written.
    fn poll_failed_recording(&mut self) {
        let Some(v) = &mut self.video else { return };
        let Some(failed) = v.take_failed_recording() else {
            return;
        };
        if let Some(a) = &self.audio {
            if let Ok(mut a) = a.lock() {
                let _ = a.stop_audio_recording();
            }
        }
        match &failed.manifest {
            Ok(m) => {
                self.finish_note(m, "");
                self.note = format!("Recording stopped: {}. {}", failed.reason, self.note);
                if let Some(l) = self.last_recording.as_mut() {
                    l["stopped"] = failed.reason.clone().into();
                }
            }
            Err(e) => {
                let place = self
                    .recording_dir
                    .take()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default();
                self.note = format!(
                    "Recording stopped: {}. The files in {place} could not be finished: {e}",
                    failed.reason
                );
                self.recording_seq += 1;
                self.last_recording = Some(serde_json::json!({
                    "seq": self.recording_seq,
                    "folder": place,
                    "program": null,
                    "stopped": failed.reason,
                    "problems": [format!("the files could not be finished: {e}")],
                }));
            }
        }
    }

    /// Called on every tick: when the files of a starting recording are open, take time zero once
    /// and give it to the pictures and the sound alike.
    fn poll_recording(&mut self) {
        self.poll_failed_recording();
        let Some(v) = &mut self.video else { return };
        if self.pending.is_none()
            || v.recording_phase() != studio_video::engine::RecordingPhase::Ready
        {
            return;
        }
        let dir = self.pending.take().expect("a pending recording");
        let origin_instant = Instant::now();
        let origin = self.clock.elapsed().as_micros() as u64;
        if let Err(e) = v.commit_recording(origin) {
            self.note = format!("Recording could not start: {e}");
            return;
        }
        // Sound: the program mix always, and the input of any source that has one of its own (a
        // paired phone); cameras with their own microphone feed theirs the same way.
        if let (Some(a), Some(ra)) = (&self.audio, v.audio_sinks()) {
            if let Ok(mut a) = a.lock() {
                let mut isos = std::collections::BTreeMap::new();
                for (id, sink) in ra.sources {
                    if a.mixer_ref().channel_levels(&id).is_some() {
                        isos.insert(id, sink);
                    }
                }
                a.start_audio_recording(Some(ra.program), isos, origin_instant);
            }
        }
        if let Ok(mut e) = self.editor.lock() {
            *e = EditorPart::default();
        }
        self.recording_dir = Some(dir);
        self.last_recording = None;
    }

    /// The engine cannot open files, so `media_import {path}` is turned into the engine's own
    /// import after the host has read the file: how long it is, how big, whether it has sound, a
    /// small picture of it. This reads the file and takes no lock (a probe and a thumbnail can
    /// take seconds on a slow machine, and the tick must not wait for them).
    fn probe_media(arg: Option<&Value>) -> Result<Value, PressError> {
        let read = Self::read_media(arg);
        #[cfg(test)]
        PROBED.fetch_add(1, Ordering::SeqCst);
        read
    }

    fn read_media(arg: Option<&Value>) -> Result<Value, PressError> {
        let refuse = |m: String| PressError::Refused(m);
        let path = arg
            .and_then(|a| a.get("path").unwrap_or(a).as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if path.is_empty() {
            return Err(refuse("Give the path of a video or sound file".into()));
        }
        let p = std::path::Path::new(&path);
        if !p.is_file() {
            return Err(refuse(format!("There is no file at {path}")));
        }
        let probed = media::probe(p).map_err(|e| match e {
            media::ProbeError::NotMedia(m) => refuse(m),
            media::ProbeError::Missing(message) => PressError::Coded {
                code: "media_support_missing".into(),
                message,
            },
        })?;
        let name = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Clip")
            .to_string();
        let thumb = if probed.width > 0 {
            media::thumbnail(p, probed.duration_us)
        } else {
            String::new()
        };
        let mut import = serde_json::json!({
            "path": path, "name": name, "duration_us": probed.duration_us,
            "size_bytes": probed.size_bytes, "has_audio": probed.has_audio,
            "width": probed.width, "height": probed.height, "thumbnail": thumb,
        });
        // The caller may name the clip (the sample studio's ids start "demo-").
        for key in ["id", "name"] {
            if let Some(v) = arg.and_then(|a| a.get(key)).filter(|v| v.is_string()) {
                import[key] = v.clone();
            }
        }
        Ok(import)
    }

    /// Hand the probed file to the studio (under the lock, which only inserts).
    fn press_media(&mut self, now: Micros, import: &Value) -> Result<(), PressError> {
        let (pilot, studio) = self.parts();
        pilot.press(studio, now, "media_import", Some(import))
    }

    /// After a media file was removed from the show: close the clips that went, now and not at the
    /// next tick, so their decoders let go of the file before the app deletes its copy.
    fn release_clips(&mut self) {
        let mut ch = std::mem::take(&mut self.clip_host);
        if let (Some(v), Some(a)) = (&mut self.video, &self.audio) {
            ch.close_gone(v, a);
        }
        self.clip_host = ch;
    }

    /// Whether the clip `id` is open here (its decoders hold the file).
    fn clip_open(&self, id: &str) -> bool {
        self.clip_host.is_open(id)
    }

    /// After the studio has added or dropped a source (`source_add`, `source_remove`: its own
    /// presses), keep the picture engine in step: a phone-style source gets a push source that
    /// pictures are fed into, and a removed source loses its handle.
    fn sync_source(&mut self, id: &str, arg: Option<&Value>) {
        let sid = match arg {
            Some(Value::String(s)) => s.clone(),
            Some(a) => a
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            None => String::new(),
        };
        let Some(v) = &mut self.video else { return };
        if id == "source_remove" {
            v.remove_source(&sid);
            return;
        }
        let name = v
            .studio
            .project()
            .sources
            .iter()
            .find(|s| s.id == sid)
            .map(|s| (s.name.clone(), matches!(s.kind, SourceKind::Phone { .. })));
        if let Some((name, true)) = name {
            let _ = v.add_push_source(&sid, &name);
        }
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

/// How many media files were read, for a test.
#[cfg(test)]
static PROBED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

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
            s.items.push(extras::guides_item(v));
        }
        s.items.push(g.captions.item());
        // A clip still opening its first pictures and sound says so; one that cannot open says why.
        for it in s.items.iter_mut().filter(|i| i["kind"] == "clip") {
            let Some(id) = it["id"].as_str().map(String::from) else {
                continue;
            };
            if !g.clip_host.ready(&id) {
                it["preparing"] = Value::Bool(true);
            }
            if let Some(p) = g.clip_host.problem(&id) {
                it["error"] = Value::String(format!("This file can't be played here: {p}"));
            }
        }
        // The brand marks' pictures, so the page can draw them (read once per file).
        for it in s.items.iter_mut().filter(|i| i["kind"] == "bug") {
            if let Some(p) = it["image"].as_str().map(String::from) {
                let uri = {
                    let mut c = g.pictures.lock().unwrap_or_else(|e| e.into_inner());
                    let e = c.entry(p.clone()).or_default();
                    if e.is_empty() {
                        *e = media::picture_uri(std::path::Path::new(&p));
                    }
                    e.clone()
                };
                it["thumb"] = Value::String(uri);
            }
        }
        let now = g.clock.elapsed().as_micros() as u64;
        // `elapsed_us` is the recording's own length (paused time left out); absent when idle.
        let elapsed = g.studio().recording_elapsed(now);
        let mut recording = serde_json::json!({"kind": "recording", "id": "recording", "phase": match g.video.as_ref().map(|v| v.recording_phase()) {
            Some(studio_video::engine::RecordingPhase::Preparing) | Some(studio_video::engine::RecordingPhase::Ready) => "preparing",
            Some(studio_video::engine::RecordingPhase::Recording) => "recording",
            _ => "idle",
        }});
        if let Some(us) = elapsed {
            recording["elapsed_us"] = us.into();
        }
        if let Some(last) = &g.last_recording {
            recording["last"] = last.clone();
        }
        s.items.push(recording);
        // The size and rate the program is made at now, a choice still waiting (and why), and a fall-back the watchdog made.
        if let Some(v) = g.video.as_ref() {
            let ((w, h), fps) = v.output();
            let mut o = serde_json::json!({"kind": "output", "id": "output", "width": w, "height": h, "fps": fps.num / fps.den.max(1)});
            if let Some(why) = output_waiting() {
                o["waiting"] = why.into();
            }
            if let Some(f) = output_fallback() {
                o["fallback"] = serde_json::json!({
                    "from": {"width": f.from.0 .0, "height": f.from.0 .1, "fps": f.from.1},
                    "to": {"width": f.to.0 .0, "height": f.to.0 .1, "fps": f.to.1},
                    "reason": f.reason,
                });
            }
            s.items.push(o);
        }
        let editing = g
            .editor
            .lock()
            .map(|e| e.session.is_some())
            .unwrap_or(false);
        if let (false, Some(e)) = (editing, g.studio().edit_list()) {
            s.items.push(edit_item(e));
        }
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
        // Reading a media file (probe, thumbnail) happens before the engine lock is taken: the
        // tick waits for that lock, and a file can take seconds on a slow machine. `handle` has
        // read it already.
        let probed = if id == "media_import" {
            let read = self.0.lock().ok().and_then(|mut g| g.probed.take());
            Some(read.unwrap_or_else(|| Rig::probe_media(arg))?)
        } else {
            None
        };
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
        if let Some(r) = extras::press(&mut g, now, id, arg) {
            return r;
        }
        if id.starts_with("caption") {
            return g.press_captions(now, id, arg);
        }
        if let Some(import) = &probed {
            return g.press_media(now, import);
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
        // The apps say `kind: "external"` for a camera pushed in from outside: that is a phone-style
        // source to the studio.
        let rewritten = match (id, arg) {
            ("source_add", Some(a))
                if a.get("kind").and_then(Value::as_str) == Some("external") =>
            {
                let mut a = a.clone();
                let peer = a.get("id").cloned().unwrap_or(Value::Null);
                a["kind"] = serde_json::json!({"type": "phone", "peer": peer});
                Some(a)
            }
            _ => None,
        };
        let arg = rewritten.as_ref().or(arg);
        let (pilot, studio) = g.parts();
        let r = pilot.press(studio, now, id, arg);
        if r.is_ok() && (id == "source_add" || id == "source_remove") {
            g.sync_source(id, arg);
        }
        if r.is_ok() && id == "media_remove" {
            g.release_clips();
        }
        r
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

type InputClocks = Arc<Mutex<std::collections::HashMap<String, sync::InputClock>>>;

/// Everything that runs while Studio is open. Dropping it stops the tick thread, then the engines.
pub struct Running {
    input_audio: phone::PhoneAudio,
    /// The capture time of the sound waiting in each fed input's queue (see [`sync`]).
    input_clocks: InputClocks,
    /// How old the cameras' pictures are on arrival (smoothed microseconds; 0 until one came with a capture time).
    picture_age: Arc<std::sync::atomic::AtomicU64>,
    rig: Arc<Mutex<Rig>>,
    outputs: Arc<Outputs>,
    follow: Arc<Mutex<studio_pilot::host::PilotHost>>,
    surface: CompositeSurface,
    /// Capturing the bound inputs; closed with the engine.
    _capture: Option<capture::CaptureThread>,
    /// Playing the monitor bus; closed with the engine.
    _playback: Option<playback::Playback>,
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
pub struct StudioState {
    config: HostConfig,
    running: Mutex<Option<Running>>,
    /// The project the engine starts with next (set when a project is opened or a new one begun).
    next_start: Mutex<Option<Project>>,
    /// The saved project that is open: its file name and the name the person gave it.
    current: Mutex<Option<(String, String)>>,
    /// Whether the start-up choice (which project opens at launch) has been honoured already.
    launched: std::sync::atomic::AtomicBool,
    /// When the set-up was last written as "last session".
    autosaved: Mutex<Option<Instant>>,
    /// A project is being put in place: the half-built set-up is not saved as "last session".
    restoring: std::sync::atomic::AtomicBool,
    /// What the host proved about the subscription (see `entitlement`); the engine reads it,
    /// the wire protocol cannot write it.
    entitlements: Arc<entitlement::Entitlements>,
}

impl StudioState {
    pub fn new(config: HostConfig) -> Self {
        StudioState {
            config,
            running: Mutex::new(None),
            next_start: Mutex::new(None),
            current: Mutex::new(None),
            launched: std::sync::atomic::AtomicBool::new(false),
            autosaved: Mutex::new(None),
            restoring: std::sync::atomic::AtomicBool::new(false),
            entitlements: Arc::new(entitlement::Entitlements::default()),
        }
    }

    /// Tell the engine what the platform proved about the subscription: `None` for none. Only the
    /// embedding app calls this (StoreKit, the licensing service); a client of `handle` cannot.
    pub fn set_entitlement(&self, grant: Option<entitlement::Grant>) {
        self.entitlements.set(grant);
    }
    /// The plan now, for the host's own screens.
    pub fn plan(&self) -> entitlement::Plan {
        self.entitlements.plan()
    }
    /// The refusal for starting an output the host runs itself rather than through a press (the
    /// Mac's virtual camera and microphone, program monitor window and program on another
    /// display), or `None` when it may start. The same gate as every press, so there is one
    /// answer: `id` and `arg` are the press that would start it (`"vmic_on"`, `true`;
    /// `"pres_output"`, `{"on": true}`). Off until the host has set an entitlement.
    pub fn refuse_start(&self, id: &str, arg: &Value) -> Option<Value> {
        self.entitlements.refuse(id, arg, false)
    }

    /// The running engine's project as JSON; `None` before Studio has started.
    pub(crate) fn project_json(&self) -> Option<String> {
        let rig = self.running.lock().ok()?.as_ref()?.rig.clone();
        let rig = rig.lock().ok()?;
        Some(rig.studio().project().to_json())
    }
    pub(crate) fn current_project(&self) -> Option<(String, String)> {
        self.current.lock().ok()?.clone()
    }
    pub(crate) fn current_name(&self) -> Option<String> {
        self.current_project().map(|(_, n)| n)
    }
    pub(crate) fn set_current(&self, c: Option<(String, String)>) {
        if let Ok(mut g) = self.current.lock() {
            *g = c;
        }
    }
    /// Recording or streaming: not a moment to swap the whole set-up.
    pub(crate) fn busy(&self) -> bool {
        let st = handle(self, &serde_json::json!({"op": "state"}));
        let items = st["state"]["items"].as_array().cloned().unwrap_or_default();
        items.iter().any(|i| {
            (i["kind"] == "recording" && i["on"] == true)
                || (i["kind"] == "stream" && (i["live"] == true || i["on"] == true))
        }) || st["state"]["controls"].as_array().is_some_and(|c| {
            c.iter()
                .any(|c| (c["id"] == "record" || c["id"] == "stream") && c["active"] == true)
        })
    }
    /// Stop the engine; the next request starts it again from `project`.
    pub(crate) fn stop_engine(&self, project: Project) {
        self.launched
            .store(true, std::sync::atomic::Ordering::SeqCst);
        *self.next_start.lock().unwrap() = Some(project);
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    /// Write the set-up as "last session" now (the app calls this when its window closes).
    pub fn save_last(&self) {
        if self.restoring.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        projects::autosave(self);
    }
    pub fn running(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    /// The newest program picture, `None` before the first tick or without a graphics adapter.
    pub fn audio_io(&self) -> AudioIo {
        let g = self.running.lock().unwrap();
        let Some(r) = g.as_ref() else {
            return AudioIo::default();
        };
        let play = |f: fn(&playback::Stats) -> &std::sync::atomic::AtomicU64| {
            r._playback
                .as_ref()
                .map_or(0, |p| f(&p.stats()).load(Ordering::SeqCst))
        };
        AudioIo {
            captured_samples: r.outputs.captured.load(Ordering::SeqCst),
            outputs_opened: play(|s| &s.opened),
            outputs_closed: play(|s| &s.closed),
            output_callbacks: play(|s| &s.callbacks),
        }
    }

    pub fn ticks_done(&self) -> u64 {
        let g = self.running.lock().unwrap();
        g.as_ref()
            .map_or(0, |r| r.outputs.ticks.load(Ordering::SeqCst))
    }

    /// Tests only: make every draw take `ms` longer (the slow ticks of a runner with a software
    /// renderer), from the next tick on.
    #[cfg(test)]
    fn stall_renders(&self, ms: u64) {
        if let Some(r) = self.running.lock().unwrap().as_ref() {
            r.outputs.render_stall_ms.store(ms, Ordering::SeqCst);
        }
    }

    /// For tests: stand the tick thread still between two ticks (returns once it has stopped, so no tick is running
    /// or can start) until [`StudioState::unpark_ticks`]. The presses are answered as ever.
    #[doc(hidden)]
    pub fn park_ticks(&self) {
        let o = self
            .running
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| r.outputs.clone());
        let o = o.expect("the engine is running");
        o.park.store(true, Ordering::SeqCst);
        let until = Instant::now() + Duration::from_secs(30);
        while !o.parked.load(Ordering::SeqCst) {
            assert!(Instant::now() < until, "the tick thread never stood still");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[doc(hidden)]
    pub fn unpark_ticks(&self) {
        if let Some(r) = self.running.lock().unwrap().as_ref() {
            r.outputs.park.store(false, Ordering::SeqCst);
        }
    }

    /// Whether the clip `id` is open (its decoders hold the file). For tests.
    #[doc(hidden)]
    pub fn clip_open(&self, id: &str) -> bool {
        let rig = match self.running.lock().unwrap().as_ref() {
            Some(r) => r.rig.clone(),
            None => return false,
        };
        let g = rig.lock().unwrap();
        g.clip_open(id)
    }

    /// The newest program picture.
    pub fn program_frame(&self) -> Option<Frame> {
        self.program_picture().map(|f| (*f).clone())
    }

    /// As `program_frame`, sharing the picture instead of copying it (18 MB for a phone's whole screen).
    pub fn program_picture(&self) -> Option<Arc<Frame>> {
        let g = self.running.lock().unwrap();
        let o = g.as_ref()?.outputs.clone();
        drop(g);
        let f = o.program.lock().ok()?.clone();
        f
    }

    /// The newest thumbnail of a source or scene the shells asked for (`thumbnails_watch`), for
    /// their picture channel; `None` before the first one or when nothing is watching it.
    pub fn thumbnail_frame(&self, id: &str) -> Option<Frame> {
        let g = self.running.lock().unwrap();
        let o = g.as_ref()?.outputs.clone();
        drop(g);
        o.thumbs.get(id).map(|f| Frame {
            width: f.width,
            height: f.height,
            rgba: f.rgba.into(),
        })
    }

    /// The newest preview picture. The first call turns preview rendering on (it costs a render
    /// each tick), so the picture arrives from the next tick.
    pub fn preview_frame(&self) -> Option<Frame> {
        self.preview_picture().map(|f| (*f).clone())
    }

    /// As `preview_frame`, sharing the picture instead of copying it.
    pub fn preview_picture(&self) -> Option<Arc<Frame>> {
        let g = self.running.lock().unwrap();
        let o = g.as_ref()?.outputs.clone();
        drop(g);
        o.want_preview.store(true, Ordering::Relaxed);
        let f = o.preview.lock().ok()?.clone();
        f
    }

    /// Hand the engine the newest picture of a pushed source (a phone or iPad camera). `None`
    /// when the engine isn't running, `Some(false)` when `id` isn't a pushed source. The picture
    /// is stamped with the show clock now.
    pub fn set_source_frame(&self, id: &str, f: &Frame) -> Option<bool> {
        self.set_source_frame_owned(id, f.clone())
    }

    /// As `set_source_frame`, taking the picture itself: no copy of it is made (a 720p picture is 3.7 MB, three cameras
    /// thirty times a second).
    pub fn set_source_frame_owned(&self, id: &str, f: Frame) -> Option<bool> {
        self.set_source_frame_aged(id, f, None)
    }

    /// As `set_source_frame_owned`, for a picture the shell captured `age_us` microseconds before
    /// handing it over (the capture time AVFoundation gives it, against now). With the age the
    /// picture is placed in time by when it was captured, and shown when the sound of the same
    /// moment is mixed (see [`sync`]); without, it is stamped on arrival and shown at once.
    pub fn set_source_frame_aged(&self, id: &str, f: Frame, age_us: Option<u64>) -> Option<bool> {
        let g = self.running.lock().unwrap();
        let r = g.as_ref()?;
        let now = r.start.elapsed().as_micros() as u64;
        if f.rgba.len() != f.width as usize * f.height as usize * 4 {
            return Some(false);
        }
        let frame = studio_video::frame::Frame::new(f.width, f.height, f.rgba, now);
        let rig = r.rig.clone();
        if let Some(age) = age_us {
            sync::fold_picture_age(&r.picture_age, age);
        }
        drop(g);
        let mut rig = studio_video::perf::STAGES
            .hand_over
            .time(|| rig.lock().ok())?;
        let v = rig.video.as_mut()?;
        Some(match age_us {
            Some(age) => v.set_source_frame_captured(id, frame, now.saturating_sub(age)),
            None => v.set_source_frame(id, frame),
        })
    }

    /// Sound for a mixer input (mono, 48 kHz), such as a microphone the host captured. It reaches
    /// the mixer on the engine's next ticks, and the recording when one is running. Returns false
    /// when the engine isn't running.
    pub fn feed_audio(&self, input: &str, mono: &[f32]) -> bool {
        self.feed_audio_aged(input, mono, None)
    }

    /// As `feed_audio`, for sound whose first sample the shell captured `age_us` microseconds
    /// before handing it over (the hardware time of the buffer against now, and the input's own
    /// latency). The host keeps when the sound waiting in the input was captured, measures how
    /// old it is when the mixer takes it, and makes the picture wait as long (see [`sync`]).
    pub fn feed_audio_aged(&self, input: &str, mono: &[f32], age_us: Option<u64>) -> bool {
        let g = self.running.lock().unwrap();
        let Some(r) = g.as_ref() else { return false };
        let now = r.start.elapsed().as_micros() as i64;
        if let Ok(mut a) = r.input_audio.lock() {
            let q = a.entry(input.to_string()).or_default();
            if let Ok(mut clocks) = r.input_clocks.lock() {
                let c = clocks.entry(input.to_string()).or_default();
                c.set_trim_ms(MIC_DELAY_MS.load(Ordering::Relaxed));
                match age_us {
                    Some(age) => c.feed(q, mono, now, age as i64),
                    None => c.feed_untimed(q, mono),
                }
            }
        }
        true
    }

    /// Microphone audio (mono, any rate) for the autopilot; ignored unless it is armed. Returns
    /// false when the engine isn't running.
    pub fn feed_mic(&self, mono: &[f32], rate: u32) -> bool {
        let g = self.running.lock().unwrap();
        let Some(r) = g.as_ref() else { return false };
        if let Ok(mut f) = r.follow.lock() {
            f.feed(mono, rate);
        }
        true
    }

    /// Stop the engine (leaving Studio). The set-up is saved as the last session first, and the
    /// next request opens the launch choice again, as a new run of the app would.
    pub fn stop(&self) {
        // not while a project is being opened: that would write a half-built set-up over the last one
        if self.running() && !self.restoring.load(std::sync::atomic::Ordering::SeqCst) {
            projects::autosave(self);
        }
        *self.running.lock().unwrap() = None;
        self.launched
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The microphone while autopilot listens: WASAPI on Windows; on Linux a recorder program
/// (parec, pw-record or arecord), so the app links no sound library.
#[cfg(windows)]
type Mic = studio_audio_rt::device::Capture;
#[cfg(not(windows))]
type Mic = studio_pilot::host::CommandMic;

#[cfg(windows)]
fn start_mic(host: &Arc<Mutex<studio_pilot::host::PilotHost>>) -> Result<Mic, String> {
    studio_pilot::host::start_mic(host.clone())
}
#[cfg(not(windows))]
fn start_mic(host: &Arc<Mutex<studio_pilot::host::PilotHost>>) -> Result<Mic, String> {
    studio_pilot::host::start_system_mic(host.clone())
}

/// Where the speech engine is downloaded to: the app's own data folder.
fn speech_dir() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from)?;
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))
        })?;
    Some(base.join("SnapEye").join("speech"))
}

const DIRECTOR_DELAY_US: Micros = 6_000_000;
const FRAME: Duration = Duration::from_millis(33);
/// The camera rig's source thumbnails are made every this many ticks (about five a second).
const THUMB_EVERY: u64 = 6;
const SIZE: (u32, u32) = (640, 360);

/// The size a native shell wants the program and preview pictures handed to its views (0 = the page's `SIZE`).
/// "Preview at full quality": when set the program is always drawn at the canvas size and scaled down for the screen, as before the
/// light preview existed. Off (the default): while nothing is recorded, streamed or sent the program is drawn at the size the screen
/// shows (the same size the shell is handed anyway), which is the same picture for much less work on a phone.
static FULL_PREVIEW: AtomicBool = AtomicBool::new(false);

/// Turn "Preview at full quality" on or off (see `FULL_PREVIEW`). It never changes what is recorded or sent.
pub fn set_full_preview(on: bool) {
    FULL_PREVIEW.store(on, Ordering::Relaxed);
}

static MIC_DELAY_MS: AtomicI32 = AtomicI32::new(0);

/// The person's "Mic delay" in milliseconds, -300 to 500 (0, the default, is the computed alignment of
/// sound and picture; see [`sync`]): positive puts the microphones later in the recording against the
/// pictures, negative earlier. Applies to every fed microphone from its next buffer.
pub fn set_mic_delay_ms(ms: i32) {
    MIC_DELAY_MS.store(
        ms.clamp(sync::TRIM_MIN_MS, sync::TRIM_MAX_MS),
        Ordering::Relaxed,
    );
}

static VIEW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Ask for program and preview pictures this wide and high at most (a Retina window needs the
/// canvas's own pixels, not the page's small copy). Zero for either goes back to the default.
pub fn set_view_size(width: u32, height: u32) {
    let v = if width == 0 || height == 0 {
        0
    } else {
        (u64::from(width) << 32) | u64::from(height)
    };
    VIEW.store(v, Ordering::Relaxed);
}

/// The widest picture a page asked for lately (see `want_view_width`).
static ASKED: Mutex<Option<(u32, Instant)>> = Mutex::new(None);

/// A page asked for pictures `width` wide. The engine remembers the largest width asked for lately.
/// It can only make the pictures larger than the shell's own size, never smaller: a second screen
/// (a phone) must not soften the computer's view.
fn want_view_width(width: u32) {
    let mut held = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    let keep = held.is_some_and(|(w, at)| w > width && at.elapsed() < Duration::from_secs(2));
    if !keep {
        *held = Some((width, Instant::now()));
    }
}

/// The largest width and height to hand out: the shell's own size (`VIEW`, 0 = `SIZE`), made larger
/// when a page is asking for a wider picture.
fn view_bounds(shell: u64, asked: Option<u32>) -> (u32, u32) {
    let base = if shell == 0 {
        SIZE
    } else {
        ((shell >> 32) as u32, shell as u32)
    };
    match asked {
        Some(w) if w > base.0 => (w, w * 9 / 16),
        _ => base,
    }
}

/// The widest thumbnail a request wants (`w`), or as made.
fn thumbnail_width(request: &Value) -> u32 {
    request["w"].as_u64().unwrap_or(1920).clamp(32, 1920) as u32
}

/// `frame` no wider than `width`, as a JPEG data URI.
fn jpeg_uri(frame: Frame, width: u32) -> Option<String> {
    let mut img = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba)?;
    if img.width() > width {
        let height = (img.height() * width / img.width()).max(1);
        img = image::imageops::resize(&img, width, height, image::imageops::FilterType::Triangle);
    }
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82)
        .encode_image(&rgb)
        .ok()?;
    Some(format!("data:image/jpeg;base64,{}", media::base64(&out)))
}

/// The size to scale a `w` by `h` picture to for the shell: within what was asked, never larger than
/// the picture, the picture's own shape kept, both sides even.
fn view_size(w: u32, h: u32) -> (u32, u32) {
    let asked = ASKED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
        .map(|(w, _)| w);
    let shell = VIEW.load(Ordering::Relaxed);
    scale_within(view_bounds(shell, asked), w, h)
}

/// `f` at exactly `w` by `h`: itself when it already is (no copy), else scaled.
fn fit_view(f: studio_video::Frame, w: u32, h: u32) -> studio_video::Frame {
    if (f.width, f.height) == (w, h) {
        f
    } else {
        f.scaled(w, h)
    }
}

fn scale_within((mw, mh): (u32, u32), w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return SIZE;
    }
    let width = mw
        .min(w)
        .min((u64::from(mh) * u64::from(w) / u64::from(h)) as u32);
    let height = (u64::from(width) * u64::from(h) / u64::from(w)) as u32;
    ((width & !1).max(2), (height & !1).max(2))
}

fn start(
    config: &HostConfig,
    project: Option<Project>,
    entitlements: Arc<entitlement::Entitlements>,
) -> Running {
    let log = config.log.clone();
    // Only the test rig comes with microphones of its own; every other set-up starts with the
    // channels the person added (a saved project's are put back by `projects::restart_with`).
    let starter = project.is_none();
    let mut project = project.unwrap_or_else(starter_project);
    apply_env_overrides(&mut project);
    let sources = project.sources.clone();
    let mut studio = Studio::new(project);
    let _ = studio.set_preview("wide");
    let _ = studio.cut(0, studio_core::edit::Origin::Manual);
    let _ = studio.set_preview("closeup");
    let cameras = vec![studio_auto::Camera {
        scene: "closeup".into(),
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
    // Look at the machine's encoders now, on a thread, so the first Record press is quick.
    studio_video::prewarm_recording();
    let mut extras = extras::Extras::default();
    let (video, bare, adapter) =
        match Gpu::shared(Prefer::Fastest).or_else(|_| Gpu::shared(Prefer::Software)) {
            Ok(gpu) => {
                let adapter = Some((gpu.adapter_name.clone(), gpu.software));
                // The program renders at the project's canvas size (what the recording is made
                // at); the page and the previews get a smaller copy, see SIZE.
                let mut engine = VideoEngine::at_canvas_size(studio, gpu);
                // "Automatic" is the project's own size and rate, not the choice that was already applied at start.
                if canvas_override().is_some() || program_fps().is_some() {
                    engine.set_base_output((1920, 1080), studio_core::time::Fps::F30);
                }
                ACTIVE_60.store(program_fps() == Some(60), Ordering::Relaxed);
                OUTPUT_DIRTY.store(false, Ordering::Relaxed);
                let (cw, ch) = {
                    let c = &engine.studio.project().canvas;
                    (c.width, c.height)
                };
                for s in &sources {
                    if let SourceKind::Color { rgba } = &s.kind {
                        engine.add_source(&s.id, Box::new(ColorSource::new(cw, ch, *rgba)));
                    }
                }
                extras = extras::Extras::attach(&mut engine);
                (Some(engine), None, adapter)
            }
            Err(e) => {
                log(&format!(
                    "studio: no graphics adapter, running without pictures: {e}"
                ));
                (None, Some(studio), None)
            }
        };
    let phone_start = Instant::now(); // the show clock starts here
    let editor: SharedEditor = Arc::new(Mutex::new(EditorPart::default()));
    let rig = Arc::new(Mutex::new(Rig {
        video,
        bare,
        pilot,
        captions: Captions::default(),
        note: String::new(),
        recording_dir: None,
        last_recording: None,
        recording_seq: 0,
        pending: None,
        editor: editor.clone(),
        pictures: Mutex::new(Default::default()),
        clip_host: clips::ClipHost::default(),
        extras,
        audio: None,
        clock: phone_start,
        recordings: config.recordings.clone(),
        adapter,
        entitlements,
        probed: None,
    }));
    // The mixer lives in the real-time audio engine; the page's faders are its mixer's controls.
    // A monitor bus only where something will play it: a switch that makes no sound is not offered.
    let player = config.monitor_playback.then(start_playback).flatten();
    let mut buses = vec![Bus::new("master", "Master")];
    if player.is_some() || config.on_monitor.is_some() {
        buses.push(Bus::new(inputs::MONITOR_BUS, "Monitor"));
    }
    let first_channels = if starter {
        vec![
            Channel::new("mic1", "Host mic", "master"),
            Channel::new("mic2", "Room mic", "master"),
        ]
    } else {
        vec![]
    };
    let audio_engine = AudioEngine::new(48_000, first_channels, buses, "master");
    let audio = Arc::new(Mutex::new(audio_engine));
    // Channels and inputs (add, remove, bind to a device, plug-ins, monitor) over the mixer, with
    // the self-tuning clean-up on each microphone and the master, driven by the page's check boxes.
    let mut inputs_surface = inputs::InputsSurface::new(audio.clone(), plugin_host());
    if starter {
        inputs_surface.adopt("mic1");
        inputs_surface.adopt("mic2");
    }
    let clean = inputs_surface.clean_rig();
    let demos = inputs_surface.demos();
    let wiring = inputs_surface.wiring();
    let listen = inputs_surface.listen();
    if let Ok(mut g) = rig.lock() {
        g.audio = Some(audio.clone());
    }
    // One credential store for the network cameras and the camera control back ends.
    let store: Arc<dyn SecretStore> = Arc::from(default_store());
    // Streaming out: destinations (keys in the same credential store), a backup beside the key map.
    let stream_dir = config
        .keys_file
        .as_ref()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    let broadcaster: stream::SharedBroadcaster =
        Arc::new(Mutex::new(studio_io::broadcast::Broadcaster::new(
            store.clone(),
            Some(stream_dir.as_ref().map_or_else(
                || std::env::temp_dir().join("SnapEye stream backups"),
                |d| d.join("Stream backups"),
            )),
        )));
    let broadcast_tick = broadcaster.clone();
    let stream_file = stream_dir.map(|d| d.join("stream.json"));
    let chat_store = store.clone();
    let lookup_store = store.clone();
    let mut cam_rig = CameraRig::new();
    cam_rig.set_factory(studio_camera::factory::standard(Box::new(
        move |account: &str| lookup_store.get(account).ok().flatten(),
    )));
    let cameras = Arc::new(Mutex::new(cam_rig));
    let vcam = Arc::new(Mutex::new(VcamHost::new()));
    let vcam_tick = vcam.clone();
    // The slides and the autopilot that follows singers and speakers (listens only while armed).
    let follow = Arc::new(Mutex::new(studio_pilot::host::PilotHost::default()));
    let follow_keep = follow.clone();
    let rig_keep = rig.clone();
    let phone_audio: phone::PhoneAudio = Arc::new(Mutex::new(Default::default()));
    let phone_audio_tick = phone_audio.clone();
    let input_clocks: InputClocks = Arc::default();
    let input_clocks_tick = input_clocks.clone();
    let picture_age: Arc<std::sync::atomic::AtomicU64> = Arc::default();
    let picture_age_tick = picture_age.clone();
    // How long the program's pictures wait for the sound of their moment (see `sync`): worked
    // out where the sound is mixed, applied where the pictures are polled.
    let picture_latency = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let picture_latency_tick = picture_latency.clone();
    let captured: Arc<std::sync::atomic::AtomicU64> = Arc::default();
    let counted = captured.clone();
    let capture_thread = config
        .capture_inputs
        .then(|| {
            start_capture(
                wiring,
                capture_feed(phone_audio.clone(), input_clocks.clone(), counted),
            )
        })
        .flatten();
    let demos_tick = demos.clone();
    let outputs = Arc::new(Outputs {
        captured,
        ..Outputs::default()
    });
    let outputs_tick = outputs.clone();
    let on_tick = config.on_tick.clone();
    let on_audio = config.on_audio.clone();
    let on_monitor = config.on_monitor.clone();
    let play_monitor = player.as_ref().map(playback::Playback::feed);
    let broadcast_audio = broadcaster.clone();
    let vis_feed = rig.lock().ok().and_then(|g| g.extras.feed());
    if let Ok(mut h) = follow.lock() {
        match (
            std::env::var_os("SNAPEYE_VOSK_LIB"),
            std::env::var_os("SNAPEYE_VOSK_MODEL"),
        ) {
            // An engine the user already has: use it as it is.
            (Some(lib), Some(model)) => {
                match studio_pilot::host::vosk_factory(
                    std::path::Path::new(&lib),
                    std::path::Path::new(&model),
                ) {
                    Ok(f) => h.set_factory(f),
                    Err(e) => log(&format!("autopilot speech model: {e}")),
                }
            }
            // Otherwise the engine downloads on first use into the app's own folder.
            _ => {
                if let (Some(plan), Some(dir)) =
                    (studio_pilot::installer::official_plan(), speech_dir())
                {
                    h.set_install(plan, dir);
                }
            }
        }
    }
    let follow_tick = follow.clone();
    let pres = present::PresentationSurface::new(follow.clone());
    let pres_tick = pres.ticker();
    let guest_surface = guests::GuestSurface::new(
        rig.clone(),
        phone_start,
        config.phone_bind.clone(),
        phone_audio.clone(),
        input_clocks.clone(),
        audio.clone(),
    );
    let guest_handle = guest_surface.handle();
    let chat_surface = chat::ChatSurface::new(chat_store);
    let chat_hub = chat_surface.hub();
    let cue_bus = cues::CueBus::default();
    let surface = CompositeSurface::default()
        .with(RigSurface(rig.clone()))
        .with(inputs_surface)
        .with(clean)
        .with(studio_pilot::surface::PilotSurface(follow.clone()))
        .with(pres)
        .with(VcamSurface(vcam.clone()))
        .with(EditorSurface(editor.clone()))
        .with(phone::PhoneSurface::new(
            rig.clone(),
            phone_start,
            config.phone_bind.clone(),
            phone_audio.clone(),
            input_clocks.clone(),
            audio.clone(),
        ))
        .with(guest_surface)
        // Camera controls and colour matching (cameras are added as their back ends are set up).
        .with(Projected::new(
            cameras.clone(),
            |c: &CameraRig| c,
            |c: &mut CameraRig| c,
        ))
        // Network cameras: discover, test, add (the login goes to the OS credential store), trust.
        .with(CameraManager::new(store))
        .with(stream::StreamSurface::new(broadcaster.clone(), stream_file))
        .with(chat_surface);
    // which output the monitor plays on: ours, or the app's (it reports its outputs)
    let surface = match &player {
        Some(p) => surface.with(p.surface()),
        None if config.on_monitor.is_some() => surface.with(playback::external_surface()),
        None => surface,
    };
    let scene_ids = surface.scene_ids();
    let surface = surface.with_keys(&scene_ids, config.keys_file.clone());

    let start = phone_start;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let cameras_tick = cameras.clone();
    let tick_log = log.clone();
    let thread = std::thread::Builder::new()
        .name("studio-tick".into())
        .spawn(move || {
            studio_video::qos::live();
            let mut next = Instant::now();
            // The program's first picture is waited for: from the engine's start, and again at every change of size or rate.
            let mut last_picture = Instant::now();
            let mut watch_from = Instant::now();
            let mut audio_done: u64 = 0;
            // The sound's recording was running on the last turn (a start is when the sound/picture alignment is measured again).
            let mut was_recording_audio = false;
            // `-SNAPEYE_DIAG`: every 5 s the diary says what the sound/picture alignment is made of.
            let diag_on = std::env::var_os("SNAPEYE_DIAG_FILE").is_some();
            let mut diary_at = Instant::now();
            let mut frames_at = Instant::now();
            // Ticks so far: the camera rig's thumbnails are made on every `THUMB_EVERY`th.
            let mut tick_no: u64 = 0;
            let mut chat_seq: u64 = 0;
            // When the host last told the pre-flight its facts: by the clock, not by ticks, so a slow
            // machine (long ticks) still reports every couple of seconds.
            let mut preflight_at: Option<Instant> = None;
            let mut applied: std::collections::HashMap<String, studio_color::Grade> =
                std::collections::HashMap::new();
            // The microphone is open only while autopilot is armed.
            let mut mic: Option<Mic> = None;
            while !flag.load(Ordering::SeqCst) {
                {
                    while outputs_tick.park.load(Ordering::SeqCst) && !flag.load(Ordering::SeqCst) {
                        outputs_tick.parked.store(true, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    outputs_tick.parked.store(false, Ordering::SeqCst);
                }
                let now = start.elapsed().as_micros() as u64;
                pres_tick.tick(now);
                let listening = match follow_tick.lock() {
                    Ok(mut h) => {
                        h.tick(now);
                        h.listening()
                    }
                    Err(_) => false,
                };
                if listening && mic.is_none() {
                    match start_mic(&follow_tick) {
                        Ok(m) => mic = Some(m),
                        Err(e) => {
                            if let Ok(mut h) = follow_tick.lock() {
                                h.disarm();
                                h.error = format!("The microphone could not be opened: {e}");
                            }
                        }
                    }
                } else if !listening {
                    mic = None;
                }
                let mut live: Option<(u32, u32, Vec<u8>)> = None;
                // The program as the virtual camera should get it: its own format, brand mark and
                // overlays (`frame_for(VirtualCamera)`), at the engine's size; the camera session
                // then fits it to the device's fixed size.
                let mut vcam_px: Option<(u32, u32, Vec<u8>)> = None;
                let mut preview: Option<(u32, u32, Vec<u8>)> = None;
                let mut want = vcam_tick.lock().ok().and_then(|v| v.wanted());
                if want.is_none() && outputs_tick.want_preview.load(Ordering::Relaxed) {
                    want = Some(CamWant::Preview);
                }
                // The show is live while any destination is on the air (marks that wait for it).
                let streaming_live = broadcast_tick.try_lock().ok().map(|mut b| b.any_live());
                let phase1 = Instant::now();
                let diary_due = diag_on && diary_at.elapsed() >= Duration::from_secs(5);
                let mut held_line = String::new();
                let mut drawn_as = ((0, 0), false);
                // Phase 1, under the lock: the show's clock, the clips and the plan for this picture.
                // The engine hands out the slow part (drawing and reading the picture back) as a job.
                let job = match rig.lock() {
                    Ok(mut g) => {
                        let recording_busy = g.recording_started();
                        // Clips: open and close their decoders, make the picture and sound follow the show.
                        let mut ch = std::mem::take(&mut g.clip_host);
                        if let Some(v) = &mut g.video {
                            if diary_due {
                                held_line = v
                                    .held_picture_ages_us(now)
                                    .iter()
                                    .map(|(id, ages)| {
                                        let ms: Vec<String> = ages.iter().map(|a| (a / 1000).to_string()).collect();
                                        format!("{id}[{}]", ms.join(","))
                                    })
                                    .collect::<Vec<_>>()
                                    .join(" ");
                            }
                            ch.sync(v, &audio, now, &*tick_log);
                            pres_tick.sync_sources(v);
                        }
                        g.clip_host = ch;
                        let mut ex = std::mem::take(&mut g.extras);
                        let job = match &mut g.video {
                            Some(v) => {
                                // A size or rate the person chose (or the watchdog fell back to) is taken on this turn, if the
                                // engine can: the scenes, sources and sound stay. A recording running makes it wait.
                                let mut changed = false;
                                if first_picture_overdue(last_picture.max(watch_from).elapsed()) {
                                    let from = (v.output().0, if ACTIVE_60.load(Ordering::Relaxed) { 60 } else { 30 });
                                    let lost = v.recover_program();
                                    if let Some((size, fps)) = next_lower_output(from.0, from.1) {
                                        tick_log(&format!("studio: no picture for {:?}; falling back from {:?} to {:?}{}", FIRST_PICTURE_WITHIN, from, (size, fps), if lost { " (the drawing was lost and is made again)" } else { "" }));
                                        let fps_v = if fps == 60 { studio_core::time::Fps::F60 } else { studio_core::time::Fps::F30 };
                                        if let studio_video::engine::OutputChange::Applied = v.set_output(Some(size), Some(fps_v)) {
                                            ACTIVE_60.store(fps == 60, Ordering::Relaxed);
                                            *FALLBACK.lock().unwrap_or_else(|e| e.into_inner()) = Some(OutputFallback {
                                                from,
                                                to: (size, fps),
                                                reason: "No picture came from the chosen size and rate, so Studio went down to the next lighter one.".into(),
                                            });
                                            changed = true;
                                        }
                                    } else if lost {
                                        changed = true;
                                    }
                                    watch_from = Instant::now();
                                } else if OUTPUT_DIRTY.load(Ordering::Relaxed) {
                                    let size = canvas_override();
                                    let fps = program_fps().map(|_| studio_core::time::Fps::F60);
                                    match v.set_output(size, fps) {
                                        studio_video::engine::OutputChange::Applied => {
                                            OUTPUT_DIRTY.store(false, Ordering::Relaxed);
                                            *OUTPUT_WAIT.lock().unwrap_or_else(|e| e.into_inner()) = None;
                                            ACTIVE_60.store(v.output().1 == studio_core::time::Fps::F60, Ordering::Relaxed);
                                            clear_output_fallback();
                                            changed = true;
                                        }
                                        studio_video::engine::OutputChange::Busy(why) => {
                                            *OUTPUT_WAIT.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
                                        }
                                    }
                                }
                                if changed {
                                    watch_from = Instant::now();
                                }
                                extras::before_tick(v, &mut ex, &outputs_tick.thumbs, now);
                                // The pictures the outputs need besides the program are drawn in
                                // the same render phase, with no lock held.
                                // While nothing records, streams or sends the program, draw it at the size the shell is handed
                                // anyway (the engine itself refuses while a recording is starting or running).
                                let outside_needs_canvas = recording_busy
                                    || streaming_live.unwrap_or(true)
                                    || vcam_tick.try_lock().map_or(true, |h| h.sends_program())
                                    || broadcast_tick.try_lock().map_or(true, |b| b.active())
                                    || matches!(want, Some(CamWant::Scene(_)));
                                let canvas = v.output().0;
                                drawn_as = (canvas, recording_busy);
                                v.set_lite_view(
                                    (!outside_needs_canvas && !FULL_PREVIEW.load(Ordering::Relaxed))
                                        .then(|| view_size(canvas.0, canvas.1)),
                                );
                                // Pictures wait for the sound only while something takes the program (a recording, a stream, the virtual
                                // camera, NDI): nothing else needs them aligned. The operator's own view is never made of held pictures:
                                // it is drawn again, small, from the newest ones (design/STUDIO-RECORDINGS.md, "The self-view").
                                v.set_picture_latency(sync::program_hold_us(
                                    picture_latency_tick.load(Ordering::Relaxed),
                                    outside_needs_canvas,
                                ));
                                v.set_fresh_view(Some(view_size(canvas.0, canvas.1)));
                                v.set_preview_size(Some(view_size(canvas.0, canvas.1)));
                                v.set_aux_renders(studio_video::engine::AuxRenders {
                                    preview: matches!(want, Some(CamWant::Preview)),
                                    monitor: false,
                                    scenes: match &want {
                                        Some(CamWant::Scene(k)) => vec![k.to_string()],
                                        _ => Vec::new(),
                                    },
                                });
                                match v.begin_tick(now) {
                                Ok(j) => Some(j),
                                Err(e) => {
                                    tick_log(&format!("studio tick: {e}"));
                                    None
                                }
                                }
                            }
                            None => None,
                        };
                        g.extras = ex;
                        // A writer that failed in this step has ended the recording; say so before
                        // the lock is let go, so the page never shows idle with no word why.
                        g.poll_failed_recording();
                        job
                    }
                    Err(_) => None,
                };
                // Phase 2, with no lock held: draw the picture. A press that arrives meanwhile
                // is answered at once and shows in the next picture.
                outputs_tick.phase_us[0].store(phase1.elapsed().as_micros() as u64, Ordering::Relaxed);
                let phase2 = Instant::now();
                // A draw that panics (graphics memory, a driver) must not end the turns for good: the picture is skipped, the program is
                // made again by the watchdog if it stays lost, and the log says what happened.
                #[cfg(test)]
                if job.is_some() {
                    let ms = outputs_tick.render_stall_ms.load(Ordering::Relaxed);
                    if ms > 0 {
                        std::thread::sleep(Duration::from_millis(ms));
                    }
                }
                let rendered = job.and_then(|j| {
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || j.render())) {
                        Ok(r) => Some(r),
                        Err(p) => {
                            let why = p
                                .downcast_ref::<&str>()
                                .map(|s| (*s).to_string())
                                .or_else(|| p.downcast_ref::<String>().cloned())
                                .unwrap_or_else(|| "an unknown error".into());
                            tick_log(&format!("studio: drawing the picture failed: {why}"));
                            None
                        }
                    }
                });
                outputs_tick.phase_us[1].store(phase2.elapsed().as_micros() as u64, Ordering::Relaxed);
                let phase3 = Instant::now();
                // Phase 3, under the lock again: take the picture, send it where it goes, and let
                // the autopilot and the recording catch up.
                let waited_for_lock = rig.lock();
                let lock_wait_ms = phase3.elapsed().as_millis() as u64;
                if let Ok(mut g) = waited_for_lock {
                    if let (Some(v), Some(r)) = (&mut g.video, rendered) {
                        let finishing = Instant::now();
                        let finished = v.finish_tick(r);
                        outputs_tick.phase_us[2].store(
                            finishing.elapsed().as_micros() as u64,
                            Ordering::Relaxed,
                        );
                        match finished {
                            Ok(mut out) => {
                                if !WITHHOLD_PICTURES.load(Ordering::Relaxed) {
                                    last_picture = Instant::now();
                                }
                                extras::after_tick(v, &out, &outputs_tick.thumbs);
                                // What the operator sees has the brand marks that are on for the
                                // preview drawn in.
                                let view_src = out.fresh.take().unwrap_or_else(|| out.live.clone());
                                let marked = v.frame_for(
                                    studio_core::bug::OutputKind::Preview,
                                    &view_src,
                                    now,
                                );
                                let shown = marked.as_ref().unwrap_or(&view_src);
                                outputs_tick.view_age_us.store(out.view_age_us.unwrap_or(u64::MAX), Ordering::Relaxed);
                                let shown_size = (shown.width, shown.height);
                                // Destinations get the program at full size with the marks that are on
                                // for the stream (each scales it to its own size); NDI its own.
                                if let Ok(mut b) = broadcast_tick.try_lock() {
                                    // (A picture drawn light before this one's stream began is not sent: the next is at the canvas.)
                                    if b.active() && !out.lite {
                                        // RTMP and WHIP get the stream's marks, SRT its own.
                                        let stream = Arc::new(out.for_stream().clone());
                                        let srt = v
                                            .frame_for(
                                                studio_core::bug::OutputKind::Srt,
                                                &out.live,
                                                now,
                                            )
                                            .map_or_else(|| stream.clone(), Arc::new);
                                        b.push_frames(&stream, &srt, (now / 1000) as u32);
                                        if b.ndi_name().is_some() {
                                            let ndi = v
                                                .frame_for(
                                                    studio_core::bug::OutputKind::Ndi,
                                                    &out.live,
                                                    now,
                                                )
                                                .unwrap_or_else(|| out.live.clone());
                                            b.push_ndi(&ndi);
                                        }
                                    }
                                }
                                if !out.lite && vcam_tick.try_lock().is_ok_and(|h| h.sends_program()) {
                                    let dressed = v.frame_for(
                                        studio_core::bug::OutputKind::VirtualCamera,
                                        &out.live,
                                        now,
                                    );
                                    let vf = dressed.as_ref().unwrap_or(&out.live);
                                    vcam_px = Some((vf.width, vf.height, vf.rgba.to_vec()));
                                }
                                let (vw, vh) = view_size(shown_size.0, shown_size.1);
                                let f = match marked {
                                    Some(m) => fit_view(m, vw, vh),
                                    None => fit_view(view_src, vw, vh),
                                };
                                // (the program's own picture is let go first, so the bytes are handed on, not copied)
                                out.live = studio_video::Frame::new(0, 0, Vec::new(), now);
                                live = Some((f.width, f.height, f.rgba.into()));
                                let aux = match &want {
                                    Some(CamWant::Preview) => out.preview.take(),
                                    Some(CamWant::Scene(k)) => out.scene_frames.remove(k.as_str()),
                                    None => None,
                                };
                                preview = aux.map(|f| {
                                    let (vw, vh) = view_size(f.width, f.height);
                                    let f = fit_view(f, vw, vh);
                                    (f.width, f.height, f.rgba.into())
                                });
                            }
                            Err(e) => tick_log(&format!("studio tick: {e}")),
                        }
                    }
                    g.poll_recording();
                    g.captions.now = now;
                    g.pilot.set_layout_inputs(studio_auto::LayoutInputs {
                        content_playing: false,
                        content: None,
                        feeds: feeds.clone(),
                        speaking: std::collections::BTreeSet::new(),
                    });
                    let (pilot, studio) = g.parts();
                    if let Some(l) = streaming_live {
                        studio.set_live(l);
                    }
                    let _ = pilot.tick(studio, now);
                    // What the engine asks the outside parts to do, sorted by who acts.
                    cue_bus.fill(studio.take_host_cues());
                    // Chat read from the platforms goes into the comments feed.
                    for m in chat_hub.after(chat_seq) {
                        chat_seq = chat_seq.max(m.seq);
                        let _ = studio.press(
                            now,
                            "comment_add",
                            Some(&serde_json::json!({
                                "text": m.text, "author": m.author, "platform": m.platform,
                                "at": m.at_ms / 1000, "id": format!("{}:{}", m.platform, if m.id.is_empty() { m.seq.to_string() } else { m.id.clone() }),
                            })),
                        );
                    }
                    // The facts only the host knows, for the pre-flight check (about every 2 s).
                    if preflight_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                        if let Ok(b) = broadcast_tick.try_lock() {
                            // Only now: if the streams were busy, ask again on the next tick.
                            preflight_at = Some(Instant::now());
                            // On air: what is running. Otherwise: what Go Live would start.
                            let on_air = b.specs().iter().any(|d| b.running(&d.id));
                            let on = |id: &str| if on_air { b.running(id) } else { b.selected(id) };
                            let dests: Vec<Value> = b
                                .specs()
                                .iter()
                                .map(|d| {
                                    serde_json::json!({"id": d.id, "name": d.name, "enabled": on(&d.id), "key_present": b.has_key(&d.id)})
                                })
                                .collect();
                            let kbps: u32 = b
                                .specs()
                                .iter()
                                .filter(|d| on(&d.id))
                                .map(|d| d.video_kbps + d.audio_kbps)
                                .sum();
                            let _ = studio.press(
                                now,
                                "preflight_inputs",
                                Some(&serde_json::json!({"mode": "stream", "destinations": dests, "stream_kbps": kbps})),
                            );
                        }
                    }
                }
                guest_handle.apply_cues(&cue_bus.take("guests"));
                // A show or preset was opened: choose its destinations for the next Go Live.
                // Opening a file never starts a stream, and never stops one that is running.
                for c in cue_bus.take("destinations") {
                    if c.payload["type"] == "enable" {
                        let only: Vec<String> = c.payload["only"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                            .unwrap_or_default();
                        if let Ok(mut b) = broadcast_tick.lock() {
                            b.select(Some(only));
                        }
                        // Tell the pre-flight on the next tick, not up to a second later.
                        preflight_at = None;
                    }
                }
                // Hiding or banning a comment is on the screen only: reading chat is anonymous
                // (Twitch) or read-only (YouTube), so nothing is sent back to the platforms.
                let _ = cue_bus.take("comments");
                let mut levels: Vec<(String, f32)> = vec![];
                if let Ok(mut a) = audio.lock() {
                    // The mixer runs on the show clock: one block per 1600 frames of wall time, so a
                    // slow picture doesn't starve the sound. After a long stall it skips ahead; the
                    // recording fills such a gap with silence itself, and a burst of catch-up blocks
                    // would be taken for real time. (Without microphones the blocks are silence, which keeps
                    // the meters and ramps moving.)
                    // From the clock as it is now, not as it was when this turn began: a slow picture (the draw ran for a second)
                    // would make `now` that much stale, and the recording's time zero (taken fresh, below) would lie after
                    // the blocks owed, so nothing was mixed until the clock caught up and the recording was silent.
                    let target = (start.elapsed().as_micros() as u64) * 48 / 1000;
                    let recording_audio = a.audio_recording();
                    if recording_audio && !was_recording_audio {
                        // The recording's time zero is now: its first block must begin at or after it (a block that began
                        // before it would be put at zero and the sound would be late by what it lies before), so the blocks
                        // owed from before it are given up (nothing before the start is recorded).
                        let zero = (start.elapsed().as_micros() as u64) * 48 / 1000;
                        if audio_done < zero {
                            audio_done = zero.div_ceil(1600) * 1600;
                        }
                        // A recording starts: the alignment is measured afresh from what is here now (nothing is carried
                        // over from the recording before, or from a stretch where the mixer's turns did not come).
                        if let (Ok(mut q), Ok(mut clocks)) = (phone_audio_tick.lock(), input_clocks_tick.lock()) {
                            let block_us = (audio_done * 1000 / 48) as i64;
                            let mixer_us = u64::from(a.mix_latency_samples()) * 1_000_000 / 48_000;
                            let wanted = sync::wanted_sound_age_us(picture_age_tick.swap(0, Ordering::Relaxed), mixer_us);
                            for (id, buf) in q.iter_mut() {
                                let Some(c) = clocks.get_mut(id) else { continue };
                                let r = c.remeasure(buf, block_us, wanted);
                                if diag_on {
                                    tick_log(&format!(
                                        "sync {id}: recording starts: sound waiting {} ms, its age {} ms before and {} ms after the measurement was made again ({} ms of stale sound let go)",
                                        r.queue_ms,
                                        r.age_before_us.map_or(-1, |a| (a / 1000) as i64),
                                        r.age_after_us.map_or(-1, |a| (a / 1000) as i64),
                                        r.shed_ms,
                                    ));
                                }
                            }
                        }
                    }
                    was_recording_audio = recording_audio;
                    let plan = audio_catch_up(audio_done, target, recording_audio);
                    let mut ran = 0;
                    while ran < plan.run {
                        // Sound from paired phones and fed inputs: a block for each with a mixer input.
                        let mut blocks: Vec<(String, Vec<f32>)> = vec![];
                        if let Ok(mut q) = phone_audio_tick.lock() {
                            let mut clocks = input_clocks_tick.lock();
                            let block_us = (audio_done * 1000 / 48) as i64;
                            let mixer_us = u64::from(a.mix_latency_samples()) * 1_000_000 / 48_000;
                            let pic_age = picture_age_tick.load(Ordering::Relaxed);
                            for (id, buf) in q.iter_mut() {
                                if a.mixer_ref().channel_levels(id).is_none() {
                                    buf.clear(); // no mixer input for it (yet): don't let it pile up
                                    continue;
                                }
                                let b = match clocks.as_mut().ok().and_then(|c| c.get_mut(id)) {
                                    // a fed input: its age at the mix is noted
                                    Some(c) => {
                                        // a camera slower than this input: the sound waits for its picture
                                        c.delay_to(buf, sync::wanted_sound_age_us(pic_age, mixer_us));
                                        c.take_block(buf, 1600, block_us)
                                    }
                                    None => {
                                        let n = buf.len().min(1600);
                                        let mut b: Vec<f32> = buf.drain(..n).collect();
                                        b.resize(1600, 0.0);
                                        b
                                    }
                                };
                                blocks.push((id.clone(), b));
                            }
                        }
                        // demo channels make their own sound
                        if let Ok(mut d) = demos_tick.lock() {
                            for (id, src) in d.iter_mut() {
                                if a.mixer_ref().channel_levels(id).is_some() {
                                    blocks.push((id.clone(), src.next_block(1600)));
                                }
                            }
                        }
                        let inputs: Vec<(&str, &[f32])> = blocks
                            .iter()
                            .map(|(i, b)| (i.as_str(), b.as_slice()))
                            .collect();
                        let out = if recording_audio {
                            a.process_follow(&inputs, 1600, ((start.elapsed().as_micros() as u64) * 48 / 1000).saturating_sub(audio_done))
                        } else {
                            a.process(&inputs, 1600)
                        };
                        if let Ok(mut b) = broadcast_audio.try_lock() {
                            b.push_audio(&out.program.l, &out.program.r);
                        }
                        if let Some(f) = &vis_feed {
                            extras::feed(f, &out.program.l, &out.program.r);
                        }
                        if let Ok(mut v) = vcam_tick.lock() {
                            v.send_audio(&out.program.l, &out.program.r);
                        }
                        if let Some(f) = &on_audio {
                            f(&out.program.l, &out.program.r);
                        }
                        if let Some(m) = out.live.get(inputs::MONITOR_BUS) {
                            // the program too, when asked for, unless a solo is being heard alone
                            let with_program = listen.program() && !a.mixer_ref().any_solo();
                            let (l, r): (std::borrow::Cow<[f32]>, std::borrow::Cow<[f32]>) =
                                if with_program {
                                    let mix = |m: &[f32], p: &[f32]| -> Vec<f32> {
                                        m.iter().zip(p).map(|(a, b)| a + b).collect()
                                    };
                                    (
                                        mix(&m.l, &out.program.l).into(),
                                        mix(&m.r, &out.program.r).into(),
                                    )
                                } else {
                                    ((&m.l[..]).into(), (&m.r[..]).into())
                                };
                            if let Some(f) = &on_monitor {
                                f(&l, &r);
                            }
                            if let Some(f) = &play_monitor {
                                f(&l, &r);
                            }
                        }
                        audio_done += 1600;
                        ran += 1;
                    }
                    if plan.skip > 0 {
                        // Far behind: skip ahead, no burst. A recording is told, so its files carry the gap as a counted
                        // span of the show clock and sound and picture stay together.
                        audio_done += plan.skip;
                        a.skip_audio_frames(plan.skip);
                    }
                    // Sound that has waited longer than the model explains (the mixer's turns stopped, or were given up)
                    // is let go: it would stay that late for every recording after.
                    if let (Ok(mut q), Ok(mut clocks)) = (phone_audio_tick.lock(), input_clocks_tick.lock()) {
                        let block_us = (audio_done * 1000 / 48) as i64;
                        let mixer_us = u64::from(a.mix_latency_samples()) * 1_000_000 / 48_000;
                        let wanted = sync::wanted_sound_age_us(picture_age_tick.load(Ordering::Relaxed), mixer_us);
                        for (id, buf) in q.iter_mut() {
                            let Some(c) = clocks.get_mut(id) else { continue };
                            let (before, shed) = (c.age_at(buf, block_us), c.heal(buf, block_us, wanted));
                            if shed > 0 && diag_on {
                                tick_log(&format!(
                                    "sync {id}: {} ms of stale sound let go (it was {} ms old at the mix)",
                                    shed * 1000 / 48_000,
                                    before.map_or(-1, |a| (a / 1000) as i64),
                                ));
                            }
                        }
                    }
                    // The pictures wait as long as the sound's age at the mix, and the mixer's own delay.
                    // (the input queues are locked before the clocks, as everywhere else)
                    let queue_lens: std::collections::HashMap<String, usize> = if diary_due {
                        phone_audio_tick
                            .lock()
                            .map(|q| q.iter().map(|(k, v)| (k.clone(), v.len())).collect())
                            .unwrap_or_default()
                    } else {
                        Default::default()
                    };
                    if let Ok(c) = input_clocks_tick.lock() {
                        let mixer_us = u64::from(a.mix_latency_samples()) * 1_000_000 / 48_000;
                        let latency = sync::picture_latency_us(c.values(), mixer_us);
                        picture_latency_tick.store(latency, Ordering::Relaxed);
                        if diary_due {
                            diary_at = Instant::now();
                            let va = outputs_tick.view_age_us.load(Ordering::Relaxed);
                            tick_log(&format!(
                                "preview: newest camera picture in the self-view is {} ms old at the tick (arrival to display; capture to host {} ms on top), program hold {} ms applies to recording/outputs only, view drawn from newest pictures: {}",
                                if va == u64::MAX { -1 } else { (va / 1000) as i64 },
                                picture_age_tick.load(Ordering::Relaxed) / 1000,
                                latency / 1000,
                                latency > 0,
                            ));
                            let pic = picture_age_tick.load(Ordering::Relaxed);
                            for (id, clock) in c.iter() {
                                let Some(d) = clock.diag(queue_lens.get(id).copied().unwrap_or(0)) else { continue };
                                // What the model puts between this mic and the pictures: the sound is mixed
                                // `age at mix + mixer` after it was captured, a picture shown `latency`
                                // after; the difference is the trim (and, with no trim, rounding).
                                let sound_us = d.age_at_mix_us.unwrap_or(0) + mixer_us;
                                let offset_ms = (sound_us as i64 - latency as i64) / 1000;
                                tick_log(&format!(
                                    "sync {id}: shell age {} ms (used {}, buffer {}), age at mix {} ms, queue {} ms, mixer {} ms, picture age on arrival {} ms, pictures held {} ms [{}], trim {} ms (stamp +{} ms, line {} ms), stale sound let go so far {} ms, effective offset sound-picture {} ms",
                                    d.said_age_us / 1000,
                                    d.used_age_us / 1000,
                                    d.buffer_ms,
                                    d.age_at_mix_us.map_or(-1, |a| (a / 1000) as i64),
                                    d.queue_ms,
                                    mixer_us / 1000,
                                    pic / 1000,
                                    latency / 1000,
                                    held_line,
                                    clock.trim_ms(),
                                    d.advance_ms,
                                    d.delay_ms,
                                    d.shed_ms,
                                    offset_ms + clock.trim_ms().max(0) as i64,
                                ));
                            }
                        }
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
                outputs_tick.phase_us[3].store(phase3.elapsed().as_micros() as u64, Ordering::Relaxed);
                // `-SNAPEYE_DIAG`: every 5 s, what each stage of a picture took, the rate and what was missed (design/STUDIO-HEAT.md).
                studio_video::perf::STAGES.tick.add(phase1.elapsed());
                if diag_on && frames_at.elapsed() >= Duration::from_secs(5) {
                    let secs = frames_at.elapsed().as_secs_f64();
                    frames_at = Instant::now();
                    let (size, recording) = drawn_as;
                    let rate = if ACTIVE_60.load(Ordering::Relaxed) { 60.0 } else { 30.0 };
                    tick_log(&studio_video::perf::STAGES.line(secs, size, rate, recording));
                }
                // A tick that took a long time says where, at most once a second (the cost of one
                // picture is what a starved machine's frame rate is made of).
                {
                    static LAST_SLOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                    static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
                    let ms = phase1.elapsed().as_millis() as u64;
                    let at = T0.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1;
                    if ms > SLOW_TICK_LOG_MS && at.saturating_sub(LAST_SLOW.load(Ordering::Relaxed)) > 1000 {
                        LAST_SLOW.store(at, Ordering::Relaxed);
                        let ph: [u64; 4] = std::array::from_fn(|i| {
                            outputs_tick.phase_us[i].load(Ordering::Relaxed) / 1000
                        });
                        tick_log(&format!(
                            "RECDIAG slow tick {ms} ms: begin {} ms, render {} ms (no lock), finish_tick {} ms, locked part after the render {} ms (of which waiting for the lock {lock_wait_ms} ms)",
                            ph[0], ph[1], ph[2], ph[3]
                        ));
                    }
                }
                if let Some((w, h, px)) = live {
                    if let Ok(mut v) = vcam_tick.lock() {
                        match &vcam_px {
                            Some((vw, vh, vpx)) => v.send(vpx, *vw, *vh, preview.as_ref()),
                            None => v.send(&px, w, h, preview.as_ref()),
                        }
                    }
                    let frame = Frame {
                        width: w,
                        height: h,
                        rgba: px,
                    };
                    if let Some(f) = &on_tick {
                        f(now, Some(&frame));
                    }
                    if let Ok(mut p) = outputs_tick.program.lock() {
                        *p = Some(Arc::new(frame));
                    }
                    outputs_tick.ticks.fetch_add(1, Ordering::SeqCst);
                } else if let Some(f) = &on_tick {
                    f(now, None);
                }
                if let Some((w, h, px)) = preview {
                    if let Ok(mut p) = outputs_tick.preview.lock() {
                        *p = Some(Arc::new(Frame {
                            width: w,
                            height: h,
                            rgba: px,
                        }));
                    }
                }
                // Cameras: pictures in for matching, who is on air, the grade back out, shots recalled
                // when a scene goes to the program.
                let (mut thumbs, mut on_air, mut changes) = (vec![], vec![], vec![]);
                if let Ok(mut g) = rig.lock() {
                    if let Some(v) = &mut g.video {
                        // Scopes and matching need a few looks a second, not one per picture: a thumbnail averages
                        // every pixel of every source, which was the largest single cost of a tick with several
                        // cameras (measured, design/STUDIO-HEAT.md).
                        if tick_no.is_multiple_of(THUMB_EVERY) {
                            thumbs = v.source_thumbs(160, 90);
                            on_air = v.on_air_sources(now);
                        }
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
                tick_no = tick_no.wrapping_add(1);
                let period = tick_period_for(ACTIVE_60.load(Ordering::Relaxed).then_some(60));
                next = next_tick(next, Instant::now(), period);
                let wait = next.saturating_duration_since(Instant::now());
                std::thread::sleep(wait);
            }
        })
        .ok();
    Running {
        input_audio: phone_audio.clone(),
        input_clocks,
        picture_age: picture_age.clone(),
        rig: rig_keep,
        outputs,
        follow: follow_keep,
        surface,
        _capture: capture_thread,
        _playback: player,
        start,
        stop,
        thread,
    }
}

/// The live preview of a title or overlay of any kind: `{"overlay": <the overlay as the editor has
/// it: the state item unchanged, or the stored form>}` or `{"preset": "<design id>", "fields":
/// {...}}`, with `width` (default 640), `moment` (`in`, `hold` or `out`, default `hold`), `at_ms`
/// (into the entrance or exit; in the hold it moves a ticker along and runs a countdown down), `bg`
/// (`#rrggbb`, or `none` for a picture with its own alpha) and `safe_area` (`off`, `action`,
/// `title`). The picture is straight RGBA at 16:9; see design/STUDIO-PROTOCOL.md.
pub fn design_preview(request: &Value) -> Result<studio_video::frame::Frame, String> {
    use studio_video::designrender::{render_preview, Backdrop, Moment};
    let mut overlay: studio_core::overlay::Overlay = match request.get("overlay") {
        Some(o) => {
            serde_json::from_value(preview_overlay(o)).map_err(|e| format!("the overlay: {e}"))?
        }
        None => {
            let preset = request["preset"]
                .as_str()
                .ok_or("send an 'overlay' or a 'preset'")?;
            studio_core::overlay::Overlay::from_design_preset(preset, "preview", "Preview")
                .ok_or_else(|| format!("no design called '{preset}'"))?
        }
    };
    if let Some(f) = request.get("fields").and_then(Value::as_object) {
        for (k, v) in f {
            if let Some(t) = v.as_str() {
                overlay.fields.insert(k.clone(), t.to_string());
            }
        }
    }
    if overlay.kind == studio_core::overlay::OverlayKind::Image
        && overlay.image.as_deref().is_none_or(|p| p.trim().is_empty())
    {
        return Err("choose a picture first".into());
    }
    if let Some(p) = overlay.problems().into_iter().next() {
        return Err(p);
    }
    let moment = match request["moment"].as_str().unwrap_or("hold") {
        "in" => Moment::In,
        "hold" => Moment::Hold,
        "out" => Moment::Out,
        other => return Err(format!("moment is in, hold or out, not '{other}'")),
    };
    let bg = match request["bg"].as_str() {
        None => Backdrop::Color([43, 47, 58]),
        Some("none" | "transparent") => Backdrop::Transparent,
        Some(c) => match studio_core::design::parse_color(c) {
            Some([_, _, _, 0]) => Backdrop::Transparent,
            Some([r, g, b, _]) => Backdrop::Color([r, g, b]),
            None => return Err(format!("'{c}' is not a colour like #1a2b3c (or none)")),
        },
    };
    let safe: studio_core::bug::SafeArea = match request.get("safe_area") {
        None | Some(Value::Null) => studio_core::bug::SafeArea::Off,
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "safe_area is off, action or title".to_string())?,
    };
    let at_us = (request["at_ms"].as_f64().unwrap_or(0.0).max(0.0) * 1000.0) as u64;
    let width = request["width"].as_u64().unwrap_or(640) as u32;
    if overlay.design.is_some() {
        return render_preview(&overlay, width, moment, at_us, bg, safe)
            .ok_or_else(|| "nothing to draw".into());
    }
    overlay_preview(&overlay, width, moment, at_us, bg, safe)
        .ok_or_else(|| "nothing to draw".into())
}

/// The overlay of a preview request in the form it is stored in. An editor may send the state item
/// as it got it (`overlay_kind`, animation and hold times in milliseconds, the look at the top
/// level); a request already in the stored form comes back unchanged.
fn preview_overlay(sent: &Value) -> Value {
    let mut o = sent.clone();
    let Some(m) = o.as_object_mut() else {
        return o;
    };
    if let Some(kind) = m.remove("overlay_kind") {
        if !kind.is_null() {
            m.insert("kind".into(), kind);
        }
    }
    let micros = |ms: &Value| ms.as_f64().map(|v| (v.max(0.0) * 1000.0).round() as u64);
    for k in ["anim_in", "anim_out"] {
        if let Some(a) = m.get_mut(k).and_then(Value::as_object_mut) {
            if !a.contains_key("duration_us") {
                let us = a.get("duration_ms").and_then(micros).unwrap_or(0);
                a.insert("duration_us".into(), us.into());
            }
        }
    }
    if !m.contains_key("hold_us") {
        if let Some(ms) = m.get("hold_ms") {
            // No time, or none at all, both mean "until it is hidden".
            let us = micros(ms).filter(|us| *us > 0);
            m.insert("hold_us".into(), us.map_or(Value::Null, Value::from));
        }
    }
    if !m.contains_key("style") {
        let mut style = serde_json::Map::new();
        for k in ["text_color", "bg_color", "text_scale"] {
            if let Some(v) = m.get(k).filter(|v| !v.is_null()) {
                style.insert(k.into(), v.clone());
            }
        }
        if !style.is_empty() {
            m.insert("style".into(), Value::Object(style));
        }
    }
    if let Some(c) = m.get_mut("countdown").and_then(Value::as_object_mut) {
        if !c.contains_key("duration_us") {
            if let Some(us) = c.get("duration_ms").and_then(micros) {
                c.insert("duration_us".into(), us.into());
            }
        }
    }
    o
}

/// An overlay that is not a designed title (a banner, a lower third, a news ticker, a countdown, a
/// picture, a social handle, a comment) drawn on its own, the way [`design_preview`] draws a design:
/// `width` by `width * 9 / 16`, at `moment`, placed with the project's `safe` area. In the hold,
/// `at_us` is how long it has been up, so a ticker moves along and a countdown runs down.
fn overlay_preview(
    overlay: &studio_core::overlay::Overlay,
    width: u32,
    moment: studio_video::designrender::Moment,
    at_us: Micros,
    backdrop: studio_video::designrender::Backdrop,
    safe: studio_core::bug::SafeArea,
) -> Option<studio_video::frame::Frame> {
    use studio_core::overlay::OverlayRt;
    use studio_video::designrender::{Backdrop, Moment};
    use studio_video::frame::Frame;
    // The preview has its own clock: a countdown counts from the moment it is shown here.
    let mut overlay = overlay.clone();
    if let Some(c) = overlay.countdown.as_mut() {
        c.state = studio_core::overlay::CountState::Auto;
    }
    let w = width.clamp(64, 3840);
    let h = (w * 9 / 16).max(36);
    let (tin, tout) = (overlay.in_us(), overlay.out_us());
    let (rt, now) = match moment {
        Moment::In => (
            OverlayRt {
                shown_at: 0,
                hiding_at: None,
            },
            at_us.min(tin.saturating_sub(1)),
        ),
        Moment::Hold => (
            OverlayRt {
                shown_at: 0,
                hiding_at: None,
            },
            tin + 500_000 + at_us,
        ),
        Moment::Out => (
            OverlayRt {
                shown_at: 0,
                hiding_at: Some(tin + 1_000_000),
            },
            tin + 1_000_000 + at_us.min(tout.saturating_sub(1)),
        ),
    };
    // Nothing left to draw (an exit with no length, at its end) is an empty picture, not a refusal.
    let draws: Vec<_> = rt.draw(&overlay, now, None, safe).into_iter().collect();
    let mut painter = studio_video::overlay::OverlayPainter::new();
    let mut paint = |bg: [u8; 3]| {
        let mut frame = Frame::new(
            w,
            h,
            [bg[0], bg[1], bg[2], 255].repeat(w as usize * h as usize),
            0,
        );
        painter.paint(&mut frame, &draws);
        frame
    };
    match backdrop {
        Backdrop::Color(c) => Some(paint(c)),
        Backdrop::Transparent => {
            let (black, white) = (paint([0, 0, 0]), paint([255, 255, 255]));
            Some(straight_alpha(&black, &white))
        }
    }
}

/// Straight RGBA from the same picture painted over black and over white: the two differ only by
/// what shows through, which gives each pixel's alpha (1 - the difference) and its own colour (the
/// black one over alpha). The blend is done in linear light, so the maths is too. This is what
/// `studio_video::designrender::render_preview` does for a designed title.
fn straight_alpha(
    black: &studio_video::frame::Frame,
    white: &studio_video::frame::Frame,
) -> studio_video::frame::Frame {
    let lin = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let enc = |l: f32| {
        let l = l.clamp(0.0, 1.0);
        let c = if l <= 0.003_130_8 {
            l * 12.92
        } else {
            1.055 * l.powf(1.0 / 2.4) - 0.055
        };
        (c * 255.0).round() as u8
    };
    let mut out = black.clone();
    for (o, (b, wh)) in out.rgba.as_chunks_mut::<4>().0.iter_mut().zip(
        black
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(white.rgba.as_chunks::<4>().0.iter()),
    ) {
        if b[..3] == wh[..3] {
            // Unchanged by the background: fully drawn there.
            o[3] = 255;
            continue;
        }
        let diff = (0..3).map(|k| lin(wh[k]) - lin(b[k])).sum::<f32>() / 3.0;
        let alpha = (1.0 - diff).clamp(0.0, 1.0);
        for k in 0..3 {
            o[k] = if alpha > 0.001 {
                enc(lin(b[k]) / alpha)
            } else {
                0
            };
        }
        o[3] = (alpha * 255.0).round() as u8;
    }
    out
}

/// The words a title preview request carries: the draft's own and any sent beside it.
fn typed_words(request: &Value) -> impl Iterator<Item = &str> {
    [&request["overlay"]["fields"], &request["fields"]]
        .into_iter()
        .filter_map(Value::as_object)
        .flat_map(|m| m.values().filter_map(Value::as_str))
}

/// Run one request of the wire format against the engine, starting it if this is the first.
pub fn handle(state: &StudioState, request: &Value) -> Value {
    let answer = handle_inner(state, request);
    // Keep "last session" up to date after changes (at most every few seconds; not while a project
    // is being put in place, when the set-up is half built).
    if matches!(request["op"].as_str(), Some("press" | "set_option"))
        && answer["ok"] == true
        && !state.restoring.load(Ordering::SeqCst)
    {
        let due = state
            .autosaved
            .lock()
            .map(|mut g| {
                let go = g.is_none_or(|t| t.elapsed() > Duration::from_secs(3));
                if go {
                    *g = Some(Instant::now());
                }
                go
            })
            .unwrap_or(false);
        if due {
            projects::autosave(state);
        }
    }
    answer
}

fn handle_inner(state: &StudioState, request: &Value) -> Value {
    // A picture, not a press: the newest thumbnail of a source or scene (see `thumbnails_watch`),
    // as a PNG data URI (JPEG with `"format": "jpeg"`, much smaller for a phone), or null when
    // there is none yet. It never starts the engine.
    if request["op"] == "thumbnail" {
        let id = request["id"].as_str().unwrap_or_default();
        if request["format"] == "jpeg" {
            let jpeg = state
                .thumbnail_frame(id)
                .and_then(|f| jpeg_uri(f, thumbnail_width(request)));
            return serde_json::json!({"ok": true, "thumbnail": jpeg});
        }
        let png = state.thumbnail_frame(id).map(|f| {
            let png = studio_video::sources::encode_png(&studio_video::frame::Frame {
                width: f.width,
                height: f.height,
                rgba: f.rgba.into(),
                pts: 0,
            });
            format!("data:image/png;base64,{}", media::base64(&png))
        });
        return serde_json::json!({"ok": true, "thumbnail": png});
    }
    // The program or preview picture at the size the page shows it, as a JPEG data URI (null when
    // there is none yet). It never starts the engine.
    if request["op"] == "picture" {
        let width = request["w"].as_u64().unwrap_or(640).clamp(160, 1920) as u32;
        want_view_width(width);
        let frame = if request["which"] == "preview" {
            state.preview_frame()
        } else {
            state.program_frame()
        };
        return serde_json::json!({"ok": true, "picture": frame.and_then(|f| jpeg_uri(f, width))});
    }
    // A designed title drawn for an editor's live preview: no engine needed, so it never starts it.
    if request["op"] == "design_preview" {
        return match design_preview(request) {
            Ok(f) => {
                let png = studio_video::sources::encode_png(&f);
                // Words in Chinese, Japanese or Korean on a machine with no font for them stay
                // blank: the editor says so.
                let no_cjk_font = typed_words(request).any(studio_video::fonts::lacks_cjk);
                serde_json::json!({"ok": true, "width": f.width, "height": f.height,
                    "no_cjk_font": no_cjk_font,
                    "png": format!("data:image/png;base64,{}", media::base64(&png))})
            }
            Err(e) => serde_json::json!({"ok": false, "error": e}),
        };
    }
    // Project presses (save, open, new, launch) swap the whole set-up, so they run outside the lock.
    if request["op"] == "press" {
        if let Some(r) = request["id"]
            .as_str()
            .and_then(|id| projects::press(state, id, &request["arg"]))
        {
            let mut answer = handle(state, &serde_json::json!({"op": "state"}));
            if let Err(e) = r {
                answer["ok"] = serde_json::json!(false);
                answer["error"] = serde_json::json!(e);
            }
            return answer;
        }
    }
    // The first start of the engine opens the project chosen for launch (the last one by default).
    if !state.launched.swap(true, Ordering::SeqCst)
        && state.running.lock().is_ok_and(|g| g.is_none())
        && request["op"] != "stop"
    {
        let mut opened = false;
        if let Some((id, saved)) = projects::launch_choice(state) {
            opened = projects::restart_with(state, Some(&saved)).is_ok();
            if opened && id != "last-session" {
                state.set_current(Some((
                    id,
                    saved["name"].as_str().unwrap_or("My show").to_string(),
                )));
            }
        }
        // Nothing to open: a blank studio (one empty scene, no channels), never a made-up rig.
        if !opened && !state.config.starter_rig {
            let _ = projects::restart_with(state, None);
        }
    }
    // Reading a video to add takes seconds when it is large: done before the lock every picture,
    // every buffer of sound and every other request waits for.
    let probed = (request["op"] == "press" && request["id"] == "media_import")
        .then(|| Rig::probe_media(Some(&request["arg"])));
    let asked = Instant::now();
    let mut guard = state.running.lock().unwrap_or_else(|e| e.into_inner());
    let waited = asked.elapsed();
    if guard.is_none() {
        // Starting the engine opens the graphics adapter and the audio engine: say so in the log,
        // and turn a failure into an answer the window can show instead of a silent blank.
        let log = state.config.log.clone();
        log("studio: starting the engine");
        let t = Instant::now();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            start(
                &state.config,
                state.next_start.lock().unwrap().take(),
                state.entitlements.clone(),
            )
        })) {
            Ok(r) => {
                log(&format!("studio: engine started in {:?}", t.elapsed()));
                *guard = Some(r);
            }
            Err(p) => {
                let why = p
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| p.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "an unknown error".into());
                log(&format!("studio: the engine failed to start: {why}"));
                return serde_json::json!({"ok": false, "error": format!("Studio's engine could not start: {why}")});
            }
        }
    }
    let running = guard.as_mut().expect("the engine is running");
    // The one place recording and going live are decided: every press, from the page, the phone
    // remote or the host, passes here. A refusal is an answer like any other
    // (`code: paid_feature`); stopping is never refused.
    if request["op"] == "press" {
        if let Some(id) = request["id"].as_str() {
            let recording = running.rig.lock().is_ok_and(|r| r.recording_started());
            // A key is the control it is bound to (the map takes any control, and is a file).
            let bound = (id == "key")
                .then(|| running.surface.key_press(&request["arg"]))
                .flatten();
            let (id, arg) = match &bound {
                Some((press, arg)) => (press.as_str(), arg),
                None => (id, &request["arg"]),
            };
            if let Some(no) = state.entitlements.refuse(id, arg, recording) {
                return no;
            }
        }
    }
    // The one option that is gated: where the monitor's sound goes (see `entitlement::gate`).
    if request["op"] == "set_option" && request["id"] == "monitor_output" {
        if let Some(no) = state
            .entitlements
            .refuse("monitor_output", &request["value"], false)
        {
            return no;
        }
    }
    if probed.is_some() {
        if let Ok(mut rig) = running.rig.lock() {
            rig.probed = probed;
        }
    }
    let now = running.start.elapsed().as_micros() as u64;
    let began = Instant::now();
    let answer = dispatch(&mut running.surface, now, request);
    // A press that is slow is either waiting for the tick that holds the lock or doing slow work
    // itself: say which (the numbers show in the log of a slow machine).
    let (took, op) = (began.elapsed(), request["op"].as_str().unwrap_or("?"));
    let mut answer = answer;
    if let Some(items) = answer["state"]["items"].as_array_mut() {
        items.push(projects::item(state));
        items.push(state.entitlements.item());
    }
    if waited + took > Duration::from_millis(100) {
        let ph = guard.as_ref().map_or([0; 4], |r| {
            std::array::from_fn(|i| r.outputs.phase_us[i].load(Ordering::Relaxed) / 1000)
        });
        (state.config.log)(&format!(
            "RECDIAG studio: slow '{op}' (id {}): waited {waited:?} for the lock, ran {took:?}; last tick: begin {} ms, render {} ms (no lock), finish_tick {} ms, locked part after the render {} ms",
            request["id"].as_str().unwrap_or("-"),
            ph[0], ph[1], ph[2], ph[3]
        ));
    }
    answer
}

impl StudioState {
    /// For the phone remote: answer only if Studio is already open.
    pub fn handle_if_running(&self, request: &Value) -> Value {
        if self.running.lock().unwrap().is_none() {
            return serde_json::json!({"ok": false, "error": "Studio isn't open on the computer. Open it from the SnapEye tray menu."});
        }
        handle(self, request)
    }
}

#[cfg(test)]
mod tests {
    /// Tests that record, encode or run ffmpeg take turns, so timing checks measure the engine and
    /// not the other tests running beside them.
    static HEAVY: Mutex<()> = Mutex::new(());
    pub(crate) fn heavy() -> std::sync::MutexGuard<'static, ()> {
        HEAVY.lock().unwrap_or_else(|e| e.into_inner())
    }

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
        assert_eq!(r["state"]["preview"]["program"], "closeup");
        let r = handle(&s, &json!({"op": "press", "id": "auto"}));
        assert_eq!(r["state"]["preview"]["auto"]["on"], true);
        assert_eq!(
            handle(&s, &json!({"op": "press", "id": "nope"}))["ok"],
            false
        );
    }

    #[test]
    fn the_autopilot_and_slides_answer_the_protocol_and_refuse_to_listen_without_a_model() {
        let s = StudioState::default();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "follow_load", "arg": {"mode": "songs", "slides": [
                {"id": "a", "group": "Verse 1", "lines": ["Twinkle twinkle how I wonder what you are"]},
                {"id": "b", "group": "Chorus", "lines": ["My chains are gone I have been set free"]}
            ]}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let item = |r: &Value| {
            r["state"]["items"]
                .as_array()
                .and_then(|a| a.iter().find(|i| i["kind"] == "follow").cloned())
                .expect("the follow item")
        };
        assert_eq!(item(&r)["loaded"], true);
        let r = handle(&s, &json!({"op": "press", "id": "slides_next"}));
        assert_eq!(item(&r)["shown"], 0);
        // Without a speech model installed, arming is refused with the reason, and nothing listens.
        let r = handle(&s, &json!({"op": "press", "id": "follow_arm", "arg": true}));
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("speech model"), "{r}");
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
    fn the_editor_sees_shots_and_how_long_each_title_was_up() {
        use studio_core::edit::{EditList, TitleEvent};
        let ev = |at: u64, template: &str, shown: bool| TitleEvent {
            at,
            template: template.into(),
            values: [("name".to_string(), "Ana".to_string())].into(),
            shown,
        };
        let mut e = EditList::new(studio_core::time::Fps::F30);
        e.record_title(ev(2_000_000, "lower", true));
        e.record_title(ev(5_000_000, "lower", false));
        e.record_title(ev(6_000_000, "lower", true));
        e.record_title(ev(7_000_000, "big", true));
        e.record_title(ev(8_000_000, "", false));
        let item = edit_item(&e);
        let t = item["titles"].as_array().unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(
            (t[0]["at"].clone(), t[0]["until"].clone()),
            (2000.into(), 5000.into())
        );
        assert_eq!(
            (t[1]["at"].clone(), t[1]["until"].clone()),
            (6000.into(), 8000.into())
        );
        assert_eq!(
            t[2]["until"], 8000,
            "hiding with no name takes every title down"
        );
        assert_eq!(t[0]["values"]["name"], "Ana");
        let mut open = EditList::new(studio_core::time::Fps::F30);
        open.record_title(ev(1_000_000, "lower", true));
        assert!(edit_item(&open)["titles"][0]["until"].is_null(), "still up");
    }

    #[test]
    fn channels_and_inputs_are_edited_through_the_host_and_a_demo_channel_moves_its_meter() {
        let _turn = heavy();
        let monitor_blocks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let m2 = monitor_blocks.clone();
        let loud = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let l2 = loud.clone();
        let s = StudioState::new(HostConfig {
            on_monitor: Some(Arc::new(move |l, _| {
                if l.iter().any(|v| v.abs() > 0.01) {
                    l2.store(true, Ordering::SeqCst);
                }
                m2.fetch_add(1, Ordering::SeqCst);
            })),
            ..HostConfig::default()
        });
        let channels = |st: &Value| -> Vec<Value> {
            st["state"]["items"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|i| i["kind"] == "channel")
                .collect()
        };
        let st = handle(&s, &json!({"op": "state"}));
        assert!(
            channels(&st)
                .iter()
                .any(|c| c["id"] == "mic1" && c["device_state"] == "unassigned"),
            "{st}"
        );
        let r = handle(
            &s,
            &json!({"op": "press", "id": "input_devices", "arg": {"devices": [{"id": "usb", "name": "Interface", "channels": 8}]}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "channel_add", "arg": {"id": "sample", "name": "Sample voice", "demo": "voice"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "channel_add", "arg": {"id": "gtr", "name": "Guitar", "input": {"device": "usb", "channels": [3]}}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let r = handle(
            &s,
            &json!({"op": "set_option", "id": "monitor:sample", "value": true}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let mut moved = false;
        for _ in 0..600 {
            std::thread::sleep(Duration::from_millis(50));
            let st = handle(&s, &json!({"op": "state"}));
            if channels(&st)
                .iter()
                .any(|c| c["id"] == "sample" && c["peak_db"].as_f64().unwrap_or(-100.0) > -40.0)
                && loud.load(Ordering::SeqCst)
            {
                moved = true;
                break;
            }
        }
        assert!(
            moved,
            "the demo voice moved its meter and reached the monitor output"
        );
        let st = handle(&s, &json!({"op": "state"}));
        let g = channels(&st)
            .into_iter()
            .find(|c| c["id"] == "gtr")
            .unwrap();
        assert_eq!(g["device_state"], "ok");
        assert_eq!(g["input"]["channels"], json!([3]));
        // the interface goes away
        handle(
            &s,
            &json!({"op": "press", "id": "input_devices", "arg": {"devices": []}}),
        );
        let st = handle(&s, &json!({"op": "state"}));
        assert_eq!(
            channels(&st)
                .into_iter()
                .find(|c| c["id"] == "gtr")
                .unwrap()["device_state"],
            "missing"
        );
        // the clean-up's panel has the new channel too
        assert!(st["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "cleanup" && i["channel"] == "gtr"));
        s.stop();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_a_mac_the_plug_in_catalogue_is_the_installed_audio_units() {
        let _turn = heavy();
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        let items = st["state"]["items"].as_array().unwrap();
        let cat = items
            .iter()
            .find(|i| i["kind"] == "plugin_catalog")
            .unwrap();
        let plugins = cat["plugins"].as_array().unwrap();
        assert!(!plugins.is_empty(), "every Mac has Apple's effect units");
        let pick = plugins
            .iter()
            .find(|p| p["name"].as_str().is_some_and(|n| n.contains("Limiter")))
            .unwrap_or(&plugins[0])["id"]
            .as_str()
            .unwrap()
            .to_string();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "plugin_add", "arg": {"channel": "mic1", "plugin": pick}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let slots = |r: &Value| -> Vec<Value> {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["id"] == "mic1" && i["kind"] == "channel")
                .unwrap()["slots"]
                .as_array()
                .unwrap()
                .clone()
        };
        assert_eq!(slots(&r).len(), 2);
        let r = handle(
            &s,
            &json!({"op": "press", "id": "plugin_bypass", "arg": {"channel": "mic1", "slot": 1}}),
        );
        assert_eq!(slots(&r)[1]["bypass"], true);
        let r = handle(
            &s,
            &json!({"op": "press", "id": "plugin_remove", "arg": {"channel": "mic1", "slot": 1}}),
        );
        assert_eq!(slots(&r).len(), 1);
        s.stop();
    }

    #[test]
    fn a_host_with_nothing_to_play_the_monitor_offers_no_monitor_switch() {
        let _turn = heavy();
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        let options = st["state"]["options"].as_array().unwrap();
        assert!(options
            .iter()
            .all(|o| !o["id"].as_str().unwrap_or("").starts_with("monitor")));
        let items = st["state"]["items"].as_array().unwrap();
        assert!(items
            .iter()
            .filter(|i| i["kind"] == "channel")
            .all(|i| i.get("monitor").is_none()));
        assert!(items
            .iter()
            .all(|i| i["kind"] != "bus" || i["id"] != "monitor"));
        let r = handle(
            &s,
            &json!({"op": "set_option", "id": "monitor:mic1", "value": true}),
        );
        assert_eq!(r["ok"], false, "{r}");
        s.stop();
    }

    #[test]
    fn listening_in_the_monitor_never_reaches_the_program() {
        let _turn = heavy();
        // (energy, blocks) the program and the monitor have delivered so far
        type Tally = Arc<Mutex<(f64, u64)>>;
        let prog: Tally = Arc::default();
        let mon: Tally = Arc::default();
        let tally = |m: &Tally| -> AudioHook {
            let m = m.clone();
            Arc::new(move |l: &[f32], r: &[f32]| {
                let e: f64 = l.iter().chain(r).map(|v| f64::from(*v).powi(2)).sum();
                let mut g = m.lock().unwrap();
                g.0 += e;
                g.1 += 1;
            })
        };
        let s = StudioState::new(HostConfig {
            on_audio: Some(tally(&prog)),
            on_monitor: Some(tally(&mon)),
            ..HostConfig::default()
        });
        let ok = |r: Value| assert_eq!(r["ok"], true, "{r}");
        ok(handle(&s, &json!({"op": "state"})));
        ok(handle(
            &s,
            &json!({"op": "press", "id": "channel_add", "arg": {"id": "m", "name": "Music", "demo": "music"}}),
        ));
        // The sound each made over the next `blocks` blocks of audio. It counts blocks, not seconds:
        // a slow machine renders a picture for a second or more and the mixer waits with it.
        let over = |blocks: u64| -> (f64, f64) {
            let (p0, m0) = (*prog.lock().unwrap(), *mon.lock().unwrap());
            let started = Instant::now();
            while prog.lock().unwrap().1 < p0.1 + blocks || mon.lock().unwrap().1 < m0.1 + blocks {
                assert!(
                    started.elapsed() < Duration::from_secs(120),
                    "the mixer stopped delivering blocks"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            (prog.lock().unwrap().0 - p0.0, mon.lock().unwrap().0 - m0.0)
        };
        let (p, m) = over(40);
        assert!(
            p > 0.0 && m == 0.0,
            "the program plays, nothing is monitored: {p} {m}"
        );
        // hearing the program in the monitor
        ok(handle(
            &s,
            &json!({"op": "set_option", "id": "monitor_program", "value": true}),
        ));
        over(5); // the option takes effect between blocks
        let (p, m) = over(40);
        assert!(
            p > 0.0 && m > p * 0.3,
            "the monitor has the program too: {p} {m}"
        );
        ok(handle(
            &s,
            &json!({"op": "set_option", "id": "monitor_program", "value": false}),
        ));
        // listening to a channel that is muted on the program: heard in the monitor, still off the program
        ok(handle(&s, &json!({"op": "press", "id": "mute:m"})));
        ok(handle(&s, &json!({"op": "press", "id": "solo:m"})));
        over(10); // the ramps settle
        let (p, m) = over(40);
        assert!(m > 0.0, "the soloed channel is heard in the monitor: {m}");
        assert!(p < 1e-6, "and the program stays as it was, silent: {p}");
        // a solo is heard alone, even with the program switched on for the monitor
        ok(handle(
            &s,
            &json!({"op": "set_option", "id": "monitor_program", "value": true}),
        ));
        over(5);
        let (p, m) = over(40);
        assert!(p < 1e-6 && m > 0.0, "{p} {m}");
        // the channel list says what is soloed
        let st = handle(&s, &json!({"op": "state"}));
        assert!(st["state"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "solo:m" && c["active"] == true && c["disabled"] != true));
        s.stop();
    }

    #[test]
    fn a_host_with_no_monitor_disables_solo_and_refuses_it() {
        let _turn = heavy();
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        let solo = st["state"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "solo:mic1")
            .cloned()
            .unwrap();
        assert_eq!(solo["disabled"], true, "{solo}");
        let r = handle(&s, &json!({"op": "press", "id": "solo:mic1"}));
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("monitor"), "{r}");
        let r = handle(
            &s,
            &json!({"op": "set_option", "id": "monitor_program", "value": true}),
        );
        assert_eq!(r["ok"], false, "{r}");
        s.stop();
    }

    #[test]
    fn an_app_that_plays_the_monitor_reports_its_outputs_through_the_protocol() {
        let _turn = heavy();
        let s = StudioState::new(HostConfig {
            on_monitor: Some(Arc::new(|_, _| {})),
            ..HostConfig::default()
        });
        handle(&s, &json!({"op": "state"}));
        let r = handle(
            &s,
            &json!({"op": "press", "id": "output_devices", "arg": {"devices": [{"id": "hp", "name": "Headphones"}]}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let opt = r["state"]["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == "monitor_output")
            .cloned()
            .unwrap();
        assert_eq!(opt["choices"].as_array().unwrap().len(), 2);
        let r = handle(
            &s,
            &json!({"op": "set_option", "id": "monitor_output", "value": "hp"}),
        );
        assert_eq!(r["ok"], true, "{r}");
        s.stop();
    }

    #[test]
    fn choosing_the_monitors_output_needs_the_plan_but_the_default_never_does() {
        let _turn = heavy();
        let s = StudioState::new(HostConfig {
            on_monitor: Some(Arc::new(|_, _| {})),
            ..HostConfig::default()
        });
        handle(&s, &json!({"op": "state"}));
        handle(
            &s,
            &json!({"op": "press", "id": "output_devices", "arg": {"devices": [{"id": "cable", "name": "Virtual cable"}]}}),
        );
        let pick = |s: &StudioState, v: &str| {
            handle(
                s,
                &json!({"op": "set_option", "id": "monitor_output", "value": v}),
            )
        };
        // An app that has not spoken about the plan is not gated.
        assert_eq!(pick(&s, "cable")["ok"], true);
        // Free: a chosen output (a virtual cable is a microphone by another door) is refused, the default is not.
        s.set_entitlement(None);
        let r = pick(&s, "cable");
        assert!(r["code"] == "paid_feature" && r["feature"] == "live", "{r}");
        assert_eq!(
            pick(&s, "")["ok"],
            true,
            "back to the default is never refused"
        );
        // The app's own gate (the FFI refusal) gives the same answer.
        assert!(s.refuse_start("monitor_output", &json!("cable")).is_some());
        assert!(s.refuse_start("monitor_output", &json!("")).is_none());
        // Paid: allowed.
        s.set_entitlement(Some(entitlement::Grant {
            trial: false,
            expires_at: None,
            source: "test".into(),
        }));
        assert_eq!(pick(&s, "cable")["ok"], true);
        s.stop();
    }

    #[test]
    fn a_host_can_read_pictures_feed_the_mic_and_hook_the_tick() {
        let ticks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let t2 = ticks.clone();
        let audio_blocks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let a2 = audio_blocks.clone();
        let s = StudioState::new(HostConfig {
            on_tick: Some(Arc::new(move |_, _| {
                t2.fetch_add(1, Ordering::SeqCst);
            })),
            on_audio: Some(Arc::new(move |l, r| {
                assert_eq!(l.len(), r.len());
                a2.fetch_add(1, Ordering::SeqCst);
            })),
            ..HostConfig::default()
        });
        assert!(!s.feed_mic(&[0.0; 160], 16_000), "not running yet");
        assert!(s.program_frame().is_none());
        handle(&s, &json!({"op": "state"}));
        assert!(
            s.feed_mic(&[0.0; 160], 16_000),
            "ignored unless armed, but accepted"
        );
        // (A software renderer on a hosted runner takes the better part of a second per picture.)
        for _ in 0..500 {
            if ticks.load(Ordering::SeqCst) > 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(ticks.load(Ordering::SeqCst) > 2, "the tick hook ran");
        assert!(
            audio_blocks.load(Ordering::SeqCst) > 0,
            "the audio hook ran"
        );
        eprintln!("hooks test: ticks and audio ran");
        // Pictures exist only where there is a graphics adapter; when there is one they are RGBA.
        if let Some(f) = s.program_frame() {
            assert_eq!(f.rgba.len(), (f.width * f.height * 4) as usize);
        }
        eprintln!("hooks test: program picture read");
        s.stop();
        eprintln!("hooks test: engine stopped");
    }

    #[test]
    fn the_preview_picture_is_rendered_only_after_it_is_asked_for() {
        let s = StudioState::default();
        handle(&s, &json!({"op": "state"}));
        eprintln!("preview test: engine started");
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            s.preview_frame().is_none(),
            "nothing rendered before the first ask"
        );
        eprintln!("preview test: first ask made");
        let mut got = None;
        // The deadline is a minute, not ten seconds: on a hosted Windows runner the software renderer shares the machine with the
        // other engine tests running beside this one (the whole suite takes ten minutes there) and a picture can take that long.
        for _ in 0..600 {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(f) = s.preview_frame() {
                got = Some(f);
                break;
            }
        }
        eprintln!("preview test: waited, picture {}", got.is_some());
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            s.stop();
            return;
        }
        let f = got.expect("a preview picture arrives once it is asked for");
        assert_eq!(f.rgba.len(), (f.width * f.height * 4) as usize);
        s.stop();
        eprintln!("preview test: engine stopped");
    }

    /// Wait until the recording that was just started is running (its files take a moment to open).
    fn wait_recording(s: &StudioState) -> Duration {
        wait_recording_between(s).0
    }

    /// The same, with the two moments the recording's time zero lies between: the start of the
    /// last question that was answered "not recording yet" and the arrival of the first answer
    /// that said "recording". Time zero is taken by the tick thread, so nothing outside the
    /// engine sees the moment itself: a question asked after it waits for the rest of that tick
    /// and then for its own answer to be put together (0.1 s and more on a slow machine).
    fn wait_recording_between(s: &StudioState) -> (Duration, Instant, Instant) {
        let t = Instant::now();
        let mut earliest = t;
        for _ in 0..1500 {
            let asked = Instant::now();
            let r = handle(s, &json!({"op": "state"}));
            let answered = Instant::now();
            let phase = r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "recording")
                .cloned();
            if phase.as_ref().is_some_and(|i| i["phase"] == "recording") {
                let elapsed = phase.unwrap()["elapsed_us"].as_u64();
                assert!(elapsed.is_some(), "the recording says how long it is");
                // What the page shows as the running time cannot be more than the time since the
                // recording could have started.
                let shown = Duration::from_micros(elapsed.unwrap());
                assert!(
                    shown <= answered - earliest,
                    "the recording says it has run {shown:?}, but it was not running {:?} ago",
                    answered - earliest
                );
                return (t.elapsed(), earliest, answered);
            }
            earliest = asked;
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the recording never started");
    }

    /// Power of `x` at `hz` (Goertzel).
    fn goertzel(x: &[f32], hz: f32, rate: f32) -> f32 {
        let w = 2.0 * std::f32::consts::PI * hz / rate;
        let c = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for v in x {
            let s = v + c * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        (s1 * s1 + s2 * s2 - c * s1 * s2) / (x.len().max(1) as f32)
    }

    #[test]
    fn a_writer_that_fails_ends_the_recording_and_the_page_says_so() {
        let _turn = heavy();
        let dir = std::env::temp_dir().join(format!(
            "snapeye-host-failing-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let d2 = dir.clone();
        let s = Arc::new(StudioState::new(HostConfig {
            recordings: Arc::new(move || Ok(d2.clone())),
            ..HostConfig::default()
        }));
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let _ = studio_video::default_sinks(true);
        FAIL_WRITES_FROM.store(8, Ordering::SeqCst);
        let r = handle(&s, &json!({"op": "press", "id": "record"}));
        if r["ok"] == false {
            FAIL_WRITES_FROM.store(0, Ordering::SeqCst);
            assert!(r["error"].as_str().unwrap().contains("encoder"), "{r}");
            eprintln!("skipped: no H.264 encoder here");
            return;
        }
        wait_recording(&s);
        // The writer gives up on its eighth picture; the page must leave "recording" by itself.
        let mut phase = json!("recording");
        let mut status = String::new();
        for _ in 0..1500 {
            let r = handle(&s, &json!({"op": "state"}));
            let item = r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "recording")
                .cloned()
                .unwrap_or_default();
            phase = item["phase"].clone();
            status = r["state"]["status"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            if phase != json!("recording") && status.starts_with("Recording stopped") {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        FAIL_WRITES_FROM.store(0, Ordering::SeqCst);
        assert_ne!(phase, json!("recording"), "still recording: {status}");
        assert!(
            status.starts_with("Recording stopped: "),
            "the note says the recording stopped: {status}"
        );
        assert!(status.contains("gave up"), "and why: {status}");
        let m: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("iso.json")).unwrap()).unwrap();
        assert!(
            m["problems"].to_string().contains("recording stopped"),
            "the manifest keeps the reason: {m}"
        );
        // The state tells the app what was left, so it can say so and show where the files are.
        let r = handle(&s, &json!({"op": "state"}));
        let rec = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "recording")
            .cloned()
            .unwrap_or_default();
        assert!(
            rec["last"]["stopped"]
                .as_str()
                .is_some_and(|t| t.contains("gave up")),
            "the state says why it stopped: {rec}"
        );
        assert!(
            rec["last"]["folder"]
                .as_str()
                .is_some_and(|f| !f.is_empty()),
            "{rec}"
        );
        s.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_recording_carries_the_sound_that_was_fed_in() {
        a_recording_carries_the_sound(0);
    }

    /// The same, on the ticks of a runner with no graphics card (a second a picture): the recording
    /// opens, runs and stops through draws that each take a second.
    #[test]
    fn a_recording_through_ticks_of_a_second_carries_the_sound_that_was_fed_in() {
        a_recording_carries_the_sound(1000);
    }

    fn a_recording_carries_the_sound(stall_ms: u64) {
        let _turn = heavy();
        let tools = |n: &str| {
            std::process::Command::new(n)
                .arg("-version")
                .output()
                .is_ok()
        };
        if !tools("ffmpeg") || !tools("ffprobe") {
            // CI installs them and says so; anywhere else this is a quiet skip.
            assert!(
                std::env::var_os("STUDIO_REQUIRE_FFMPEG").is_none(),
                "ffmpeg and ffprobe are required here (STUDIO_REQUIRE_FFMPEG is set) but missing"
            );
            eprintln!("skipped: needs ffmpeg and ffprobe to read the files back");
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "snapeye-host-audio-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let d2 = dir.clone();
        let s = Arc::new(StudioState::new(HostConfig {
            recordings: Arc::new(move || Ok(d2.clone())),
            ..HostConfig::default()
        }));
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        // A 1 kHz tone into the first microphone, in real time, from before the recording starts.
        let stop = Arc::new(AtomicBool::new(false));
        let (s2, stop2) = (s.clone(), stop.clone());
        let feeder = std::thread::spawn(move || {
            let mut n: u64 = 0;
            let mut next = Instant::now();
            while !stop2.load(Ordering::SeqCst) {
                let block: Vec<f32> = (0..480)
                    .map(|i| {
                        (2.0 * std::f32::consts::PI * 1000.0 * (n + i) as f32 / 48_000.0).sin()
                            * 0.5
                    })
                    .collect();
                n += 480;
                // The shells hand sound over with the time it was captured (an untimed hand-over keeps only the
                // last quarter second, which a one-second tick would throw away three quarters of).
                if stall_ms > 0 {
                    s2.feed_audio_aged("mic1", &block, Some(10_000));
                } else {
                    s2.feed_audio("mic1", &block);
                }
                next += Duration::from_millis(10);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        std::thread::sleep(Duration::from_millis(300));
        s.stall_renders(stall_ms);
        // The engine prewarms the encoder probe on a thread when it starts; wait for it, as the
        // few seconds between opening Studio and pressing Record do for a person.
        let _ = studio_video::default_sinks(true);
        let press = Instant::now();
        let r = handle(&s, &json!({"op": "press", "id": "record"}));
        let pressed = press.elapsed();
        if r["ok"] == false {
            stop.store(true, Ordering::SeqCst);
            let _ = feeder.join();
            assert!(r["error"].as_str().unwrap().contains("encoder"), "{r}");
            eprintln!("skipped: {}", r["error"]);
            return;
        }
        // The press returns at once; the clock starts when the files are open.
        assert!(
            pressed < Duration::from_millis(250),
            "the Record press should return at once, took {pressed:?}"
        );
        // Time zero is taken by the tick thread when the files are open, somewhere between these
        // two moments (see `wait_recording_between`).
        let (started, zero_earliest, zero_latest) = wait_recording_between(&s);
        eprintln!("record: press returned in {pressed:?}, recording running {started:?} later");
        std::thread::sleep(Duration::from_millis(2000));
        // The Stop press takes its time as soon as it has the engine (it waits only for a tick
        // that is finishing), so the recording ends at this moment or a little after it.
        let stop_pressed = Instant::now();
        let shortest = (stop_pressed - zero_latest).as_secs_f32();
        let longest = (stop_pressed - zero_earliest).as_secs_f32();
        let r = handle(&s, &json!({"op": "press", "id": "record"}));
        stop.store(true, Ordering::SeqCst);
        let _ = feeder.join();
        assert_eq!(r["ok"], true, "{r}");
        let program = dir.join("program.mp4");
        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,duration",
                "-of",
                "csv=p=0",
            ])
            .arg(&program)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&probe.stdout).to_string();
        // Where each stream starts and how many packets it has, for a run that fails: a stream
        // that is longer than the recording is either written long or starts early, and these say which.
        let detail = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,start_time,duration,nb_frames:format=start_time,duration",
                "-of",
                "compact",
            ])
            .arg(&program)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        eprintln!("ffprobe detail: {}", detail.replace('\n', " | "));
        let dur = |kind: &str| -> Option<f32> {
            text.lines()
                .find(|l| l.starts_with(kind))
                .and_then(|l| l.split(',').nth(1))
                .and_then(|d| d.trim().parse().ok())
        };
        let (Some(a), Some(v)) = (dur("audio"), dur("video")) else {
            // The platform's file writer doesn't write sound yet: say so instead of passing.
            eprintln!("skipped: the program file has no audio track on this platform: {text}");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        // The sound and the picture end together, and both are as long as the recording the
        // manifest says it was.
        let length: f32 =
            serde_json::from_str::<Value>(&std::fs::read_to_string(dir.join("iso.json")).unwrap())
                .unwrap()["length_us"]
                .as_f64()
                .unwrap() as f32
                / 1e6;
        eprintln!(
            "A/V: audio {a} s, video {v} s, manifest {length} s, between the presses {shortest} s to {longest} s"
        );
        // File durations come in whole frames, so every tolerance gets one frame period on top.
        let frame = 1.0 / 30.0;
        assert!(
            (a - v).abs() <= 0.04 + frame,
            "audio {a} s and video {v} s should end together"
        );
        assert!(
            (v - length).abs() <= 0.05 + frame,
            "the video is as long as the manifest says ({length} s), got {v}"
        );
        // The recording is as long as the user saw it run. A stopwatch outside the engine cannot
        // see time zero, only the two moments it lies between, so the length is held to that
        // span: never shorter than from the first "recording" answer to the Stop press (a time
        // zero taken late, or a stop dated early, would be), and never longer than from the last
        // "not yet" question to the Stop press plus what a Stop may wait for a finishing tick (a
        // time zero taken when Record was pressed, some 0.3 s before the files are open, or a
        // stop handled late, would be).
        assert!(
            length >= shortest - 0.001,
            "the recording ran at least {shortest} s between the presses, manifest {length}"
        );
        assert!(
            length <= longest + 0.1,
            "the recording ran at most {longest} s between the presses, manifest {length}"
        );
        let pcm = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&program)
            .args(["-vn", "-f", "f32le", "-ac", "1", "-ar", "48000", "pipe:1"])
            .output()
            .unwrap();
        let samples: Vec<f32> = pcm
            .stdout
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        // Skip the first 0.3 s (start-up) and look at the middle second.
        assert!(
            samples.len() > 48_000 * 3 / 2,
            "at least 1.5 s of sound to look at"
        );
        // Where the tone sits in the file depends on how long start-up took on this machine, so
        // take the strongest second (in half-second steps) rather than a fixed one.
        let (mut tone, mut other) = (0.0f32, 0.0f32);
        let mut at = 0usize;
        while at + 48_000 <= samples.len() {
            let w = &samples[at..at + 48_000];
            let t = goertzel(w, 1000.0, 48_000.0);
            if t > tone {
                tone = t;
                other = goertzel(w, 2500.0, 48_000.0);
            }
            at += 24_000;
        }
        assert!(
            tone > other * 50.0 && tone > 0.01,
            "a 1 kHz tone: {tone} against {other}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_finished_recording_can_be_edited_and_exported() {
        use studio_core::edit::{EditEvent, EditList, Origin, TitleEvent};
        let project = starter_project();
        let scenes: Vec<String> = project.scenes.iter().map(|s| s.id.clone()).collect();
        assert!(scenes.len() >= 2);
        let mut list = EditList::new(studio_core::time::Fps::F30);
        let shot = |at: u64, scene: &str| EditEvent {
            at,
            scene: scene.into(),
            source: None,
            transition: studio_core::transition::Transition::Cut,
            origin: Origin::Manual,
        };
        list.events = vec![shot(0, &scenes[0]), shot(4_000_000, &scenes[1])];
        list.record_title(TitleEvent {
            at: 1_000_000,
            template: "lower".into(),
            values: [("name".to_string(), "Ana".to_string())].into(),
            shown: true,
        });
        list.record_title(TitleEvent {
            at: 3_000_000,
            template: "lower".into(),
            values: Default::default(),
            shown: false,
        });
        let shared: SharedEditor = Arc::new(Mutex::new(EditorPart::default()));
        let mut surface = EditorSurface(shared.clone());
        assert!(
            surface.state().items.is_empty(),
            "nothing before a recording"
        );
        assert!(surface.press(0, "edit:undo", None).is_err());
        shared
            .lock()
            .unwrap()
            .load(list, 10_000_000, &project, None);
        let item = |s: &EditorSurface| s.state().items[0].clone();
        let it = item(&surface);
        assert_eq!(it["editable"], true);
        assert_eq!(it["events"].as_array().unwrap().len(), 2);
        assert_eq!(it["events"][1]["at"], 4000);
        assert_eq!(it["titles"][0]["at"], 1000);
        assert_eq!(it["titles"][0]["until"], 3000);
        assert_eq!(it["canUndo"], false);
        // move the second cut to 5 s, then undo
        let arg = json!({"index": 1, "at": 5_000_000});
        surface.press(0, "edit:move_cut", Some(&arg)).unwrap();
        assert_eq!(item(&surface)["events"][1]["at"], 5000);
        assert_eq!(item(&surface)["canUndo"], true);
        surface.press(0, "edit:undo", None).unwrap();
        assert_eq!(item(&surface)["events"][1]["at"], 4000);
        // a refused edit says why and changes nothing
        let bad = json!({"index": 0, "at": 9_000_000});
        assert!(surface.press(0, "edit:move_cut", Some(&bad)).is_err());
        assert_eq!(item(&surface)["events"][1]["at"], 4000);
        // the title can be moved and removed
        let mv = json!({"index": 0, "start": 2_000_000});
        surface.press(0, "edit:move_title", Some(&mv)).unwrap();
        assert_eq!(item(&surface)["titles"][0]["at"], 2000);
        surface
            .press(0, "edit:delete_title", Some(&json!({"index": 0})))
            .unwrap();
        assert!(item(&surface)["titles"].as_array().unwrap().is_empty());
        // ripple delete: a second is cut out, the program is a second shorter, undo restores it
        let before = item(&surface)["duration"].as_u64().unwrap();
        surface
            .press(
                0,
                "edit:delete_range",
                Some(&json!({"from_us": 1_000_000, "to_us": 2_000_000})),
            )
            .unwrap();
        assert_eq!(item(&surface)["duration"].as_u64().unwrap(), before - 1000);
        assert_eq!(item(&surface)["removed"][0]["from"], 1000);
        assert_eq!(item(&surface)["removed"][0]["to"], 2000);
        assert!(surface
            .press(
                0,
                "edit:delete_range",
                Some(&json!({"from_us": 5_000_000, "to_us": 1_000_000}))
            )
            .is_err());
        surface.press(0, "edit:undo", None).unwrap();
        assert_eq!(item(&surface)["duration"].as_u64().unwrap(), before);
        assert!(item(&surface)["removed"].as_array().unwrap().is_empty());
        // export follows the edits, and an edit clears a stale export
        surface
            .press(0, "edit_export", Some(&json!("edl")))
            .unwrap();
        assert_eq!(item(&surface)["exported"]["format"], "edl");
        assert!(item(&surface)["exported"]["text"]
            .as_str()
            .unwrap()
            .contains("FCM"));
        surface.press(0, "edit:undo", None).unwrap();
        assert!(item(&surface)["exported"].is_null());
        assert!(surface
            .press(0, "edit_export", Some(&json!("zip")))
            .is_err());
    }

    #[test]
    fn a_shell_can_ask_for_full_size_pictures_and_the_shape_is_kept() {
        assert_eq!(
            view_size(1920, 1080),
            SIZE,
            "the page's small copy by default"
        );
        set_view_size(1920, 1080);
        assert_eq!(view_size(1920, 1080), (1920, 1080));
        assert_eq!(
            view_size(1280, 720),
            (1280, 720),
            "never larger than the picture"
        );
        set_view_size(1000, 1000);
        assert_eq!(view_size(1920, 1080), (1000, 562));
        set_view_size(0, 0);
        assert_eq!(view_size(1920, 1080), SIZE);
    }

    #[test]
    fn a_phone_asking_for_small_pictures_does_not_shrink_the_computers_view() {
        let window = (1920u64 << 32) | 1080;
        assert_eq!(view_bounds(window, Some(320)), (1920, 1080));
        assert_eq!(view_bounds(0, Some(320)), SIZE);
        assert_eq!(view_bounds(0, Some(1280)), (1280, 720));
        assert_eq!(view_bounds(window, None), (1920, 1080));
    }

    #[test]
    fn the_page_gets_the_program_picture_no_wider_than_it_asks() {
        let s = StudioState::default();
        let r = handle(&s, &json!({"op": "picture", "which": "program", "w": 800}));
        assert!(
            !s.running(),
            "asking for a picture does not start the engine"
        );
        assert_eq!(r["picture"], Value::Null);
        let frame = Frame {
            width: 64,
            height: 36,
            rgba: vec![128; 64 * 36 * 4],
        };
        let uri = jpeg_uri(frame, 32).expect("a picture");
        assert!(uri.starts_with("data:image/jpeg;base64,/9j/"), "{uri}");
    }

    #[test]
    fn the_engine_turn_is_33_ms_unless_60_was_chosen_and_never_runs_flat_out_to_catch_up() {
        assert_eq!(tick_period_for(None), Duration::from_millis(33));
        assert_eq!(
            tick_period_for(Some(30)),
            Duration::from_millis(33),
            "24 and 30 keep today's turn"
        );
        assert_eq!(tick_period_for(Some(24)), Duration::from_millis(33));
        assert_eq!(tick_period_for(Some(60)), Duration::from_micros(16_667));
        let t0 = Instant::now();
        let p = Duration::from_micros(16_667);
        // On time or a little late: the next turn is one period after the last was due.
        assert_eq!(next_tick(t0, t0, p), t0 + p);
        assert_eq!(next_tick(t0, t0 + p * 3, p), t0 + p);
        // Far behind (a turn that took ten periods): the missed turns are dropped, the next is one period from now, never in the past.
        let late = t0 + p * 10;
        assert_eq!(next_tick(t0, late, p), late + p);
        // Over many such turns the engine never has a debt to repay.
        let mut due = t0;
        let mut now = t0;
        for _ in 0..100 {
            now += p * 7;
            due = next_tick(due, now, p);
            assert!(due > now);
        }
    }

    #[test]
    fn the_canvas_override_is_parsed_and_made_even() {
        assert_eq!(parse_canvas("640x360"), Some((640, 360)));
        assert_eq!(parse_canvas(" 641X361 "), Some((640, 360)));
        assert_eq!(parse_canvas("640"), None);
        assert_eq!(parse_canvas("0x0"), None);
        assert_eq!(parse_canvas("99999x10"), None);
    }

    #[test]
    fn recording_through_the_host_is_made_at_the_canvas_size() {
        let _turn = heavy();
        let dir = std::env::temp_dir().join(format!(
            "snapeye-host-rec-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let d2 = dir.clone();
        let s = StudioState::new(HostConfig {
            recordings: Arc::new(move || Ok(d2.clone())),
            ..HostConfig::default()
        });
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let r = handle(&s, &json!({"op": "press", "id": "record"}));
        if r["ok"] == false {
            // No H.264 encoder installed here (CI images differ): the refusal must be in words.
            assert!(r["error"].as_str().unwrap().contains("encoder"), "{r}");
            eprintln!("skipped: {}", r["error"]);
            return;
        }
        wait_recording(&s);
        std::thread::sleep(Duration::from_millis(700));
        let r = handle(&s, &json!({"op": "press", "id": "record"}));
        assert_eq!(r["ok"], true, "{r}");
        let manifest: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("iso.json")).unwrap()).unwrap();
        assert_eq!(
            (
                manifest["canvas_width"].clone(),
                manifest["canvas_height"].clone()
            ),
            (1920.into(), 1080.into()),
            "the program is made at the project canvas size, not the page's preview size"
        );
        assert!(dir.join("edit-list.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Puts the writer back to the platform's own when a test is done, even when it fails.
    struct WebmGuard;
    impl Drop for WebmGuard {
        fn drop(&mut self) {
            FORCE_WEBM.store(false, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_recorded_show_can_be_edited_and_rerendered_through_the_host() {
        rerender_scenario(false);
    }

    #[test]
    fn a_show_recorded_as_webm_can_be_edited_and_rerendered_through_the_host() {
        if studio_video::gstmedia::GstSinks::webm().is_none() {
            assert!(
                std::env::var_os("STUDIO_REQUIRE_GST").is_none(),
                "STUDIO_REQUIRE_GST is set but this machine cannot write WebM"
            );
            eprintln!("SKIPPED: this machine cannot write WebM (set STUDIO_REQUIRE_GST to make this an error)");
            return;
        }
        rerender_scenario(true);
    }

    fn rerender_scenario(webm: bool) {
        let _turn = heavy();
        let _guard = WebmGuard;
        FORCE_WEBM.store(webm, Ordering::SeqCst);
        let ext = if webm { "webm" } else { "mp4" };
        let dir = std::env::temp_dir().join(format!(
            "snapeye-host-rerender-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let d2 = dir.clone();
        let s = StudioState::new(HostConfig {
            recordings: Arc::new(move || Ok(d2.clone())),
            ..HostConfig::default()
        });
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let r = handle(&s, &json!({"op": "press", "id": "record"}));
        if r["ok"] == false {
            assert!(r["error"].as_str().unwrap().contains("encoder"), "{r}");
            eprintln!("skipped: {}", r["error"]);
            return;
        }
        wait_recording(&s);
        std::thread::sleep(Duration::from_millis(1500));
        let r = handle(&s, &json!({"op": "press", "id": "record"}));
        assert_eq!(r["ok"], true, "{r}");
        let edit = |r: &Value| {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "edit")
                .unwrap()
                .clone()
        };
        {
            let manifest: Value =
                serde_json::from_str(&std::fs::read_to_string(dir.join("iso.json")).unwrap())
                    .unwrap();
            let files: Vec<&str> = manifest["sources"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|f| f["file"].as_str())
                .chain(manifest["program"].as_str())
                .collect();
            assert!(
                !files.is_empty() && files.iter().all(|f| f.ends_with(ext)),
                "files are .{ext}: {files:?}"
            );
            if webm {
                assert!(
                    manifest["notes"].to_string().contains("WebM"),
                    "the manifest says why: {}",
                    manifest["notes"]
                );
                assert!(
                    r.to_string().contains("WebM"),
                    "the Record note says it too: {r}"
                );
            }
        }
        let e0 = edit(&r);
        assert_eq!(e0["editable"], true);
        // Edit it: cut to another scene half a second in, and add a lower third.
        let first = e0["events"][0]["scene"].as_str().unwrap().to_string();
        let other = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "scene")
            .filter_map(|i| i["id"].as_str())
            .find(|id| *id != first)
            .unwrap()
            .to_string();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "edit:add_cut", "arg": {"at": 500_000, "scene": other}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "edit:add_title", "arg": {
                "template": "lower-third", "values": {"name": "Ana"}, "start": 100_000, "end": 900_000}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let e1 = edit(&r);
        assert_eq!(e1["events"].as_array().unwrap().len(), 2);
        assert_eq!(e1["titles"].as_array().unwrap().len(), 1);
        // Re-render it and wait for the new file.
        let r = handle(&s, &json!({"op": "press", "id": "rerender"}));
        assert_eq!(r["ok"], true, "{r}");
        let mut last = Value::Null;
        // (4 s of 1080p through a software renderer: minutes on a hosted Windows runner.)
        for _ in 0..1500 {
            std::thread::sleep(Duration::from_millis(200));
            last = edit(&handle(&s, &json!({"op": "state"})))["rerender"].clone();
            if last["state"] != "running" {
                break;
            }
        }
        assert_eq!(last["state"], "done", "{last}");
        assert_eq!(last["upToDate"], true);
        let path = std::path::PathBuf::from(last["path"].as_str().unwrap());
        assert!(path.exists() && std::fs::metadata(&path).unwrap().len() > 1000);
        assert_eq!(
            path.extension().and_then(|e| e.to_str()),
            Some(ext),
            "the edited cut keeps the writer's type"
        );
        // An edit after the render says the render is older than the cut.
        let r = handle(&s, &json!({"op": "press", "id": "edit:undo"}));
        assert_eq!(edit(&r)["rerender"]["upToDate"], false);
        // It opens as a recording at the canvas size.
        match studio_video::open_iso(&path, 1920, 1080, studio_core::time::Fps::F30) {
            Ok(mut reader) => {
                let f = reader.frame_at(300_000).expect("a picture at 0.3 s");
                assert_eq!((f.width, f.height), (1920, 1080));
            }
            Err(e) => eprintln!("not decoded here: {e}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pushed_camera_becomes_a_source_and_a_scene() {
        let s = StudioState::default();
        let pic = Frame {
            width: 4,
            height: 2,
            rgba: vec![200; 4 * 2 * 4],
        };
        assert_eq!(s.set_source_frame("phone1", &pic), None, "not running yet");
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let scenes = |r: &Value| -> Vec<String> {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|i| i["kind"] == "scene")
                .filter_map(|i| i["id"].as_str().map(String::from))
                .collect()
        };
        let before = scenes(&st).len();
        let add = json!({"op": "press", "id": "source_add",
            "arg": {"id": "phone1", "name": "Ana's phone", "kind": "external"}});
        let r = handle(&s, &add);
        assert_eq!(r["ok"], true, "{r}");
        assert!(scenes(&r).contains(&"phone1".to_string()));
        assert_eq!(scenes(&r).len(), before + 1);
        // The same id twice is refused in words.
        let r = handle(&s, &add);
        assert_eq!(r["ok"], false, "{r}");
        // Pictures reach it; an unknown id is told so.
        assert_eq!(s.set_source_frame("phone1", &pic), Some(true));
        assert_eq!(s.set_source_frame("nobody", &pic), Some(false));
        let bad = Frame {
            width: 4,
            height: 2,
            rgba: vec![0; 3],
        };
        assert_eq!(s.set_source_frame("phone1", &bad), Some(false));
        // It can go to preview, then program, and its picture comes out.
        let r = handle(&s, &json!({"op": "press", "id": "preview:phone1"}));
        assert_eq!(r["ok"], true, "{r}");
        let r = handle(&s, &json!({"op": "press", "id": "take"}));
        assert_eq!(r["ok"], true, "{r}");
        // While it is on air it can't be removed; after leaving it can.
        let rm = json!({"op": "press", "id": "source_remove", "arg": {"id": "phone1"}});
        let r = handle(&s, &rm);
        assert_eq!(r["ok"], false, "{r}");
        let other = scenes(&st)[0].clone();
        handle(
            &s,
            &json!({"op": "press", "id": format!("preview:{other}")}),
        );
        handle(&s, &json!({"op": "press", "id": "cut"}));
        // the cut put the old program in preview; move preview off the phone too
        let third = scenes(&st)[1].clone();
        handle(
            &s,
            &json!({"op": "press", "id": format!("preview:{third}")}),
        );
        let r = handle(&s, &rm);
        assert_eq!(r["ok"], true, "{r}");
        assert!(!scenes(&r).contains(&"phone1".to_string()));
        assert_eq!(s.set_source_frame("phone1", &pic), Some(false));
    }

    #[test]
    fn a_phone_can_be_paired_and_its_pictures_become_a_scene() {
        let _turn = heavy();
        use studio_core::time::Fps;
        use studio_io::rtcio::PhoneSender;
        use studio_video::delay::SegmentCodec;
        use studio_video::gstmedia::{GstSinks, H264SegmentCodec};
        use studio_video::sources::TestPattern;
        let s = StudioState::new(HostConfig {
            phone_bind: "127.0.0.1:0".into(),
            ..HostConfig::default()
        });
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let phone_item = |r: &Value| {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "phone")
                .unwrap()
                .clone()
        };
        assert_eq!(phone_item(&st)["state"], "idle");
        // Answering before there is an offer is refused in words.
        let r = handle(
            &s,
            &json!({"op": "press", "id": "phone_answer", "arg": {"code": "x"}}),
        );
        assert_eq!(r["ok"], false, "{r}");
        let r = handle(&s, &json!({"op": "press", "id": "phone_offer"}));
        assert_eq!(r["ok"], true, "{r}");
        let item = phone_item(&r);
        assert_eq!(item["state"], "waiting");
        let offer = item["offerCode"].as_str().unwrap().to_string();
        assert!(!offer.is_empty());
        let qr = item["qrSvg"].as_str().unwrap();
        assert!(
            qr.starts_with("<svg") && qr.contains("fill=\"#fff\""),
            "a QR picture of the code"
        );
        // A bad code is refused and the pairing stays open.
        let r = handle(
            &s,
            &json!({"op": "press", "id": "phone_answer", "arg": {"code": "nonsense"}}),
        );
        assert_eq!(r["ok"], false, "{r}");
        // The phone answers; the two connect.
        let (mut phone, answer) = PhoneSender::answer("127.0.0.1:0", &offer).unwrap();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "phone_answer", "arg": {"code": answer}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert!(phone.wait_connected(Duration::from_secs(15)));
        // Real H.264 from the phone (when this machine can encode and decode it).
        let ffmpeg = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok();
        let can = ffmpeg && GstSinks::new(false).is_some();
        if can {
            let sinks = GstSinks::new(false).unwrap();
            let mut codec = H264SegmentCodec::new(sinks.encoder().clone(), 25);
            let tp = TestPattern::new(320, 180, Fps::F25);
            let frames: Vec<_> = (0..12).map(|i| tp.frame_number(i)).collect();
            let data = codec.encode(&frames).unwrap();
            let stream = &data[12 + 8 * 12..];
            let mut got = false;
            for _ in 0..60 {
                phone
                    .send_video(stream, Duration::from_millis(480))
                    .unwrap();
                std::thread::sleep(Duration::from_millis(250));
                let r = handle(&s, &json!({"op": "state"}));
                let scene = r["state"]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|i| i["kind"] == "scene" && i["id"] == "phone");
                if scene && phone_item(&r)["pictureAgeMs"].is_number() {
                    got = true;
                    break;
                }
            }
            assert!(got, "the phone's picture became the phone scene");
            let r = handle(&s, &json!({"op": "state"}));
            let has_channel = |r: &Value| {
                r["state"]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|i| i["kind"] == "channel" && i["id"] == "phone")
            };
            assert!(has_channel(&r), "the phone has a mixer input");
        } else {
            eprintln!("not decoded here: needs ffmpeg and an H.264 encoder");
        }
        // Closing takes the source and scene away again.
        let r = handle(&s, &json!({"op": "press", "id": "phone_close"}));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(phone_item(&r)["state"], "idle");
        assert!(
            !r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["kind"] == "channel" && i["id"] == "phone"),
            "and the mixer input goes with it"
        );
        assert!(!r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "scene" && i["id"] == "phone"));
        phone.close();
    }

    #[test]
    fn a_media_file_goes_into_the_pool_plays_and_gets_a_scene() {
        let _turn = heavy();
        if !studio_video::clip::decoder_available() {
            assert!(
                std::env::var_os("STUDIO_REQUIRE_GST").is_none(),
                "STUDIO_REQUIRE_GST is set but this machine has no media decoder"
            );
            eprintln!("SKIPPED: no media decoder on this machine (set STUDIO_REQUIRE_GST to make this an error)");
            return;
        }
        let tools = |n: &str| {
            std::process::Command::new(n)
                .arg("-version")
                .output()
                .is_ok()
        };
        // ffmpeg only makes the test clip; the product reads it with its own media reader.
        if !tools("ffmpeg") {
            assert!(
                std::env::var_os("STUDIO_REQUIRE_FFMPEG").is_none(),
                "ffmpeg is required here to make the test clip but missing"
            );
            eprintln!("skipped: needs ffmpeg to make a test clip");
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "snapeye-host-media-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Test Intro.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=320x180:rate=25",
            ])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=2"])
            .args(["-c:v", "mpeg4", "-c:a", "aac", "-shortest", "-y"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(made.success(), "ffmpeg could not make the test clip");
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        let find = |r: &Value, kind: &str| -> Vec<Value> {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|i| i["kind"] == kind)
                .cloned()
                .collect()
        };
        assert!(find(&st, "clip").is_empty());
        // Not a media file, and no file at all, are refused in words.
        let txt = dir.join("notes.txt");
        std::fs::write(&txt, "hello").unwrap();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "media_import", "arg": {"path": txt}}),
        );
        assert_eq!(r["ok"], false);
        assert!(
            r["error"]
                .as_str()
                .unwrap()
                .contains("isn't a video or sound"),
            "{r}"
        );
        let r = handle(
            &s,
            &json!({"op": "press", "id": "media_import", "arg": {"path": "/no/such/file.mp4"}}),
        );
        assert!(r["error"].as_str().unwrap().contains("no file"), "{r}");
        // A real clip: probed by the host, in the pool as a clip the page can play.
        let r = handle(
            &s,
            &json!({"op": "press", "id": "media_import", "arg": {"path": file}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let clips = find(&r, "clip");
        assert_eq!(clips.len(), 1, "{r}");
        let c = &clips[0];
        let id = c["id"].as_str().unwrap().to_string();
        assert_eq!(c["name"], "Test Intro");
        assert_eq!(c["hasAudio"], true);
        assert_eq!(c["hasVideo"], true);
        assert_eq!(c["width"], 320);
        let dur = c["durationMs"].as_u64().unwrap();
        assert!((1_900..2_300).contains(&dur), "about 2 s, got {dur}");
        assert!(c["thumb"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg;base64,"));
        assert_eq!(c["state"], "idle");
        assert!(c["sceneId"].is_null(), "no scene until it is asked for");
        // The same file twice is refused; play and pause reach the clip.
        let again = handle(
            &s,
            &json!({"op": "press", "id": "media_import", "arg": {"path": file}}),
        );
        assert_eq!(
            again["ok"], false,
            "the same file twice is refused: {again}"
        );
        assert!(
            again["error"].as_str().unwrap().contains("already"),
            "{again}"
        );
        // The show holds a clip's clock while its first pictures are being made ready ("preparing"),
        // however long that takes on this machine: wait for it, then play.
        for _ in 0..2400 {
            let r = handle(&s, &json!({"op": "state"}));
            if find(&r, "clip")[0]["preparing"] != true {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let r = handle(&s, &json!({"op": "press", "id": "media_play", "arg": id}));
        assert_eq!(r["ok"], true, "{r}");
        // Playing starts once the pictures are coming (until then the clip says "preparing" and
        // its clock is held); how long that takes depends on the machine.
        let mut state = find(&r, "clip")[0]["state"].clone();
        for _ in 0..2400 {
            if state == "playing" {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            state = find(&handle(&s, &json!({"op": "state"})), "clip")[0]["state"].clone();
        }
        assert_eq!(state, "playing");
        let r = handle(&s, &json!({"op": "press", "id": "media_pause", "arg": id}));
        assert_eq!(find(&r, "clip")[0]["state"], "paused");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "media_seek", "arg": {"id": id, "ms": 1000}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(find(&r, "clip")[0]["positionMs"], 1000);
        // It plays for real: the picture and the sound follow the show's clock. Give it a scene,
        // take it, play it, and the program shows its pictures and its sound is in the mixer.
        let r = handle(&s, &json!({"op": "press", "id": "media_scene", "arg": id}));
        assert_eq!(r["ok"], true, "{r}");
        let scene0 = find(&r, "clip")[0]["sceneId"].as_str().unwrap().to_string();
        for _ in 0..200 {
            let r = handle(&s, &json!({"op": "state"}));
            if find(&r, "clip")[0]["preparing"] != true {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        handle(
            &s,
            &json!({"op": "press", "id": format!("preview:{scene0}")}),
        );
        handle(&s, &json!({"op": "press", "id": "cut"}));
        let r = handle(&s, &json!({"op": "press", "id": "media_play", "arg": id}));
        assert_eq!(r["ok"], true, "{r}");
        let mut first = None;
        let mut moved = false;
        let mut loud = false;
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(50));
            if let Some(f) = s.program_frame() {
                match &first {
                    None => first = Some(f.rgba.clone()),
                    Some(p) if *p != f.rgba => moved = true,
                    _ => {}
                }
            }
            let r = handle(&s, &json!({"op": "state"}));
            loud |= find(&r, "channel")
                .iter()
                .any(|c| c["id"] == id.as_str() && c["peak_db"].as_f64().unwrap_or(-100.0) > -50.0);
            if moved && loud {
                break;
            }
        }
        let diag = || {
            let r = handle(&s, &json!({"op": "state"}));
            format!(
                "clip item: {}; program: {}; the picture arrived: {}",
                find(&r, "clip")[0],
                r["state"]["preview"]["program"],
                first.is_some()
            )
        };
        assert!(
            moved,
            "the program's picture changes while the clip plays ({})",
            diag()
        );
        assert!(
            loud,
            "the clip's sound reaches its mixer input ({})",
            diag()
        );
        handle(&s, &json!({"op": "press", "id": "media_stop", "arg": id}));
        // It has a scene by now, so it cannot be removed while that is on air.
        let r = handle(&s, &json!({"op": "state"}));
        let scene = find(&r, "clip")[0]["sceneId"].as_str().unwrap().to_string();
        let others: Vec<String> = find(&r, "scene")
            .iter()
            .filter_map(|i| i["id"].as_str().map(String::from))
            .filter(|x| *x != scene)
            .collect();
        handle(
            &s,
            &json!({"op": "press", "id": format!("preview:{scene}")}),
        );
        handle(&s, &json!({"op": "press", "id": "cut"}));
        let r = handle(&s, &json!({"op": "press", "id": "media_remove", "arg": id}));
        assert_eq!(r["ok"], false, "on air: {r}");
        handle(
            &s,
            &json!({"op": "press", "id": format!("preview:{}", others[0])}),
        );
        handle(&s, &json!({"op": "press", "id": "cut"}));
        handle(
            &s,
            &json!({"op": "press", "id": format!("preview:{}", others[1])}),
        );
        assert!(
            s.clip_open(&id),
            "the clip's decoders hold the file before the removal"
        );
        // With no tick running at all (the tick thread stands still), the press itself must close
        // the decoders: a tick that came after it would hide a press that left them open.
        s.park_ticks();
        let r = handle(&s, &json!({"op": "press", "id": "media_remove", "arg": id}));
        assert_eq!(r["ok"], true, "{r}");
        assert!(find(&r, "clip").is_empty());
        // The decoders let go of the file at once (not at the next tick), so the app can delete
        // its copy right after. The engine itself never deletes a file: that is the app's.
        assert!(
            !s.clip_open(&id),
            "the decoders are released when the removal returns, with no tick having run"
        );
        s.unpark_ticks();
        assert!(std::path::Path::new(&file).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The four things a clip can do when it ends, each with a short generated clip: hold the last
    /// picture, go to black, go back to the scene before, go to the next cue.
    #[test]
    fn a_clip_does_what_it_was_told_when_it_ends() {
        let _turn = heavy();
        if !studio_video::clip::decoder_available() {
            assert!(
                std::env::var_os("STUDIO_REQUIRE_GST").is_none(),
                "STUDIO_REQUIRE_GST is set but this machine has no media decoder"
            );
            eprintln!("SKIPPED: no media decoder on this machine (set STUDIO_REQUIRE_GST to make this an error)");
            return;
        }
        let tools = |n: &str| {
            std::process::Command::new(n)
                .arg("-version")
                .output()
                .is_ok()
        };
        if !tools("ffmpeg") {
            assert!(
                std::env::var_os("STUDIO_REQUIRE_FFMPEG").is_none(),
                "ffmpeg is required here to make the test clip but missing"
            );
            eprintln!("skipped: needs ffmpeg to make a test clip");
            return;
        }
        let dir = std::env::temp_dir().join(format!("snapeye-host-ends-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Short.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=1:size=320x180:rate=25",
            ])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=1"])
            .args(["-c:v", "mpeg4", "-c:a", "aac", "-shortest", "-y"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(made.success(), "ffmpeg could not make the test clip");
        let brightness = |s: &StudioState| -> f64 {
            let f = s.program_frame().expect("a program picture");
            let px = f.rgba.as_chunks::<4>().0;
            px.iter()
                .map(|p| (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0)
                .sum::<f64>()
                / px.len() as f64
        };
        for ending in ["hold", "black", "previous", "next_cue"] {
            let s = StudioState::default();
            let st = handle(&s, &json!({"op": "state"}));
            if st["state"]["preview"]["video"].is_null() {
                eprintln!("skipped: no graphics adapter on this machine");
                return;
            }
            let press =
                |id: &str, arg: Value| handle(&s, &json!({"op": "press", "id": id, "arg": arg}));
            let item = |r: &Value| {
                r["state"]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|i| i["kind"] == "clip")
                    .cloned()
                    .unwrap()
            };
            let r = press("media_import", json!({"path": file}));
            assert_eq!(r["ok"], true, "{r}");
            let id = item(&r)["id"].as_str().unwrap().to_string();
            let r = press("media_scene", json!(id));
            let scene = item(&r)["sceneId"].as_str().unwrap().to_string();
            let r = press("media_set", json!({"id": id, "onEnd": ending}));
            assert_eq!(r["ok"], true, "{ending}: {r}");
            for _ in 0..200 {
                if item(&handle(&s, &json!({"op": "state"})))["preparing"] != true {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            // Close-up on air first, then the clip's scene over it.
            press("preview:closeup", Value::Null);
            press("cut", Value::Null);
            press(&format!("preview:{scene}"), Value::Null);
            press("cut", Value::Null);
            let r = press("media_play", json!(id));
            assert_eq!(r["ok"], true, "{ending}: {r}");
            let mut ended = false;
            for _ in 0..160 {
                std::thread::sleep(Duration::from_millis(50));
                let r = handle(&s, &json!({"op": "state"}));
                if item(&r)["state"] == "ended" || r["state"]["preview"]["program"] != json!(scene)
                {
                    ended = true;
                    break;
                }
            }
            assert!(ended, "{ending}: the clip never ended");
            std::thread::sleep(Duration::from_millis(400));
            let r = handle(&s, &json!({"op": "state"}));
            let program = r["state"]["preview"]["program"]
                .as_str()
                .unwrap()
                .to_string();
            match ending {
                "hold" => {
                    assert_eq!(program, scene, "hold stays on the clip's scene");
                    // The state says "ended" as soon as the show clock passes the end; a slow
                    // machine's tick (a software GPU takes over a second to render) has not drawn
                    // the clip's last picture yet. Wait, bounded, for the picture to be composed
                    // rather than for a fixed time...
                    let mut shown = false;
                    for _ in 0..300 {
                        if brightness(&s) > 20.0 {
                            shown = true;
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    assert!(
                        shown,
                        "hold: the clip's last picture never reached the program"
                    );
                    // ...and from then on the program holds it: never black, never changing.
                    let first = brightness(&s);
                    for _ in 0..30 {
                        std::thread::sleep(Duration::from_millis(50));
                        let b = brightness(&s);
                        assert!(
                            b > 20.0 && (first - b).abs() < 1.0,
                            "hold keeps the last picture ({first}, {b})"
                        );
                    }
                }
                "black" => {
                    assert_eq!(program, scene, "black stays on the clip's scene");
                    let mut dark = false;
                    for _ in 0..60 {
                        if brightness(&s) < 8.0 {
                            dark = true;
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    assert!(
                        dark,
                        "black blanks the picture within 3 s ({})",
                        brightness(&s)
                    );
                }
                "previous" => {
                    assert_eq!(program, "closeup", "previous goes back to the scene before")
                }
                _ => assert_eq!(program, "wide", "next_cue goes to the first cue's scene"),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_brand_mark_can_be_set_shown_and_removed_through_the_protocol() {
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        let marks = |r: &Value| -> Vec<Value> {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|i| i["kind"] == "bug")
                .cloned()
                .collect()
        };
        assert!(marks(&st).is_empty());
        // A wrong picture type, and a mark with no picture, are refused in words.
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_set", "arg": {"image": "/x/logo.gif"}}),
        );
        assert_eq!(r["ok"], false, "{r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_set", "arg": {"anchor": "top_left"}}),
        );
        assert_eq!(r["ok"], false, "{r}");
        // A real mark starts down; the page's changes reach it; an out-of-range change does not.
        let dir = std::env::temp_dir().join(format!("snapeye-bug-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let logo = dir.join("logo.png");
        std::fs::write(&logo, b"not really a picture").unwrap();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_set", "arg": {"image": logo, "anchor": "top_left", "size_pct": 15}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let m = &marks(&r)[0];
        assert_eq!(m["anchor"], "top_left");
        assert!(
            m["thumb"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,"),
            "the page gets the picture to draw"
        );
        assert_eq!(m["size_pct"], 15.0);
        assert_eq!(m["enabled"], false);
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_set", "arg": {"size_pct": 90}}),
        );
        assert_eq!(r["ok"], false, "{r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_set", "arg": {"mark": "bug", "outputs": {"recording": false}}}),
        );
        assert_eq!(marks(&r)[0]["outputs"]["recording"], false);
        assert_eq!(marks(&r)[0]["outputs"]["stream"], true);
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_enable", "arg": {"mark": "bug", "on": true}}),
        );
        assert_eq!(marks(&r)[0]["enabled"], true, "{r}");
        // "Only while live" waits for the live state, which the operator can set until Studio
        // streams by itself; a cue can put the mark up or down.
        let live = |r: &Value| {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "bug_settings")
                .map(|i| i["live"].clone())
        };
        let r = handle(
            &s,
            &json!({"op": "press", "id": "live", "arg": {"on": true}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(live(&r), Some(json!(true)));
        let r = handle(
            &s,
            &json!({"op": "press", "id": "live", "arg": {"on": false}}),
        );
        assert_eq!(live(&r), Some(json!(false)));
        let r = handle(
            &s,
            &json!({"op": "press", "id": "cue_bug", "arg": {"index": 0, "on": true}}),
        );
        assert_eq!(r["ok"], true, "a cue can put the mark up: {r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "cue_bug", "arg": {"index": 99, "on": true}}),
        );
        assert_eq!(r["ok"], false, "{r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_clear", "arg": {"mark": "bug"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert!(marks(&r).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_thumbnail_request_answers_without_starting_the_engine() {
        let s = StudioState::default();
        let r = handle(&s, &json!({"op": "thumbnail", "id": "cam1"}));
        assert_eq!(r["ok"], true, "{r}");
        assert!(
            r["thumbnail"].is_null(),
            "no picture before anyone watches: {r}"
        );
        assert!(
            s.running.lock().unwrap().is_none(),
            "asking for a picture does not start Studio"
        );
    }

    #[test]
    fn a_watched_scene_gets_a_thumbnail_the_page_can_fetch() {
        let _turn = heavy();
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let scene = st["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "scene")
            .and_then(|i| i["id"].as_str())
            .unwrap()
            .to_string();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "thumbnails_watch", "arg": {"client": "test", "scenes": [scene], "max_w": 160, "fps": 10}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let mut uri = Value::Null;
        for _ in 0..150 {
            std::thread::sleep(Duration::from_millis(100));
            uri = handle(&s, &json!({"op": "thumbnail", "id": scene}))["thumbnail"].clone();
            if !uri.is_null() {
                break;
            }
        }
        assert!(
            uri.as_str()
                .is_some_and(|u| u.starts_with("data:image/png;base64,")),
            "a picture arrives for the watched scene: {uri}"
        );
        let item = handle(&s, &json!({"op": "state"}))["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "thumbnails")
            .cloned()
            .expect("the state lists what is watched");
        assert!(item["versions"][&scene].as_u64().unwrap_or(0) > 0, "{item}");
    }

    #[test]
    fn a_video_to_add_is_read_before_the_engine_is_locked() {
        let _turn = heavy();
        let s = StudioState::default();
        handle(&s, &json!({"op": "state"}));
        let file = std::env::temp_dir().join(format!("snapeye-probe-{}.txt", std::process::id()));
        std::fs::write(&file, "not a video").unwrap();
        let import = json!({"op": "press", "id": "media_import", "arg": {"path": file}});
        // Something else (a picture, a buffer of sound) holds the engine: the file is read all the same.
        let held = s.running.lock().unwrap();
        let before = PROBED.load(Ordering::SeqCst);
        std::thread::scope(|t| {
            let answer = t.spawn(|| handle(&s, &import));
            let until = Instant::now() + Duration::from_secs(60);
            while PROBED.load(Ordering::SeqCst) == before && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            let read = PROBED.load(Ordering::SeqCst) - before;
            drop(held);
            let answer = answer.join().unwrap();
            assert_eq!(read, 1, "read while the engine was held");
            assert_eq!(PROBED.load(Ordering::SeqCst) - before, 1, "and only once");
            assert_eq!(answer["ok"], false, "{answer}");
            assert_ne!(answer["error"], "", "refused in words as ever");
        });
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_press_does_not_wait_for_a_slow_tick() {
        let _turn = heavy();
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        {
            let g = s.running.lock().unwrap();
            let rig = g.as_ref().unwrap().rig.clone();
            drop(g);
            let mut rig = rig.lock().unwrap();
            // Drawing the picture takes four seconds, with no lock held: a press that waited for it
            // could not answer in under two, however loaded the machine.
            rig.video
                .as_mut()
                .unwrap()
                .set_render_delay_for_tests(Some(Duration::from_millis(4000)));
        }
        // Every tick now takes four seconds. A press must still answer quickly.
        std::thread::sleep(Duration::from_millis(300));
        let scenes: Vec<String> = st["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "scene")
            .filter_map(|i| i["id"].as_str().map(String::from))
            .collect();
        let mut worst = Duration::ZERO;
        for i in 0..12 {
            let t = Instant::now();
            let r = handle(
                &s,
                &json!({"op": "press", "id": format!("preview:{}", scenes[i % scenes.len()])}),
            );
            worst = worst.max(t.elapsed());
            assert_eq!(r["ok"], true, "{r}");
            std::thread::sleep(Duration::from_millis(70));
        }
        assert!(
            worst < Duration::from_millis(2000), // waiting for the 4 s render would take ~4 s; a loaded machine adds well under that
            "a press took {worst:?} while a tick was rendering"
        );
    }

    fn red_png() -> Vec<u8> {
        let h = "89504e470d0a1a0a0000000d4948445200000008000000080806000000c40fbe8b0000001249444154789c63f8cfc0f01f1f6618190a00c2d77f812f71e0010000000049454e44ae426082";
        (0..h.len() / 2)
            .map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }

    fn hex_png() -> Vec<u8> {
        let h = "89504E470D0A1A0A0000000D49484452000000010000000108060000001F15C4890000000A49444154789C63000100000500010D0A2DB40000000049454E44AE426082";
        (0..h.len() / 2)
            .map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn the_show_streams_to_a_destination_and_is_marked_live() {
        let _turn = heavy();
        use studio_io::rtmp_server::RtmpTestServer;
        if studio_io::encode::find_ffmpeg().is_none() {
            assert!(
                std::env::var_os("STUDIO_REQUIRE_FFMPEG").is_none(),
                "ffmpeg is required here"
            );
            eprintln!("skipped: no ffmpeg for the test encoder");
            return;
        }
        studio_io::secrets::use_memory_store_for_tests();
        let dir = std::env::temp_dir().join(format!("studio-host-stream-{}", std::process::id()));
        let s = StudioState::new(HostConfig {
            keys_file: Some(dir.join("keys.json")),
            ..HostConfig::default()
        });
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let item = |r: &Value| {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "stream")
                .unwrap()
                .clone()
        };
        let bug_live = |r: &Value| {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "bug_settings")
                .map_or(Value::Null, |i| i["live"].clone())
        };
        // A mark that waits for the show to be live, so the state shows the live flag.
        let png = hex_png();
        let logo = dir.join("mark.png");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&logo, png).unwrap();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_set", "arg": {"image": logo.display().to_string(), "only_while_live": true}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(bug_live(&r), json!(false));
        let server = RtmpTestServer::start().unwrap();
        // A refusal in words, with nothing saved.
        let r = handle(
            &s,
            &json!({"op": "press", "id": "stream_start", "arg": {"id": "nope"}}),
        );
        assert_eq!(r["ok"], false, "{r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "stream_dest_save", "arg": {
                "id": "yt", "name": "YouTube", "kind": "rtmp", "url": server.url("live2"),
                "key": "host-secret-key", "width": 640, "height": 360, "video_kbps": 1200}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let it = item(&r);
        assert_eq!(it["destinations"][0]["keySet"], true, "{it}");
        assert_eq!(it["destinations"][0]["state"], "idle");
        assert!(
            !r.to_string().contains("host-secret-key"),
            "the key is not in the state"
        );
        let r = handle(
            &s,
            &json!({"op": "press", "id": "stream_start", "arg": {"id": "yt"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let t = Instant::now();
        let mut live = false;
        while t.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(250));
            let r = handle(&s, &json!({"op": "state"}));
            live = item(&r)["destinations"][0]["state"] == "live";
            if live
                && server
                    .sessions()
                    .first()
                    .is_some_and(|x| x.video.len() > 20)
            {
                break;
            }
        }
        assert!(live, "the destination went live");
        let got = server.sessions()[0].clone();
        assert_eq!(got.key, "host-secret-key");
        assert_eq!(got.resolution(), Some((640, 360)));
        assert_eq!(got.audio_format(), Some((48000, 2)));
        // The show is marked live (marks that wait for it show).
        let r = handle(&s, &json!({"op": "state"}));
        assert_eq!(bug_live(&r), json!(true), "set_live while streaming");
        assert!(item(&r)["live"] == true);
        assert!(std::fs::read_to_string(dir.join("stream.json"))
            .unwrap()
            .contains("YouTube"));
        assert!(!std::fs::read_to_string(dir.join("stream.json"))
            .unwrap()
            .contains("host-secret-key"));
        let r = handle(&s, &json!({"op": "press", "id": "stream_stop"}));
        assert_eq!(r["ok"], true, "{r}");
        let r = handle(&s, &json!({"op": "state"}));
        assert_eq!(item(&r)["destinations"][0]["state"], "idle");
        let t = Instant::now();
        while bug_live(&handle(&s, &json!({"op": "state"}))) != json!(false) {
            assert!(
                t.elapsed() < Duration::from_secs(3),
                "live was never cleared"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_brand_mark_shows_on_the_outputs_it_is_switched_on_for() {
        let _turn = heavy();
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let dir = std::env::temp_dir().join(format!("snapeye-bugpix-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let logo = dir.join("red.svg");
        std::fs::write(
            &logo,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        let press =
            |id: &str, arg: Value| handle(&s, &json!({"op": "press", "id": id, "arg": arg}));
        let r = press(
            "bug_set",
            json!({"image": logo, "anchor": "bottom_right", "size_pct": 20,
            "margin_pct": 2, "opacity": 1, "fade_in_ms": 0, "fade_out_ms": 0}),
        );
        assert_eq!(r["ok"], true, "{r}");
        // The corner of the preview picture, where the mark sits.
        let red_corner = || -> bool {
            let Some(f) = s.program_frame() else {
                return false;
            };
            let (x, y) = (f.width as usize * 9 / 10, f.height as usize * 9 / 10);
            let i = (y * f.width as usize + x) * 4;
            f.rgba[i] > 200 && f.rgba[i + 1] < 60 && f.rgba[i + 2] < 60
        };
        // A press shows in the next picture finished after it: the picture in flight is dressed
        // when it comes back, with the newest state. So the judge is pictures, not seconds: a
        // starved runner's picture can take two seconds. The wall-clock bound only catches a hang.
        let settle = |want: bool| -> bool {
            let from = s.ticks_done();
            let started = Instant::now();
            loop {
                if red_corner() == want {
                    return true;
                }
                if s.ticks_done() >= from + 4 || started.elapsed() > Duration::from_secs(120) {
                    return red_corner() == want;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // The first picture is the event waited for (a starved runner took 5 s to make one: first
        // use of the GPU path and the fonts); the wall-clock bound only catches a hang.
        let first = Instant::now();
        while s.program_frame().is_none() && first.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(s.program_frame().is_some(), "the first picture arrives");
        assert!(settle(false), "no mark before it is put up");
        press("bug_enable", json!({"mark": "bug", "on": true}));
        assert!(settle(true), "the preview shows the mark once it is up");
        press(
            "bug_set",
            json!({"mark": "bug", "outputs": {"preview": false}}),
        );
        assert!(
            settle(false),
            "with the preview switched off the operator's picture has no mark"
        );
        press(
            "bug_set",
            json!({"mark": "bug", "outputs": {"preview": true}}),
        );
        assert!(
            settle(true),
            "and it comes back when the preview is switched on again"
        );
        press("bug_enable", json!({"mark": "bug", "on": false}));
        assert!(settle(false), "taking it down clears it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A picture from 1.5 s into an MP4 as RGB bytes (after the mark has faded in), via ffmpeg as an independent reader.
    fn first_picture(path: &str) -> Option<(usize, usize, Vec<u8>)> {
        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v",
                "-show_entries",
                "stream=width,height",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .output()
            .ok()?;
        let wh = String::from_utf8_lossy(&probe.stdout);
        let (w, h) = wh.trim().split_once(',')?;
        let (w, h): (usize, usize) = (w.parse().ok()?, h.parse().ok()?);
        let raw = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-ss", "1.5", "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .output()
            .ok()?
            .stdout;
        (raw.len() == w * h * 3).then_some((w, h, raw))
    }

    #[test]
    fn the_brand_mark_is_on_the_stream_only_when_its_stream_switch_is_on() {
        let _turn = heavy();
        use studio_io::rtmp_server::RtmpTestServer;
        if studio_io::encode::find_ffmpeg().is_none() {
            assert!(
                std::env::var_os("STUDIO_REQUIRE_FFMPEG").is_none(),
                "ffmpeg is required here"
            );
            eprintln!("skipped: no ffmpeg");
            return;
        }
        studio_io::secrets::use_memory_store_for_tests();
        let dir = std::env::temp_dir().join(format!("studio-host-mark-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = StudioState::new(HostConfig {
            keys_file: Some(dir.join("keys.json")),
            ..HostConfig::default()
        });
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        // A solid red mark in the top-left corner.
        let logo = dir.join("mark.png");
        std::fs::write(&logo, red_png()).unwrap();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_set", "arg": {"image": logo.display().to_string(),
                "anchor": "top_left", "size_pct": 20, "margin_pct": 2, "outputs": {"stream": true, "recording": false}}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_enable", "arg": {"mark": "bug", "on": true}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let server = RtmpTestServer::start().unwrap();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "stream_dest_save", "arg": {"id": "d", "name": "D", "kind": "rtmp",
                "url": server.url("live"), "key": "k", "width": 640, "height": 360, "video_kbps": 1500}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let run = |label: &str| -> (usize, usize, Vec<u8>) {
            let r = handle(
                &s,
                &json!({"op": "press", "id": "stream_start", "arg": {"id": "d"}}),
            );
            assert_eq!(r["ok"], true, "{label}: {r}");
            let t = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(250));
                let r = handle(&s, &json!({"op": "state"}));
                let d = r["state"]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|i| i["kind"] == "stream")
                    .unwrap()["destinations"][0]
                    .clone();
                if d["state"] == "live"
                    // enough of the show to look 1.5 s in, however slowly this machine renders
                    && server
                        .sessions()
                        .last()
                        .is_some_and(|x| x.video.len() > 20 && x.video.last().is_some_and(|v| v.0 >= 2500))
                {
                    break;
                }
                assert!(
                    t.elapsed() < Duration::from_secs(120),
                    "{label}: never reached 2.5 s of stream {d}"
                );
            }
            let r = handle(
                &s,
                &json!({"op": "press", "id": "stream_stop", "arg": {"id": "d"}}),
            );
            assert_eq!(r["ok"], true);
            let state = handle(&s, &json!({"op": "state"}));
            let path = state["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "stream")
                .unwrap()["destinations"][0]["backupPath"]
                .as_str()
                .map(str::to_owned);
            let _ = path;
            // the backup of the session just stopped is the newest file in the backup folder
            let mut files: Vec<_> = std::fs::read_dir(dir.join("Stream backups"))
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .collect();
            files.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
            first_picture(files.last().unwrap().to_str().unwrap()).expect("decoded the backup")
        };
        let red = |p: &(usize, usize, Vec<u8>), x: usize, y: usize| {
            let i = (y * p.0 + x) * 3;
            p.2[i] > 180 && p.2[i + 1] < 90 && p.2[i + 2] < 90
        };
        // switch on: the corner of the streamed picture is the mark, the far corner is not
        let on = run("mark on");
        assert!(
            red(&on, 30, 30),
            "the mark is in the streamed picture's corner"
        );
        assert!(!red(&on, on.0 - 30, on.1 - 30));
        // switch off for the stream: the same corner is the show again
        let r = handle(
            &s,
            &json!({"op": "press", "id": "bug_set", "arg": {"mark": "bug", "outputs": {"stream": false}}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        std::thread::sleep(Duration::from_millis(1100)); // a new backup file name
        let off = run("mark off");
        assert!(
            !red(&off, 30, 30),
            "no mark on the stream when its switch is off"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_destination_can_be_made_from_a_platform_preset() {
        studio_io::secrets::use_memory_store_for_tests();
        let s = StudioState::default();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "stream_dest_save", "arg": {"preset": "twitch", "key": "live_abc"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let it = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "stream")
            .unwrap()
            .clone();
        let d = &it["destinations"][0];
        assert_eq!(d["name"], "Twitch");
        assert_eq!(d["kind"], "rtmp");
        assert_eq!(
            d["url"],
            "rtmp://ingest.global-contribute.live-video.net/app"
        );
        assert_eq!(
            (d["width"].as_u64(), d["height"].as_u64()),
            (Some(1280), Some(720))
        );
        assert_eq!(d["keySet"], true);
        assert_eq!(d["health"], "idle");
        assert!(it["presets"].as_array().unwrap().len() >= 12);
        assert!(it["presets"][0]["where_to_find"]["pt-BR"].is_string());
        assert!(it["pasteAddress"]["zh-Hans"].is_string());
        // NDI is offered only where it can exist, and the state says which.
        assert_eq!(it["ndi"]["available"], studio_io::ndi::platform_supported());
        assert!(!r.to_string().contains("live_abc"));
        // a second one of the same service gets its own id
        let r = handle(
            &s,
            &json!({"op": "press", "id": "stream_dest_save", "arg": {"preset": "twitch"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let n = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "stream")
            .unwrap()["destinations"]
            .as_array()
            .unwrap()
            .len();
        assert_eq!(n, 2);
        // a region picks that server's address
        let r = handle(
            &s,
            &json!({"op": "press", "id": "stream_dest_save", "arg": {"preset": "mux", "region": "us-west"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let urls: Vec<String> = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "stream")
            .unwrap()["destinations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["url"].as_str().unwrap().to_owned())
            .collect();
        assert!(
            urls.contains(&"rtmps://us-west.live.mux.com/app".to_owned()),
            "{urls:?}"
        );
    }

    #[test]
    fn a_pasted_address_that_contains_the_key_is_split() {
        studio_io::secrets::use_memory_store_for_tests();
        let s = StudioState::default();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "stream_dest_save", "arg": {"preset": "youtube", "url": "rtmps://a.example.test:443/live2/abcd-1234-secret"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let it = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "stream")
            .unwrap()
            .clone();
        let d = &it["destinations"][0];
        assert_eq!(d["url"], "rtmps://a.example.test:443/live2");
        assert_eq!(d["keySet"], true, "the key was taken from the address");
        assert!(
            !r.to_string().contains("abcd-1234-secret"),
            "and never comes back"
        );
        // an explicit key wins and the address is left as typed
        let r = handle(
            &s,
            &json!({"op": "press", "id": "stream_dest_save", "arg": {"name": "Own", "kind": "rtmp", "url": "rtmp://b.example.test/live/app", "key": "k1"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let urls: Vec<String> = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "stream")
            .unwrap()["destinations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["url"].as_str().unwrap().to_owned())
            .collect();
        assert!(
            urls.contains(&"rtmp://b.example.test/live/app".to_owned()),
            "{urls:?}"
        );
    }

    #[test]
    fn a_guest_waits_in_the_green_room_is_brought_in_muted_and_removed() {
        use studio_io::rtcio::PhoneSender;
        studio_io::secrets::use_memory_store_for_tests();
        let s = StudioState::new(HostConfig {
            phone_bind: "127.0.0.1:0".into(),
            ..HostConfig::default()
        });
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let transport = |r: &Value| -> Vec<Value> {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "guests")
                .unwrap()["guests"]
                .as_array()
                .unwrap()
                .clone()
        };
        let engine = |r: &Value| -> Option<Value> {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "guest" && i["id"] == "guest1")
                .cloned()
        };
        assert!(transport(&st).is_empty());
        // an invite makes a link to wait on, and nothing in the show yet
        let r = handle(
            &s,
            &json!({"op": "press", "id": "guest_invite", "arg": {"name": "Ann"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let g = transport(&r)[0].clone();
        assert_eq!(
            (g["state"].as_str(), g["name"].as_str()),
            (Some("invited"), Some("Ann"))
        );
        assert!(engine(&r).is_none(), "not in the show yet");
        let offer = g["offerCode"].as_str().unwrap().to_owned();
        // the guest answers (a stand-in browser)
        let (mut phone, answer) = PhoneSender::answer("127.0.0.1:0", &offer).unwrap();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "guest_answer", "arg": {"id": "guest1", "code": "garbage"}}),
        );
        assert_eq!(r["ok"], false, "{r}");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "guest_answer", "arg": {"id": "guest1", "code": answer}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert!(phone.wait_connected(Duration::from_secs(15)));
        // once they are really there the engine's guest model has them, waiting in the green room
        let t = Instant::now();
        let mut found = None;
        while t.elapsed() < Duration::from_secs(20) {
            let _ = phone.send_audio(&[0xf8, 0xff, 0xfe, 1], Duration::from_millis(20));
            std::thread::sleep(Duration::from_millis(100));
            let r = handle(&s, &json!({"op": "state"}));
            if let Some(g) = engine(&r) {
                found = Some((g, r));
                break;
            }
        }
        let (g, r) = found.expect("the guest reached the engine");
        assert_eq!(
            (
                g["status"].as_str(),
                g["name"].as_str(),
                g["admitted"].as_bool()
            ),
            (Some("waiting"), Some("Ann"), Some(false))
        );
        assert!(r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "scene" && i["id"] == "guest1"));
        assert!(r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "channel" && i["id"] == "guest1"));
        // the engine's presses bring them in, mute and remove them
        let r = handle(
            &s,
            &json!({"op": "press", "id": "guest_admit", "arg": {"id": "guest1"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(engine(&r).unwrap()["status"], "ready");
        let r = handle(
            &s,
            &json!({"op": "press", "id": "guest_mute", "arg": {"id": "guest1", "on": true}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(engine(&r).unwrap()["muted"], true);
        let r = handle(
            &s,
            &json!({"op": "press", "id": "guest_remove", "arg": {"id": "guest1"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert!(engine(&r).is_none());
        // the engine's cue hangs the transport up
        let t = Instant::now();
        while !transport(&handle(&s, &json!({"op": "state"}))).is_empty() {
            assert!(
                t.elapsed() < Duration::from_secs(5),
                "the link was never hung up"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        phone.close();
    }

    #[test]
    fn opening_a_show_chooses_its_destinations_and_starts_nothing() {
        let _turn = heavy();
        use studio_io::rtmp_server::RtmpTestServer;
        if studio_io::encode::find_ffmpeg().is_none() {
            eprintln!("skipped: no ffmpeg for the test encoder");
            return;
        }
        studio_io::secrets::use_memory_store_for_tests();
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let server = RtmpTestServer::start().unwrap();
        for id in ["a", "b"] {
            let r = handle(
                &s,
                &json!({"op": "press", "id": "stream_dest_save", "arg": {"id": id, "name": id, "kind": "rtmp",
                    "url": server.url("live"), "key": format!("key-{id}"), "width": 320, "height": 180, "video_kbps": 500}}),
            );
            assert_eq!(r["ok"], true, "{r}");
        }
        let r = handle(
            &s,
            &json!({"op": "press", "id": "show_add", "arg": {"title": "Sunday", "destinations": ["b"]}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let show_id = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "show")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let press = |id: &str, arg: Value| {
            let r = handle(&s, &json!({"op": "press", "id": id, "arg": arg}));
            assert_eq!(r["ok"], true, "{id}: {r}");
        };
        let stream = || -> Value {
            handle(&s, &json!({"op": "state"}))["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "stream")
                .unwrap()
                .clone()
        };
        let dest = |id: &str, field: &str| -> Value {
            stream()["destinations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["id"] == id)
                .unwrap()[field]
                .clone()
        };
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !done() {
                assert!(
                    t.elapsed() < Duration::from_secs(40),
                    "waiting for {what}: {}",
                    stream()
                );
                std::thread::sleep(Duration::from_millis(100));
            }
        };

        // Opening the show chooses b and puts nothing on air.
        press("show_open", json!({"id": show_id}));
        wait("the choice", &|| dest("a", "selected") == false);
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(dest("a", "state"), "idle");
        assert_eq!(dest("b", "state"), "idle");
        assert_eq!(dest("b", "selected"), true);
        assert_eq!(stream()["selection"]["limited"], true);
        assert_eq!(stream()["selection"]["pending"], false);
        // The pre-flight sees what Go Live would do, with the host's facts.
        let preflight = || -> Value {
            handle(&s, &json!({"op": "state"}))["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "preflight")
                .cloned()
                .unwrap_or(Value::Null)
        };
        let passes = |id: &str| {
            preflight()["checks"]
                .as_array()
                .is_some_and(|c| c.iter().any(|c| c["id"] == id && c["status"] != "fail"))
        };
        wait("the pre-flight", &|| {
            passes("destinations") && passes("keys")
        });

        // Go Live starts exactly the show's destinations.
        press("stream_start", Value::Null);
        wait("b on air", &|| dest("b", "state") == "live");
        assert_eq!(dest("a", "state"), "idle");
        press("stream_stop", Value::Null);
        wait("off air", &|| dest("b", "state") == "idle");

        // Opening a show while something else is on air changes nothing on air.
        press("stream_start", json!({"id": "a"}));
        wait("a on air", &|| dest("a", "state") == "live");
        press("show_open", json!({"id": show_id}));
        wait("pending", &|| stream()["selection"]["pending"] == true);
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(dest("a", "state"), "live");
        assert_eq!(dest("b", "state"), "idle");

        // The choice can be widened again.
        press("stream_select", json!({}));
        wait("the choice is widened", &|| {
            stream()["selection"]["limited"] == false
        });
        press("stream_stop", Value::Null);
    }

    #[test]
    fn chat_from_a_channel_reaches_the_comments_feed() {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut sock in l.incoming().flatten() {
                let mut r = BufReader::new(sock.try_clone().unwrap());
                let mut line = String::new();
                while r.read_line(&mut line).unwrap_or(0) > 0 {
                    if line.starts_with("JOIN") {
                        break;
                    }
                    line.clear();
                }
                let _ = sock.write_all(b":x 001 u :hi\r\n:u!u@u.tmi.twitch.tv JOIN #chan\r\n@display-name=Zed;id=z1;tmi-sent-ts=1700000000000 :zed!zed@zed.tmi.twitch.tv PRIVMSG #chan :hello from chat\r\n");
                std::thread::sleep(Duration::from_secs(30));
            }
        });
        let s = StudioState::default();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "chat_connect_twitch", "arg": {"channel": "#chan", "server": format!("127.0.0.1:{port}")}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let t = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(200));
            let r = handle(&s, &json!({"op": "state"}));
            let c = r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "comment")
                .cloned();
            if let Some(c) = c {
                assert_eq!(
                    (
                        c["author"].as_str(),
                        c["text"].as_str(),
                        c["platform"].as_str()
                    ),
                    (Some("Zed"), Some("hello from chat"), Some("twitch"))
                );
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "no comment arrived");
        }
        handle(&s, &json!({"op": "press", "id": "chat_disconnect"}));
    }

    #[test]
    fn keys_press_controls_and_can_be_rebound() {
        let s = StudioState::default();
        let keys = |r: &Value| {
            r["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "keys")
                .unwrap()
                .clone()
        };
        let r = handle(&s, &json!({"op": "state"}));
        let k = keys(&r);
        assert!(k["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["chord"] == "Space" && b["press"] == "take"));
        let pv = r["state"]["preview"]["preview"].clone();
        let r = handle(
            &s,
            &json!({"op": "press", "id": "key", "arg": {"chord": "Space"}}),
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(
            r["state"]["preview"]["program"], pv,
            "Space took the preview to air"
        );
        // a key nothing is bound to does nothing and is not an error
        let r = handle(
            &s,
            &json!({"op": "press", "id": "key", "arg": {"chord": "F12"}}),
        );
        assert_eq!(r["ok"], true);
        // rebinding: two controls on one key is refused in words, a good map is kept
        let bad =
            json!({"bindings": [{"chord": "T", "press": "take"}, {"chord": "t", "press": "cut"}]});
        let r = handle(&s, &json!({"op": "press", "id": "keys_set", "arg": bad}));
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("bound twice"), "{r}");
        let good = json!({"bindings": [{"chord": "T", "press": "cut"}]});
        let r = handle(&s, &json!({"op": "press", "id": "keys_set", "arg": good}));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(keys(&r)["bindings"].as_array().unwrap().len(), 1);
        let r = handle(&s, &json!({"op": "press", "id": "keys_reset"}));
        assert!(keys(&r)["bindings"].as_array().unwrap().len() > 3);
        // a key whose control this engine does not offer is listed, not silently dead
        let none = json!({"bindings": [{"chord": "T", "press": "no_such_control"}]});
        let r = handle(&s, &json!({"op": "press", "id": "keys_set", "arg": none}));
        assert_eq!(keys(&r)["unknown"], json!(["no_such_control"]));
        let r = handle(
            &s,
            &json!({"op": "press", "id": "key", "arg": {"chord": "T"}}),
        );
        assert_eq!(r["ok"], false);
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
        s.stop(); // what the window's close does; Drop joins the tick thread
        assert!(!s.running());
        // and it starts again from scratch when Studio is reopened
        let r = handle(&s, &json!({"op": "state"}));
        assert_eq!(r["ok"], true);
    }
    #[test]
    fn a_state_answer_returns_with_and_without_a_grant_and_reports_the_plan() {
        let _h = heavy();
        // Run off-thread with a deadline: a lock taken twice would hang, not fail.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let s = StudioState::new(HostConfig::default());
            let item = |s: &StudioState| {
                let r = handle(s, &json!({"op": "state"}));
                r["state"]["items"]
                    .as_array()
                    .and_then(|a| a.iter().find(|i| i["kind"] == "entitlement"))
                    .cloned()
                    .unwrap_or(Value::Null)
            };
            let before = item(&s);
            s.set_entitlement(None);
            let free = item(&s);
            s.set_entitlement(Some(entitlement::Grant {
                trial: false,
                expires_at: None,
                source: "test".into(),
            }));
            let paid = item(&s);
            tx.send((before, free, paid)).ok();
        });
        let (before, free, paid) = rx
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("a state answer must return");
        assert_eq!(before["enforced"], false);
        assert_eq!(before["locked"], json!([]));
        assert_eq!(
            (free["plan"].clone(), free["enforced"].clone()),
            (json!("free"), json!(true))
        );
        assert_eq!(free["locked"], json!(["recording", "live"]));
        assert_eq!(
            (paid["plan"].clone(), paid["paid"].clone()),
            (json!("active"), json!(true))
        );
        assert_eq!(paid["locked"], json!([]));
    }
    #[test]
    fn recording_and_going_live_are_refused_without_the_plan_and_the_wire_cannot_grant_it() {
        let _h = heavy();
        let s = StudioState::new(HostConfig::default());
        let press = |s: &StudioState, id: &str, arg: Value| {
            handle(s, &json!({"op": "press", "id": id, "arg": arg}))
        };
        let paid = |r: &Value| r["code"] == "paid_feature";
        // An engine whose app has not spoken about the subscription is not gated at all.
        assert!(!paid(&press(&s, "stream_start", Value::Null)));
        assert!(!paid(&press(&s, "vcam_on", json!(true))));
        // The app speaks (no subscription): the free preview. Record and go live are refused
        // with the one sentence and the feature named.
        s.set_entitlement(None);
        let r = press(&s, "record", Value::Null);
        assert!(
            paid(&r) && r["feature"] == "recording" && r["plan"] == "free",
            "{r}"
        );
        assert_eq!(r["error"], entitlement::REASON);
        for (id, arg) in [
            ("stream_start", Value::Null),
            ("stream_ndi", json!({"on": true})),
            ("vcam_on", json!(true)),
            ("vmic_on", json!(true)),
            ("monitor_on", json!(true)),
            ("pres_output", json!({"id": "x", "on": true})),
        ] {
            let r = press(&s, id, arg);
            assert!(paid(&r) && r["feature"] == "live", "{id}: {r}");
        }
        // Everything else works: titles, overlays, scenes, more than one camera, slides.
        let cam = |n: &str| json!({"id": n, "name": n, "kind": {"type": "phone", "peer": n}});
        for (id, arg) in [
            ("take", Value::Null),
            ("overlay_add", json!({"name": "Lower third"})),
            ("source_add", cam("cam-a")),
            ("source_add", cam("cam-b")),
        ] {
            assert!(!paid(&press(&s, id, arg.clone())), "{id} is free");
        }
        // Turning things off is never refused.
        assert!(!paid(&press(&s, "stream_stop", Value::Null)));
        assert!(!paid(&press(&s, "vcam_on", json!(false))));
        // The state says what is locked and why.
        let st = handle(&s, &json!({"op": "state"}));
        let item = st["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "entitlement")
            .cloned()
            .expect("the state carries the entitlement item");
        assert_eq!(item["plan"], "free");
        assert_eq!(item["locked"], json!(["recording", "live"]));
        // Nothing on the wire grants a plan.
        for attempt in [
            json!({"op": "press", "id": "entitlement_set", "arg": {"plan": "active"}}),
            json!({"op": "set_option", "id": "entitlement", "value": "active"}),
            json!({"op": "press", "id": "plan", "arg": {"plan": "active"}}),
        ] {
            assert_eq!(handle(&s, &attempt)["ok"], false);
        }
        assert_eq!(s.plan(), entitlement::Plan::Free);
        // The host proves a subscription: the same presses are no longer refused for the plan.
        s.set_entitlement(Some(entitlement::Grant {
            trial: false,
            expires_at: None,
            source: "test".into(),
        }));
        assert_eq!(s.plan(), entitlement::Plan::Active);
        assert!(!paid(&press(&s, "stream_ndi", json!({"on": true}))));
        // It lapses: going live stops again; what was made stays and stopping still works.
        s.set_entitlement(Some(entitlement::Grant {
            trial: false,
            expires_at: Some(1),
            source: "test".into(),
        }));
        assert_eq!(s.plan(), entitlement::Plan::Expired);
        assert!(paid(&press(&s, "vcam_on", json!(true))));
        assert!(!paid(&press(&s, "stream_stop", Value::Null)));
        assert!(!paid(&press(&s, "overlay_add", json!({"name": "x"}))));
    }

    #[test]
    fn sound_captured_on_the_desktop_does_not_stay_late_after_a_stall() {
        // The desktop's own capture (Windows, Linux) while the mixer stands still for four seconds:
        // opening a big video, say.
        let (queues, clocks): (phone::PhoneAudio, InputClocks) = Default::default();
        let captured = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let feed = capture_feed(queues.clone(), clocks.clone(), captured.clone());
        let mut left = 0;
        for _ in 0..400 {
            left = feed("mic", &[0.5; 480]);
        }
        assert_eq!(captured.load(Ordering::SeqCst), 400 * 480, "all is counted");
        assert_eq!(left, sync::UNTIMED_MAX_FRAMES, "and only so much waits");
        // A recording starts: what waited is let go down to what a start may carry.
        let mut q = queues.lock().unwrap();
        let mut c = clocks.lock().unwrap();
        let (q, c) = (q.get_mut("mic").unwrap(), c.get_mut("mic").unwrap());
        let r = c.remeasure(q, 4_000_000, 0);
        assert_eq!(q.len(), sync::UNTIMED_START_FRAMES);
        assert_eq!(r.shed_ms, 150);
    }

    #[test]
    fn a_paired_phones_sound_does_not_stay_late_after_a_stall() {
        let _turn = heavy();
        use studio_io::phone_source::SourceSink;
        let s = StudioState::new(HostConfig::default());
        handle(&s, &json!({"op": "state"}));
        s.park_ticks(); // the mixer stands still while the phone (or a guest) goes on talking
        let (sink, queues, clocks) = {
            let g = s.running.lock().unwrap();
            let r = g.as_ref().unwrap();
            let mixer = r.rig.lock().unwrap().audio.clone().unwrap();
            let (q, c) = (r.input_audio.clone(), r.input_clocks.clone());
            (
                phone::HostSink::new(r.rig.clone(), r.start, q.clone(), c.clone(), mixer),
                q,
                c,
            )
        };
        for _ in 0..200 {
            sink.audio(phone::PHONE_SOURCE, &[0.5; 960 * 2]);
        }
        let mut all = queues.lock().unwrap();
        let q = all.get_mut(phone::PHONE_SOURCE).unwrap();
        assert_eq!(q.len(), sync::UNTIMED_MAX_FRAMES, "only so much waits");
        // A recording starts: what waited is let go down to what a start may carry.
        let mut clocks = clocks.lock().unwrap();
        let c = clocks.get_mut(phone::PHONE_SOURCE).unwrap();
        c.remeasure(q, 4_000_000, 0);
        assert_eq!(q.len(), sync::UNTIMED_START_FRAMES);
    }

    #[test]
    fn a_key_bound_to_a_paid_control_is_refused_like_the_control_itself() {
        let _h = heavy();
        let s = StudioState::new(HostConfig::default());
        let press =
            |id: &str, arg: Value| handle(&s, &json!({"op": "press", "id": id, "arg": arg}));
        s.set_entitlement(None);
        let r = press(
            "keys_set",
            json!({"bindings": [
                {"chord": "Ctrl+1", "press": "stream_start"},
                {"chord": "Ctrl+2", "press": "vcam_on"},
                {"chord": "Ctrl+3", "press": "vmic_on", "arg": true},
                {"chord": "Ctrl+4", "press": "stream_ndi", "arg": {"on": true}},
                {"chord": "Ctrl+5", "press": "pres_output", "arg": {"id": "x", "on": true}},
                {"chord": "Ctrl+6", "press": "record"},
                {"chord": "Ctrl+7", "press": "stream_stop"},
                {"chord": "Ctrl+8", "press": "vcam_on", "arg": false},
                {"chord": "Space", "press": "take"},
            ]}),
        );
        assert_eq!(r["ok"], true, "{r}");
        for n in 1..=5 {
            // Both ways a client may name the chord, and a spelling the map puts right itself.
            for arg in [
                json!({"chord": format!("Ctrl+{n}")}),
                json!(format!("control + {n}")),
            ] {
                let r = press("key", arg);
                assert!(
                    r["code"] == "paid_feature" && r["feature"] == "live",
                    "key {n}: {r}"
                );
            }
        }
        let r = press("key", json!({"chord": "Ctrl+6"}));
        assert!(
            r["code"] == "paid_feature" && r["feature"] == "recording",
            "{r}"
        );
        // Stopping, turning off, free controls and unbound keys are never refused for the plan.
        for chord in ["Ctrl+7", "Ctrl+8", "Space", "F9"] {
            let r = press("key", json!({"chord": chord}));
            assert_ne!(r["code"], "paid_feature", "{chord}: {r}");
        }
    }

    #[test]
    fn an_output_the_host_starts_itself_asks_the_same_gate() {
        // No engine needs to run: the host asks before it starts the output.
        let s = StudioState::new(HostConfig::default());
        let starts = [
            ("vcam_on", json!(true)),
            ("vmic_on", json!(true)),
            ("monitor_on", json!(true)),
            ("pres_output", json!({"on": true})),
        ];
        // Not gated until the host speaks.
        for (id, arg) in &starts {
            assert!(s.refuse_start(id, arg).is_none(), "{id}");
        }
        s.set_entitlement(None);
        for (id, arg) in &starts {
            let r = s.refuse_start(id, arg).expect(id);
            assert_eq!(
                (&r["code"], &r["feature"], &r["plan"]),
                (&json!("paid_feature"), &json!("live"), &json!("free")),
                "{id}"
            );
        }
        // Turning one off, or changing what a running display shows, is never refused.
        assert!(s.refuse_start("vmic_on", &json!(false)).is_none());
        assert!(s.refuse_start("monitor_on", &json!(false)).is_none());
        assert!(s
            .refuse_start("pres_output", &json!({"content": "stage"}))
            .is_none());
        // Expired: refused, and the plan says so (the paywall offers to renew).
        s.set_entitlement(Some(entitlement::Grant {
            trial: false,
            expires_at: Some(1),
            source: "test".into(),
        }));
        assert_eq!(
            s.refuse_start("monitor_on", &json!(true)).unwrap()["plan"],
            "expired"
        );
        // Active, in its grace, a trial and a lifetime purchase all start them.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        for (trial, end) in [
            (false, Some(now + 3_600)),
            (false, Some(now - 3_600)),
            (true, Some(now + 3_600)),
            (false, None),
        ] {
            s.set_entitlement(Some(entitlement::Grant {
                trial,
                expires_at: end,
                source: "test".into(),
            }));
            for (id, arg) in &starts {
                assert!(s.refuse_start(id, arg).is_none(), "{id} {trial} {end:?}");
            }
        }
    }
}

#[cfg(test)]
mod output_tests {
    use super::*;

    #[test]
    fn the_watchdog_steps_down_one_combination_at_a_time_and_stops_at_the_lightest() {
        assert_eq!(
            next_lower_output((3840, 2160), 60),
            Some(((3840, 2160), 30))
        );
        assert_eq!(
            next_lower_output((3840, 2160), 30),
            Some(((1920, 1080), 60))
        );
        assert_eq!(
            next_lower_output((1920, 1080), 60),
            Some(((1920, 1080), 30))
        );
        assert_eq!(next_lower_output((1920, 1080), 30), Some(((1280, 720), 30)));
        assert_eq!(next_lower_output((1280, 720), 30), Some(((960, 540), 30)));
        assert_eq!(next_lower_output((960, 540), 30), None);
        // a size that is not on the list still goes to something lighter
        assert_eq!(
            next_lower_output((2560, 1440), 30),
            Some(((1920, 1080), 30))
        );
    }

    #[test]
    fn the_first_picture_is_overdue_after_three_seconds() {
        assert!(!first_picture_overdue(Duration::from_millis(2900)));
        assert!(first_picture_overdue(Duration::from_millis(3100)));
    }
}

#[cfg(test)]
mod lite_preview_tests {
    use super::*;

    #[test]
    fn fit_view_hands_a_picture_of_the_right_size_back_without_a_copy() {
        let f = studio_video::Frame::solid(8, 4, [1, 2, 3, 255], 7);
        let p = f.rgba.as_ptr();
        let same = fit_view(f, 8, 4);
        assert_eq!(same.rgba.as_ptr(), p, "the same buffer, not a copy");
        let smaller = fit_view(same, 4, 2);
        assert_eq!((smaller.width, smaller.height), (4, 2));
    }

    #[test]
    fn full_preview_is_off_by_default_and_a_plain_switch() {
        assert!(!FULL_PREVIEW.load(Ordering::Relaxed));
        set_full_preview(true);
        assert!(FULL_PREVIEW.load(Ordering::Relaxed));
        set_full_preview(false);
        assert!(!FULL_PREVIEW.load(Ordering::Relaxed));
    }
}

/// A tick slower than this (two picture periods at 30 fps) is logged, at most once a second,
/// with where its time went. It was 250 ms, which hid every tick that merely halved the rate.
const SLOW_TICK_LOG_MS: u64 = 60;
