//! The long-running host: one [`ShowPilot`] with its slides, a recogniser that listens only while
//! autopilot is armed, and the audio clock that ties them together. The Studio engine owns one of
//! these behind a lock; the microphone thread calls [`PilotHost::feed`], the tick thread
//! [`PilotHost::tick`], and the protocol surface (see `surface.rs`) calls the rest.

use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;
use studio_follow::controller::AutopilotConfig;
use studio_follow::partial::PartialFeeder;
use studio_follow::{Micros, TimedWord};
use studio_slides::show::{Action, Event, Show};
use studio_speech::audio::to_16k_i16;
use studio_speech::vosk::{CaptionRecogniser, Heard, Model, Vosk};

use crate::installer::{self, Installer, Phase, Plan};
use crate::{text_slide_notes, Mode, ShowPilot};

/// Turns audio into timed words. One per armed session.
pub trait Listener: Send {
    /// Mono 16 kHz audio whose first sample is at show time `at`.
    fn accept(&mut self, at: Micros, pcm: &[i16]) -> Vec<TimedWord>;
    /// The presenter stopped: whatever is left.
    fn finish(&mut self) -> Vec<TimedWord>;
}

/// Makes a fresh [`Listener`] each time autopilot is armed (so nothing heard before carries over),
/// or says why it cannot (no speech model installed).
pub type Factory = Box<dyn Fn() -> Result<Box<dyn Listener>, String> + Send>;

/// Vosk, loaded at run time from a library and model the user installed; nothing is bundled.
pub struct VoskListener {
    rec: CaptionRecogniser,
    feeder: PartialFeeder,
}

impl Listener for VoskListener {
    fn accept(&mut self, at: Micros, pcm: &[i16]) -> Vec<TimedWord> {
        let h = self.rec.accept(at, pcm);
        self.words(h)
    }
    fn finish(&mut self) -> Vec<TimedWord> {
        let h = self.rec.finish();
        self.words(h)
    }
}

impl VoskListener {
    fn words(&mut self, heard: Vec<Heard>) -> Vec<TimedWord> {
        let mut out = vec![];
        for h in heard {
            match h {
                Heard::Partial { at, text } => out.extend(self.feeder.partial(at, &text)),
                Heard::Final { words } => {
                    let tw: Vec<TimedWord> = words.iter().map(TimedWord::from).collect();
                    out.extend(self.feeder.finished(&tw));
                }
            }
        }
        out
    }
}

/// A factory over a Vosk library and model folder (loaded once, a recogniser per arming).
pub fn vosk_factory(lib: &Path, model: &Path) -> Result<Factory, String> {
    let vosk = Vosk::load(lib).map_err(|e| e.to_string())?;
    let model: Arc<Model> = Arc::new(vosk.model(model).map_err(|e| e.to_string())?);
    // The library must outlive the model: keep it with the factory.
    let keep = Arc::new(vosk);
    Ok(Box::new(move || {
        let _ = &keep;
        let rec = CaptionRecogniser::new(model.clone(), 16_000).map_err(|e| e.to_string())?;
        Ok(Box::new(VoskListener {
            rec,
            feeder: PartialFeeder::new(),
        }) as Box<dyn Listener>)
    }))
}

/// What the operator loads: the slides to follow, as text.
#[derive(Clone, Debug, Deserialize)]
pub struct LoadSpec {
    pub mode: String,
    pub slides: Vec<SlideSpec>,
    /// The user's own reference text file, one passage a line (talks only).
    #[serde(default, alias = "bible")]
    pub reference: Option<String>,
    /// The stage shows a slide this many ms before the audience.
    #[serde(default)]
    pub lead_ms: u32,
    /// Notes for the teleprompter.
    #[serde(default)]
    pub script: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SlideSpec {
    pub id: String,
    #[serde(default)]
    pub group: String,
    pub lines: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

pub struct PilotHost {
    pilot: Option<ShowPilot>,
    mode: Mode,
    factory: Option<Factory>,
    /// Where an installed engine is (library, model), loaded on first arm.
    engine: Option<(std::path::PathBuf, std::path::PathBuf)>,
    install: Option<(Plan, std::path::PathBuf)>,
    pub installer: Installer,
    listener: Option<Box<dyn Listener>>,
    /// Words come from the host (Apple's on-device speech), not from audio this crate recognises.
    external: bool,
    partials: PartialFeeder,
    /// Show time of the next audio sample.
    audio_at: Micros,
    now: Micros,
    sensitivity: f32,
    pub error: String,
    pub heard_words: usize,
}

impl Default for PilotHost {
    fn default() -> Self {
        PilotHost {
            pilot: None,
            mode: Mode::Songs,
            factory: None,
            engine: None,
            install: None,
            installer: Installer::default(),
            listener: None,
            external: false,
            partials: PartialFeeder::new(),
            audio_at: 0,
            now: 0,
            sensitivity: 0.5,
            error: String::new(),
            heard_words: 0,
        }
    }
}

impl PilotHost {
    pub fn set_factory(&mut self, f: Factory) {
        self.factory = Some(f);
    }

    pub fn has_model(&self) -> bool {
        self.external || self.factory.is_some() || self.engine.is_some()
    }

    /// Words are supplied by the host through [`PilotHost::feed_words`] (iOS and the Mac App Store,
    /// where downloading and loading a recogniser is not allowed). Nothing is installed or listened
    /// to here; arming needs no model.
    pub fn set_external_speech(&mut self, on: bool) {
        if on != self.external {
            self.stop_listening();
            self.partials = PartialFeeder::new();
        }
        self.external = on;
    }

    pub fn external_speech(&self) -> bool {
        self.external
    }

    /// "external", "vosk" (an engine is ready) or "none".
    pub fn speech(&self) -> &'static str {
        if self.external {
            "external"
        } else if self.factory.is_some() || self.engine.is_some() {
            "vosk"
        } else {
            "none"
        }
    }

    /// Words recognised by the host. Times are on the show clock in microseconds. A word with
    /// `is_final == false` belongs to a partial hypothesis that is still changing.
    pub fn feed_words(&mut self, words: &[(TimedWord, bool)]) {
        if !self.external || !self.armed() {
            return;
        }
        let Some(end) = words.iter().map(|w| w.0.end_us).max() else {
            return;
        };
        let mut out: Vec<TimedWord> = vec![];
        let mut i = 0;
        while i < words.len() {
            let fin = words[i].1;
            let mut j = i;
            while j < words.len() && words[j].1 == fin {
                j += 1;
            }
            let group: Vec<TimedWord> = words[i..j].iter().map(|w| w.0.clone()).collect();
            if fin {
                out.extend(self.partials.finished(&group));
            } else {
                let text: Vec<&str> = group.iter().map(|w| w.text.as_str()).collect();
                let at = group.last().map(|w| w.end_us).unwrap_or(end);
                out.extend(self.partials.partial(at, &text.join(" ")));
            }
            i = j;
        }
        self.heard_words += out.len();
        self.now = self.now.max(end);
        if let Some(p) = &mut self.pilot {
            p.sync(end.saturating_sub(1));
            p.on_words(&out);
            p.sync(end);
        }
    }

    pub fn now(&self) -> Micros {
        self.now
    }

    /// Where the speech engine is installed and what to download when it is not. An engine already
    /// on disk is used at once.
    pub fn set_install(&mut self, plan: Plan, dir: std::path::PathBuf) {
        if let Some(e) = installer::installed(&dir, &plan) {
            self.engine = Some(e);
            self.installer.mark_ready();
        }
        self.install = Some((plan, dir));
    }

    pub fn can_install(&self) -> bool {
        self.install.is_some() && !self.external
    }

    /// Start downloading the speech engine (refused when there is nowhere to put it).
    pub fn start_install(&mut self) -> Result<(), String> {
        if self.external {
            return Err("The host recognises speech itself; nothing to install".into());
        }
        let (plan, dir) = self
            .install
            .clone()
            .ok_or("Installing the speech engine is not available on this platform")?;
        if self.engine.is_some() {
            return Err("The speech engine is already installed".into());
        }
        self.installer.start(plan, dir);
        Ok(())
    }

    pub fn load(&mut self, spec: &LoadSpec) -> Result<(), String> {
        let mode = match spec.mode.as_str() {
            "songs" => Mode::Songs,
            "speech" => Mode::Speech,
            other => return Err(format!("Follow 'songs' or 'speech', not '{other}'")),
        };
        if spec.slides.is_empty() {
            return Err("Add some slides to follow".into());
        }
        let slides = spec
            .slides
            .iter()
            .map(|s| {
                let lines: Vec<&str> = s.lines.iter().map(String::as_str).collect();
                text_slide_notes(&s.id, &s.group, &lines, &s.notes)
            })
            .collect();
        let mut p = ShowPilot::new(
            Show::from_slides(slides),
            mode,
            spec.reference.as_deref(),
            AutopilotConfig {
                sensitivity: self.sensitivity,
                ..AutopilotConfig::default()
            },
        );
        p.apply(&Action::SetLead { ms: spec.lead_ms });
        if let Some(sc) = &spec.script {
            p.set_script(sc);
        }
        p.sync(self.now);
        self.stop_listening();
        self.pilot = Some(p);
        self.mode = mode;
        Ok(())
    }

    /// Follow a show the presentation surface built (the playlist as cues), keeping the operator's
    /// sensitivity. The same `Show` then serves the screens and the autopilot.
    pub fn load_show(&mut self, show: Show, mode: Mode, reference: Option<&str>) {
        let mut p = ShowPilot::new(
            show,
            mode,
            reference,
            AutopilotConfig {
                sensitivity: self.sensitivity,
                ..AutopilotConfig::default()
            },
        );
        p.sync(self.now);
        self.stop_listening();
        self.pilot = Some(p);
        self.mode = mode;
    }

    pub fn loaded(&self) -> bool {
        self.pilot.is_some()
    }

    pub fn pilot(&self) -> Option<&ShowPilot> {
        self.pilot.as_ref()
    }

    pub fn pilot_mut(&mut self) -> Option<&mut ShowPilot> {
        self.pilot.as_mut()
    }

    pub fn listening(&self) -> bool {
        self.listener.is_some()
    }

    pub fn armed(&self) -> bool {
        self.pilot.as_ref().is_some_and(|p| {
            !matches!(p.status().state, studio_follow::controller::State::Disarmed)
        })
    }

    /// Arm: the recogniser starts, autopilot follows from the slide on air.
    pub fn arm(&mut self) -> Result<(), String> {
        let Some(p) = self.pilot.as_mut() else {
            return Err("Load the slides to follow first".into());
        };
        if self.factory.is_none() {
            if let Some((lib, model)) = self.engine.clone() {
                self.factory = Some(vosk_factory(&lib, &model)?);
            }
        }
        if self.external {
            p.arm();
            self.audio_at = self.now;
            self.error.clear();
            return Ok(());
        }
        let Some(f) = &self.factory else {
            return Err(if self.install.is_some() {
                "Install the speech model first (Install speech engine): autopilot needs one to hear the room".into()
            } else {
                "Install a speech model first: autopilot needs one to hear the room".into()
            });
        };
        let l = f()?;
        self.error.clear();
        p.arm();
        self.audio_at = self.now;
        self.listener = Some(l);
        Ok(())
    }

    /// A fresh recogniser for a rehearsal on a recording (not the live one), or why there is none.
    pub fn new_listener(&mut self) -> Result<Box<dyn Listener>, String> {
        if self.factory.is_none() {
            if let Some((lib, model)) = self.engine.clone() {
                self.factory = Some(vosk_factory(&lib, &model)?);
            }
        }
        match &self.factory {
            Some(f) => f(),
            None => Err("A recording needs the speech model (Install speech engine). Paste the words instead to rehearse without it".into()),
        }
    }

    /// Disarm: the recogniser stops (nothing is listened to while off).
    pub fn disarm(&mut self) {
        if let Some(p) = &mut self.pilot {
            p.disarm();
        }
        self.stop_listening();
    }

    fn stop_listening(&mut self) {
        if let Some(mut l) = self.listener.take() {
            let last = l.finish();
            if let Some(p) = &mut self.pilot {
                p.on_words(&last);
            }
        }
    }

    pub fn set_sensitivity(&mut self, s: f32) {
        self.sensitivity = s.clamp(0.0, 1.0);
        if let Some(p) = &mut self.pilot {
            p.set_sensitivity(self.sensitivity);
        }
    }

    pub fn sensitivity(&self) -> f32 {
        self.sensitivity
    }

    /// The operator does something to the show (key, clicker, remote): autopilot steps aside.
    pub fn apply(&mut self, a: &Action) -> Result<Vec<Event>, String> {
        let p = self.pilot.as_mut().ok_or("Load the slides first")?;
        Ok(p.apply(a))
    }

    pub fn undo(&mut self) -> bool {
        self.pilot.as_mut().is_some_and(|p| p.undo())
    }

    /// Wall time passes (the engine's tick).
    pub fn tick(&mut self, now: Micros) {
        self.now = self.now.max(now);
        if self.engine.is_none() && self.installer.status().phase == Phase::Ready {
            if let Some((plan, dir)) = &self.install {
                self.engine = installer::installed(dir, plan);
            }
        }
        if let Some(p) = &mut self.pilot {
            p.sync(self.now);
        }
    }

    /// A block of microphone audio (mono, any rate). Ignored unless armed.
    pub fn feed(&mut self, mono: &[f32], rate: u32) {
        let Some(l) = self.listener.as_mut() else {
            return;
        };
        let pcm = to_16k_i16(mono, rate);
        let words = l.accept(self.audio_at, &pcm);
        self.audio_at += pcm.len() as u64 * 1_000_000 / 16_000;
        self.now = self.now.max(self.audio_at);
        self.heard_words += words.len();
        if let Some(p) = &mut self.pilot {
            p.sync(self.audio_at.saturating_sub(1));
            p.on_words(&words);
            p.sync(self.audio_at);
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }
}

/// Listen to the default microphone and feed the host. Dropping the returned capture stops it.
#[cfg(feature = "mic")]
pub fn start_mic(
    host: Arc<std::sync::Mutex<PilotHost>>,
) -> Result<studio_audio_rt::device::Capture, String> {
    studio_audio_rt::device::capture_mic(move |mono, rate| {
        if let Ok(mut h) = host.lock() {
            h.feed(mono, rate);
        }
    })
    .map_err(|e| e.to_string())
}

/// A microphone read from a recorder program's raw output (16 kHz mono signed 16-bit), for
/// platforms and setups where a program does the capturing (PulseAudio's `parec`, PipeWire's
/// `pw-record`, ALSA's `arecord`). Dropping it stops the recorder.
pub struct CommandMic {
    child: std::process::Child,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for CommandMic {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub fn start_command_mic(
    host: Arc<std::sync::Mutex<PilotHost>>,
    program: &str,
    args: &[&str],
) -> Result<CommandMic, String> {
    use std::io::Read;
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    let mut out = child.stdout.take().ok_or("no recorder output")?;
    let thread = std::thread::Builder::new()
        .name("autopilot-mic".into())
        .spawn(move || {
            let mut buf = vec![0u8; 3200]; // 100 ms
            let mut carry: Option<u8> = None;
            loop {
                let n = match out.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                let mut bytes: Vec<u8> = carry.take().into_iter().collect();
                bytes.extend_from_slice(&buf[..n]);
                if bytes.len() % 2 == 1 {
                    carry = bytes.pop();
                }
                let mono: Vec<f32> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| i16::from_le_bytes(*b) as f32 / 32768.0)
                    .collect();
                if let Ok(mut h) = host.lock() {
                    h.feed(&mono, 16_000);
                }
            }
            // The recorder ended while we were still listening: say so instead of going deaf.
            if let Ok(mut h) = host.lock() {
                if h.listening() {
                    h.disarm();
                    h.error = "The microphone stopped (is a sound server running?)".into();
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(CommandMic {
        child,
        thread: Some(thread),
    })
}

/// The system microphone on Linux: `SNAPEYE_RECORDER` (a command line) if set, else the first of
/// parec, pw-record and arecord that starts.
pub fn start_system_mic(host: Arc<std::sync::Mutex<PilotHost>>) -> Result<CommandMic, String> {
    if let Ok(cmd) = std::env::var("SNAPEYE_RECORDER") {
        let parts: Vec<&str> = cmd.split_whitespace().collect();
        let (prog, args) = parts.split_first().ok_or("SNAPEYE_RECORDER is empty")?;
        return start_command_mic(host, prog, args);
    }
    let candidates: [(&str, &[&str]); 3] = [
        (
            "parec",
            &[
                "--raw",
                "--format=s16le",
                "--rate=16000",
                "--channels=1",
                "--latency-msec=50",
            ],
        ),
        (
            "pw-record",
            &["--rate", "16000", "--channels", "1", "--format", "s16", "-"],
        ),
        (
            "arecord",
            &["-q", "-f", "S16_LE", "-r", "16000", "-c", "1", "-t", "raw"],
        ),
    ];
    let mut last = String::from("no recorder found");
    for (p, a) in candidates {
        match start_command_mic(host.clone(), p, a) {
            Ok(m) => return Ok(m),
            Err(e) => last = e,
        }
    }
    Err(format!(
        "No way to record the microphone (tried parec, pw-record, arecord): {last}"
    ))
}
