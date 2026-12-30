//! Going live from the show: a list of destinations (RTMP(S), SRT, WHIP), each with its own size,
//! frame rate and bitrate, fed with the program's pictures and sound. Starting a destination opens
//! an encoder, a local backup and the streaming supervisor ([`crate::stream::Streamer`]), which
//! reconnects with backoff by itself. Keys live in the operating system's credential store and
//! never in a destination's description, a status or a message.
//!
//! The Studio host owns one [`Broadcaster`], feeds it from its tick, and turns [`Broadcaster::any_live`]
//! into `Studio::set_live`.

use crate::encode::{EncoderSettings, ProgramEncoder};
use crate::mp4::Mp4Writer;
use crate::rtmp::{RtmpPublisher, RtmpUrl, StreamInfo};
use crate::secrets::{redact, SecretStore};
use crate::stream::{Backoff, Connect, Packet, Recorder, StreamState, Streamer};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use studio_video::frame::Frame;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DestKind {
    Rtmp,
    Srt,
    Whip,
}

/// The person's chosen output size (Studio settings, "Output size"), packed width << 32 | height; 0 = none, each destination
/// sends its own size. When set, every destination is encoded at this size (the canvas's own pixels, so nothing is scaled), with
/// the bitrate raised in step with the picture area, capped at [`STREAM_KBPS_CAP`].
static SIZE_OVERRIDE: AtomicU64 = AtomicU64::new(0);

/// The person's chosen 60 pictures a second (Studio settings), 0 = each destination sends its own rate. Only 60 is ever set.
static FPS_OVERRIDE: AtomicU64 = AtomicU64::new(0);

/// Set (60) or clear (anything else) the rate every destination is encoded at. Never the default.
pub fn set_fps_override(fps: u32) {
    FPS_OVERRIDE.store(if fps == 60 { 60 } else { 0 }, AtomicOrdering::Relaxed);
}

/// The most the bitrate is raised to for a larger picture, in kbps (the range [`Broadcast::add`] accepts is wider).
pub const STREAM_KBPS_CAP: u32 = 51_000;

/// Set or clear (0 or 0) the output size every destination is encoded at.
pub fn set_size_override(width: u32, height: u32) {
    let v = if width < 16 || height < 16 {
        0
    } else {
        (u64::from(width) << 32) | u64::from(height)
    };
    SIZE_OVERRIDE.store(v, AtomicOrdering::Relaxed);
}

/// The destination as it is sent when an output size is chosen: that size, and a bitrate that grows with the picture area
/// (never lowered below the destination's own).
pub fn with_size_override(mut spec: DestSpec) -> DestSpec {
    // 60 pictures a second, when the person chose it: the rate, and half as much bitrate again (never lowered).
    if FPS_OVERRIDE.load(AtomicOrdering::Relaxed) == 60 && spec.fps < 60 {
        spec.video_kbps = spec
            .video_kbps
            .max((u64::from(spec.video_kbps) * 3 / 2).min(u64::from(STREAM_KBPS_CAP)) as u32);
        spec.fps = 60;
    }
    let v = SIZE_OVERRIDE.load(AtomicOrdering::Relaxed);
    if v == 0 {
        return spec;
    }
    let (w, h) = ((v >> 32) as u32, v as u32);
    let (old, new) = (
        u64::from(spec.width) * u64::from(spec.height),
        u64::from(w) * u64::from(h),
    );
    if new > old && old > 0 {
        let scaled = u64::from(spec.video_kbps) * new / old;
        spec.video_kbps = spec
            .video_kbps
            .max(scaled.min(u64::from(STREAM_KBPS_CAP)) as u32);
    }
    spec.width = w;
    spec.height = h;
    spec
}

/// What a destination is, without its key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DestSpec {
    pub id: String,
    pub name: String,
    pub kind: DestKind,
    /// `rtmp://` or `rtmps://` server and application; `srt://host:port` or `host:port`; the
    /// WHIP endpoint. Never contains the key.
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_kbps: u32,
    pub audio_kbps: u32,
}

impl DestSpec {
    pub fn new(id: &str, name: &str, kind: DestKind, url: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            url: url.into(),
            width: 1280,
            height: 720,
            fps: 30,
            video_kbps: 4500,
            audio_kbps: 128,
        }
    }
}

/// How one destination is doing, for the UI. `phase` is one of `idle`, `connecting`, `live`,
/// `reconnecting`, `error`; `message` is plain words (empty when there is nothing to say).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DestStatus {
    pub id: String,
    pub phase: &'static str,
    pub message: String,
    pub kbps: u32,
    pub dropped: u64,
    pub uptime_secs: u64,
    pub reconnects: u32,
    pub backup_path: Option<String>,
    /// The bitrate asked for, to read `kbps` against.
    pub target_kbps: u32,
    /// `good`, `poor` or `bad` (or `idle`): a plain reading of the numbers for the pre-flight and
    /// health panels. Network round-trip time and latency are not measured yet.
    pub health: &'static str,
}

type EncoderFactory =
    Arc<dyn Fn(EncoderSettings) -> Result<Box<dyn ProgramEncoder>, String> + Send + Sync>;

enum Msg {
    Video(Arc<Frame>, u32),
    Audio(Vec<f32>),
}

/// One destination's connection inside a shared encode.
struct Target {
    id: String,
    streamer: Streamer,
    started: Instant,
    sample: (Instant, u64, u32),
}

/// One encoder feeding every destination whose settings match (encode once, fan out): the
/// encoder thread, the optional local backup, and the destinations on it.
struct Group {
    tx: Option<SyncSender<Msg>>,
    worker: Option<JoinHandle<()>>,
    targets: Arc<Mutex<Vec<Target>>>,
    configs: Arc<Mutex<(Option<Packet>, Option<Packet>)>>,
    last_video_ms: Option<u32>,
    dropped_here: u64,
    backup_path: Option<String>,
    srt: bool,
    fps: u32,
    /// The reason the encode stopped for something other than the network.
    failure: Arc<Mutex<Option<String>>>,
}

struct NullRecorder;
impl Recorder for NullRecorder {
    fn write(&mut self, _: &Packet) -> std::io::Result<()> {
        Ok(())
    }
}

pub struct Broadcaster {
    store: Arc<dyn SecretStore>,
    backup_dir: Option<PathBuf>,
    backup_on: bool,
    encoder: EncoderFactory,
    specs: BTreeMap<String, DestSpec>,
    /// What Go Live sends to, when a show or preset named it; `None` is every destination.
    selection: Option<std::collections::BTreeSet<String>>,
    /// Destination id to the key of the group (encode) it is on.
    sessions: BTreeMap<String, String>,
    groups: BTreeMap<String, Group>,
    ndi: Option<(String, Option<crate::ndi::NdiSender>)>,
    ndi_note: String,
    backoff: Backoff,
}

fn account(id: &str) -> String {
    format!("stream-key/{id}")
}

/// Where an address that is itself a credential is kept (see [`secret_address`]).
fn url_account(id: &str) -> String {
    format!("stream-url/{id}")
}

/// What a saved address ends with when its secret part is kept in the credential store.
pub const REDACTED_TAIL: &str = "/\u{2026}";

/// True for an address already shown in its redacted form.
pub fn is_redacted(url: &str) -> bool {
    url.ends_with(REDACTED_TAIL)
}

/// When an address is itself the credential (a WHIP address with a token in its path, an SRT address with a
/// stream id or passphrase in its query, any address with a user name or a query), the redacted form
/// (`scheme://host:port/…`) to show and save in its place. `None` for an ordinary server address.
pub fn secret_address(kind: DestKind, url: &str) -> Option<String> {
    let t = url.trim();
    if is_redacted(t) || t.is_empty() {
        return None;
    }
    let (scheme, rest) = match t.split_once("://") {
        Some((s, r)) => (Some(s), r),
        None => (None, t),
    };
    let (before_query, has_query) = match rest.split_once('?') {
        Some((b, _)) => (b, true),
        None => (rest, false),
    };
    let (authority, path) = match before_query.split_once('/') {
        Some((a, p)) => (a, p.trim_matches('/')),
        None => (before_query, ""),
    };
    let has_userinfo = authority.contains('@');
    let secret = has_userinfo || has_query || (kind == DestKind::Whip && !path.is_empty());
    if !secret {
        return None;
    }
    let host = authority.rsplit('@').next().unwrap_or(authority);
    Some(match scheme {
        Some(s) => format!("{s}://{host}{REDACTED_TAIL}"),
        None => format!("{host}{REDACTED_TAIL}"),
    })
}

impl Broadcaster {
    pub fn new(store: Arc<dyn SecretStore>, backup_dir: Option<PathBuf>) -> Self {
        Self {
            store,
            backup_dir,
            backup_on: true,
            encoder: Arc::new(|s| crate::encode::start_best(s, true).map(|(e, _)| e)),
            specs: BTreeMap::new(),
            selection: None,
            sessions: BTreeMap::new(),
            groups: BTreeMap::new(),
            ndi: None,
            ndi_note: String::new(),
            backoff: Backoff::default(),
        }
    }

    /// Use another encoder (tests, or a platform encoder the app registers).
    pub fn with_encoder(mut self, f: EncoderFactory) -> Self {
        self.encoder = f;
        self
    }

    pub fn with_backoff(mut self, b: Backoff) -> Self {
        self.backoff = b;
        self
    }

    pub fn specs(&self) -> Vec<DestSpec> {
        self.specs.values().cloned().collect()
    }

    pub fn spec(&self, id: &str) -> Option<&DestSpec> {
        self.specs.get(id)
    }

    /// Add or change a destination. A running one keeps its old settings until it is restarted.
    pub fn upsert(&mut self, spec: DestSpec) -> Result<(), String> {
        // A destination someone has just added is one they mean to use.
        if !self.specs.contains_key(&spec.id) {
            if let Some(s) = &mut self.selection {
                s.insert(spec.id.clone());
            }
        }
        if spec.id.is_empty() || spec.name.trim().is_empty() {
            return Err("A destination needs a name.".into());
        }
        if spec.url.trim().is_empty() {
            return Err("A destination needs an address.".into());
        }
        if !(16..=7680).contains(&spec.width) || !(16..=4320).contains(&spec.height) {
            return Err("That picture size is not usable.".into());
        }
        if !spec.width.is_multiple_of(2) || !spec.height.is_multiple_of(2) {
            return Err("The picture size must be even (for example 1280 by 720).".into());
        }
        if !(1..=60).contains(&spec.fps) {
            return Err("The frame rate must be between 1 and 60.".into());
        }
        if !(100..=100_000).contains(&spec.video_kbps) {
            return Err("The video bitrate is out of range.".into());
        }
        let mut spec = spec;
        let id = spec.id.clone();
        let sent = spec.url.trim().to_owned();
        if is_redacted(&sent) {
            // The form handed back what the state showed: keep the stored address.
            if self.store.get(&url_account(&id)).ok().flatten().is_none() {
                return Err("The address was not kept. Paste it again.".into());
            }
            spec.url = sent;
        } else if let Some(red) = secret_address(spec.kind, &sent) {
            self.store
                .set(&url_account(&id), &sent)
                .map_err(|e| e.to_string())?;
            spec.url = red;
        } else {
            let _ = self.store.delete(&url_account(&id));
            spec.url = sent;
        }
        self.specs.insert(id, spec);
        Ok(())
    }

    /// Put a destination back as it is, without moving its address into the store (a saved file from before
    /// addresses were kept in the store, when the store could not take it just now).
    pub fn adopt(&mut self, spec: DestSpec) {
        self.specs.insert(spec.id.clone(), spec);
    }

    /// The whole address of a destination, from the store when it is a credential.
    fn full_address(&self, spec: &DestSpec) -> String {
        self.store
            .get(&url_account(&spec.id))
            .ok()
            .flatten()
            .unwrap_or_else(|| spec.url.trim().to_owned())
    }

    pub fn remove(&mut self, id: &str) {
        self.stop(id);
        self.specs.remove(id);
        let _ = self.store.delete(&account(id));
        let _ = self.store.delete(&url_account(id));
    }

    /// Save a destination's key in the credential store (an empty key removes it).
    pub fn set_key(&self, id: &str, key: &str) -> Result<(), String> {
        if key.is_empty() {
            return self.store.delete(&account(id)).map_err(|e| e.to_string());
        }
        self.store
            .set(&account(id), key.trim())
            .map_err(|e| e.to_string())
    }

    pub fn has_key(&self, id: &str) -> bool {
        self.store.get(&account(id)).ok().flatten().is_some()
    }

    pub fn set_backup(&mut self, on: bool) {
        self.backup_on = on;
    }
    pub fn backup_on(&self) -> bool {
        self.backup_on
    }
    pub fn backup_dir(&self) -> Option<&std::path::Path> {
        self.backup_dir.as_deref()
    }

    /// Switch the NDI output on (named) or off. Says in words why it cannot be on.
    pub fn set_ndi(&mut self, name: Option<&str>) -> Result<(), String> {
        match name {
            None => {
                self.ndi = None;
                self.ndi_note.clear();
                Ok(())
            }
            Some(n) => match crate::ndi::NdiRuntime::load().and_then(|rt| rt.sender(n)) {
                Ok(s) => {
                    self.ndi = Some((n.to_owned(), Some(s)));
                    self.ndi_note.clear();
                    Ok(())
                }
                Err(e) => {
                    self.ndi = None;
                    self.ndi_note = e.to_string();
                    Err(self.ndi_note.clone())
                }
            },
        }
    }

    /// Where stream keys are kept: `"system"` (the operating system's credential store) or `"session"`
    /// (memory only, until SnapEye closes). The UIs word the key field from this.
    pub fn key_storage(&self) -> &'static str {
        if self.store.persistent() {
            "system"
        } else {
            "session"
        }
    }

    /// False where NDI cannot exist (phones, tablets): the UI hides the NDI choice entirely.
    pub fn ndi_available(&self) -> bool {
        crate::ndi::available()
    }

    pub fn ndi_name(&self) -> Option<&str> {
        self.ndi.as_ref().map(|(n, _)| n.as_str())
    }
    pub fn ndi_note(&self) -> &str {
        &self.ndi_note
    }

    fn connector(&self, spec: &DestSpec) -> Result<Box<dyn Connect>, String> {
        let key = self.store.get(&account(&spec.id)).ok().flatten();
        let url = self.full_address(spec);
        if is_redacted(&url) {
            return Err("The address was not kept. Paste it again.".into());
        }
        match spec.kind {
            DestKind::Rtmp => {
                let key = key.ok_or("Paste the stream key for this destination first.")?;
                let target =
                    RtmpUrl::new(&url, &key).map_err(|e| redact(&e.to_string(), &[&key]))?;
                Ok(Box::new(move || {
                    RtmpPublisher::connect(&target, Duration::from_secs(5))
                }))
            }
            #[cfg(feature = "srt")]
            DestKind::Srt => {
                let addr = url.trim_start_matches("srt://").to_owned();
                Ok(Box::new(move || {
                    crate::srt::SrtPublisher::connect(
                        &addr,
                        key.as_deref().filter(|k| !k.is_empty()),
                        Duration::from_millis(200),
                        Duration::from_secs(5),
                    )
                }))
            }
            #[cfg(feature = "webrtc-stack")]
            DestKind::Whip => Ok(Box::new(move || {
                crate::rtcio::WhipPublisher::connect(&url, key.as_deref(), "0.0.0.0:0")
            })),
            #[allow(unreachable_patterns)]
            _ => Err("This build cannot stream to that kind of destination.".into()),
        }
    }

    /// Start streaming to a destination. A destination whose size, frame rate and bitrates match
    /// one already on the air joins its encode; otherwise it gets an encoder of its own.
    pub fn start(&mut self, id: &str) -> Result<(), String> {
        if self.sessions.contains_key(id) {
            return Ok(());
        }
        let spec = self
            .specs
            .get(id)
            .cloned()
            .map(with_size_override)
            .ok_or("That destination does not exist.")?;
        let connector = self.connector(&spec)?;
        let srt = spec.kind == DestKind::Srt;
        let key = format!(
            "{}x{}@{}/{}/{}{}",
            spec.width,
            spec.height,
            spec.fps,
            spec.video_kbps,
            spec.audio_kbps,
            if srt { "/srt" } else { "" }
        );
        let info = StreamInfo {
            width: spec.width,
            height: spec.height,
            fps: f64::from(spec.fps),
            video_kbps: spec.video_kbps,
            sample_rate: 48_000,
            channels: 2,
            audio_kbps: spec.audio_kbps,
        };
        let streamer = Streamer::start(connector, info, self.backoff, Box::new(NullRecorder), 512);
        let target = Target {
            id: id.to_owned(),
            streamer,
            started: Instant::now(),
            sample: (Instant::now(), 0, 0),
        };
        if let Some(g) = self.groups.get(&key) {
            // Join the running encode: the configuration first, then the live packets (the
            // supervisor waits for the next keyframe before it sends pictures).
            let mut t = target;
            let (v, a) = g.configs.lock().unwrap().clone();
            for p in [v, a].into_iter().flatten() {
                t.streamer.push(p);
            }
            g.targets.lock().unwrap().push(t);
            self.sessions.insert(id.to_owned(), key);
            return Ok(());
        }
        let enc = match (self.encoder)(EncoderSettings {
            width: spec.width,
            height: spec.height,
            fps: spec.fps,
            video_kbps: spec.video_kbps,
            audio_kbps: spec.audio_kbps,
            ..EncoderSettings::default()
        }) {
            Ok(e) => e,
            Err(e) => {
                target.streamer.stop();
                return Err(e);
            }
        };
        let mut backup_path = None;
        let mut backup: Option<Mp4Writer<std::io::BufWriter<std::fs::File>>> = None;
        if let (Some(dir), true) = (&self.backup_dir, self.backup_on) {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("The backup folder could not be made: {e}"))?;
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let path = dir.join(format!("{}-{stamp}.mp4", spec.id));
            let f = std::fs::File::create(&path)
                .map_err(|e| format!("The backup file could not be made: {e}"))?;
            backup_path = Some(path.display().to_string());
            backup = Some(Mp4Writer::new(std::io::BufWriter::new(f)));
        }
        let failure = Arc::new(Mutex::new(None));
        let targets = Arc::new(Mutex::new(vec![target]));
        let configs = Arc::new(Mutex::new((None, None)));
        let (tx, rx) = sync_channel::<Msg>(6);
        let (tg, fail, cf, w, h) = (
            targets.clone(),
            failure.clone(),
            configs.clone(),
            spec.width,
            spec.height,
        );
        let worker = std::thread::spawn(move || {
            let mut enc = enc;
            let mut backup = backup;
            let fan = |p: Packet, backup: &mut Option<Mp4Writer<_>>| {
                match &p {
                    Packet::VideoConfig { .. } => cf.lock().unwrap().0 = Some(p.clone()),
                    Packet::AudioConfig { .. } => cf.lock().unwrap().1 = Some(p.clone()),
                    _ => {}
                }
                if let Some(b) = backup {
                    let _ = b.write(&p);
                }
                for t in tg.lock().unwrap().iter_mut() {
                    t.streamer.push(p.clone());
                }
            };
            while let Ok(m) = rx.recv() {
                let r = match m {
                    Msg::Video(frame, pts) => {
                        let f = if (frame.width, frame.height) == (w, h) {
                            frame
                        } else {
                            Arc::new(frame.scaled(w, h))
                        };
                        enc.push_video(&f.to_bgra(), pts)
                    }
                    Msg::Audio(a) => enc.push_audio(&a),
                };
                if let Err(e) = r {
                    *fail.lock().unwrap() = Some(format!("The video encoder stopped: {e}"));
                    break;
                }
                for p in enc.poll() {
                    fan(p, &mut backup);
                }
            }
            for p in enc.finish() {
                fan(p, &mut backup);
            }
        });
        self.groups.insert(
            key.clone(),
            Group {
                tx: Some(tx),
                worker: Some(worker),
                targets,
                configs,
                last_video_ms: None,
                dropped_here: 0,
                backup_path,
                srt,
                fps: spec.fps,
                failure,
            },
        );
        self.sessions.insert(id.to_owned(), key);
        Ok(())
    }

    /// Choose what the next Go Live sends to (`None`: everything). Starts and stops nothing.
    pub fn select(&mut self, ids: Option<Vec<String>>) {
        self.selection = ids.map(|v| v.into_iter().collect());
    }

    /// Whether Go Live would send here.
    pub fn selected(&self, id: &str) -> bool {
        self.selection.as_ref().is_none_or(|s| s.contains(id))
    }

    /// Whether the choice is narrower than "everything".
    pub fn selection_limited(&self) -> bool {
        self.specs.keys().any(|id| !self.selected(id))
    }

    /// Whether something is on air and the choice differs from it: it applies from the next Go Live.
    pub fn selection_pending(&self) -> bool {
        !self.sessions.is_empty()
            && self
                .specs
                .keys()
                .any(|id| self.selected(id) != self.sessions.contains_key(id))
    }

    /// Go Live: start every selected destination.
    pub fn start_all(&mut self) -> Vec<(String, String)> {
        let ids: Vec<String> = self
            .specs
            .keys()
            .filter(|id| self.selected(id))
            .cloned()
            .collect();
        if ids.is_empty() && !self.specs.is_empty() {
            return vec![(
                String::new(),
                "None of the chosen destinations is set up any more. Choose where to stream."
                    .into(),
            )];
        }
        ids.into_iter()
            .filter_map(|id| self.start(&id).err().map(|e| (id, e)))
            .collect()
    }

    /// Stop one destination (flushing what is queued). Safe to call when it is not running. The
    /// encode ends with its last destination; the others carry on.
    pub fn stop(&mut self, id: &str) {
        let Some(key) = self.sessions.remove(id) else {
            return;
        };
        let Some(g) = self.groups.get_mut(&key) else {
            return;
        };
        let gone = {
            let mut ts = g.targets.lock().unwrap();
            ts.iter().position(|t| t.id == id).map(|i| ts.remove(i))
        };
        if let Some(t) = gone {
            let _ = t.streamer.stop();
        }
        if g.targets.lock().unwrap().is_empty() {
            if let Some(mut g) = self.groups.remove(&key) {
                g.tx = None;
                if let Some(w) = g.worker.take() {
                    let _ = w.join();
                }
            }
        }
    }

    pub fn stop_all(&mut self) {
        let ids: Vec<String> = self.sessions.keys().cloned().collect();
        for id in ids {
            self.stop(&id);
        }
    }

    /// One picture of the program (at the canvas size) at `now_ms` since the show started.
    pub fn push_frame(&mut self, frame: &Arc<Frame>, now_ms: u32) {
        self.push_frames(frame, frame, now_ms);
    }

    /// As [`Self::push_frame`] with a separate picture for SRT destinations (the program with the
    /// marks that are on for SRT; RTMP and WHIP get `stream`).
    pub fn push_frames(&mut self, stream: &Arc<Frame>, srt: &Arc<Frame>, now_ms: u32) {
        for g in self.groups.values_mut() {
            let gap = 1000 / g.fps.max(1);
            if g.last_video_ms
                .is_some_and(|l| now_ms.saturating_sub(l) + 2 < gap)
            {
                continue;
            }
            let Some(tx) = &g.tx else { continue };
            let frame = if g.srt { srt } else { stream };
            match tx.try_send(Msg::Video(frame.clone(), now_ms)) {
                Ok(()) => g.last_video_ms = Some(now_ms),
                Err(TrySendError::Full(_)) => g.dropped_here += 1,
                Err(TrySendError::Disconnected(_)) => {}
            }
        }
    }

    /// The program picture for the NDI output (its own marks), when NDI is on.
    pub fn push_ndi(&mut self, frame: &Frame) {
        if let Some((_, Some(n))) = &mut self.ndi {
            let _ = n.send_video(frame.width, frame.height, (30, 1), &frame.to_bgra(), None);
        }
    }

    /// A block of the program's sound, 48 kHz.
    pub fn push_audio(&mut self, left: &[f32], right: &[f32]) {
        if self.groups.is_empty() && self.ndi.is_none() {
            return;
        }
        let mut inter = Vec::with_capacity(left.len() * 2);
        for (l, r) in left.iter().zip(right) {
            inter.push(*l);
            inter.push(*r);
        }
        if let Some((_, Some(n))) = &mut self.ndi {
            let _ = n.send_audio(48_000, &[left.to_vec(), right.to_vec()], None);
        }
        for g in self.groups.values_mut() {
            if let Some(tx) = &g.tx {
                let _ = tx.try_send(Msg::Audio(inter.clone()));
            }
        }
    }

    pub fn statuses(&mut self) -> Vec<DestStatus> {
        let ids: Vec<String> = self.specs.keys().cloned().collect();
        ids.into_iter().map(|id| self.status(&id)).collect()
    }

    pub fn status(&mut self, id: &str) -> DestStatus {
        let idle = DestStatus {
            id: id.to_owned(),
            phase: "idle",
            message: String::new(),
            kbps: 0,
            dropped: 0,
            uptime_secs: 0,
            reconnects: 0,
            backup_path: None,
            target_kbps: self.specs.get(id).map_or(0, |d| d.video_kbps),
            health: "idle",
        };
        let key = self.store.get(&account(id)).ok().flatten();
        let secret_url = self.store.get(&url_account(id)).ok().flatten();
        let Some(gk) = self.sessions.get(id) else {
            return idle;
        };
        let Some(g) = self.groups.get(gk) else {
            return idle;
        };
        let mut targets = g.targets.lock().unwrap();
        let Some(t) = targets.iter_mut().find(|t| t.id == id) else {
            return idle;
        };
        let ss = t.streamer.status();
        let (phase, mut message) = match &ss.state {
            StreamState::Connecting => ("connecting", "Connecting...".to_owned()),
            StreamState::Live => ("live", String::new()),
            StreamState::Reconnecting { attempt, retry_in } => (
                "reconnecting",
                format!(
                    "The connection was lost. Trying again in {} s (attempt {attempt}).",
                    retry_in.as_secs().max(1)
                ),
            ),
            StreamState::Failed(m) => ("error", m.clone()),
            StreamState::Stopped => ("idle", String::new()),
        };
        let mut phase = phase;
        if let Some(f) = g.failure.lock().unwrap().clone() {
            phase = "error";
            message = f;
        }
        // bitrate over at least a second
        let el = t.sample.0.elapsed();
        if el >= Duration::from_secs(1) {
            let bytes = ss.bytes_sent.saturating_sub(t.sample.1);
            t.sample = (
                Instant::now(),
                ss.bytes_sent,
                (bytes as f64 * 8.0 / 1000.0 / el.as_secs_f64()) as u32,
            );
        }
        if let Some(k) = &key {
            message = redact(&message, &[k]);
        }
        if let Some(u) = &secret_url {
            message = redact(&message, &[u]);
        }
        let target = self
            .specs
            .get(id)
            .map_or(0, |d| d.video_kbps + d.audio_kbps);
        let dropped = ss.video_dropped + g.dropped_here;
        let sent = ss.video_sent.max(1);
        let health = match phase {
            "live" if dropped * 20 > sent || (t.sample.2 > 0 && t.sample.2 * 4 < target) => "bad",
            "live" if dropped * 100 > sent || (t.sample.2 > 0 && t.sample.2 * 2 < target) => "poor",
            "live" => "good",
            "reconnecting" | "error" => "bad",
            "connecting" => "poor",
            _ => "idle",
        };
        DestStatus {
            id: id.to_owned(),
            target_kbps: target,
            health,
            phase,
            message,
            kbps: t.sample.2,
            dropped,
            uptime_secs: t.started.elapsed().as_secs(),
            reconnects: ss.reconnects,
            backup_path: g.backup_path.clone(),
        }
    }

    /// True while any destination is on the air.
    pub fn any_live(&mut self) -> bool {
        self.statuses().iter().any(|s| s.phase == "live")
    }

    /// Is anything receiving the program (a destination or NDI)?
    pub fn active(&self) -> bool {
        !self.groups.is_empty() || matches!(&self.ndi, Some((_, Some(_))))
    }

    pub fn running(&self, id: &str) -> bool {
        self.sessions.contains_key(id)
    }
}

impl Drop for Broadcaster {
    fn drop(&mut self) {
        self.stop_all();
    }
}
