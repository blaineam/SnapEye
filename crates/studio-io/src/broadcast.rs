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
}

type EncoderFactory =
    Arc<dyn Fn(EncoderSettings) -> Result<Box<dyn ProgramEncoder>, String> + Send + Sync>;

enum Msg {
    Video(Arc<Frame>, u32),
    Audio(Vec<f32>),
}

struct Session {
    tx: Option<SyncSender<Msg>>,
    worker: Option<JoinHandle<()>>,
    streamer: Arc<Mutex<Option<Streamer>>>,
    started: Instant,
    last_video_ms: Option<u32>,
    dropped_here: u64,
    backup_path: Option<String>,
    sample: (Instant, u64, u32),
    /// The reason the session could not even start or was cut off by something other than the
    /// network (an encoder that stopped).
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
    sessions: BTreeMap<String, Session>,
    ndi: Option<(String, Option<crate::ndi::NdiSender>)>,
    ndi_note: String,
    backoff: Backoff,
}

fn account(id: &str) -> String {
    format!("stream-key/{id}")
}

impl Broadcaster {
    pub fn new(store: Arc<dyn SecretStore>, backup_dir: Option<PathBuf>) -> Self {
        Self {
            store,
            backup_dir,
            backup_on: true,
            encoder: Arc::new(|s| crate::encode::start_best(s, true).map(|(e, _)| e)),
            specs: BTreeMap::new(),
            sessions: BTreeMap::new(),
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
        self.specs.insert(spec.id.clone(), spec);
        Ok(())
    }

    pub fn remove(&mut self, id: &str) {
        self.stop(id);
        self.specs.remove(id);
        let _ = self.store.delete(&account(id));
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

    pub fn ndi_name(&self) -> Option<&str> {
        self.ndi.as_ref().map(|(n, _)| n.as_str())
    }
    pub fn ndi_note(&self) -> &str {
        &self.ndi_note
    }

    fn connector(&self, spec: &DestSpec) -> Result<Box<dyn Connect>, String> {
        let key = self.store.get(&account(&spec.id)).ok().flatten();
        let url = spec.url.trim().to_owned();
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

    /// Start streaming to a destination: encoder, backup and supervisor.
    pub fn start(&mut self, id: &str) -> Result<(), String> {
        if self.sessions.contains_key(id) {
            return Ok(());
        }
        let spec = self
            .specs
            .get(id)
            .cloned()
            .ok_or("That destination does not exist.")?;
        let connector = self.connector(&spec)?;
        let enc = (self.encoder)(EncoderSettings {
            width: spec.width,
            height: spec.height,
            fps: spec.fps,
            video_kbps: spec.video_kbps,
            audio_kbps: spec.audio_kbps,
            ..EncoderSettings::default()
        })?;
        let mut backup_path = None;
        let recorder: Box<dyn Recorder> = match (&self.backup_dir, self.backup_on) {
            (Some(dir), true) => {
                std::fs::create_dir_all(dir)
                    .map_err(|e| format!("The backup folder could not be made: {e}"))?;
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let path = dir.join(format!("{}-{stamp}.mp4", spec.id));
                let f = std::fs::File::create(&path)
                    .map_err(|e| format!("The backup file could not be made: {e}"))?;
                backup_path = Some(path.display().to_string());
                Box::new(Mp4Writer::new(std::io::BufWriter::new(f)))
            }
            _ => Box::new(NullRecorder),
        };
        let info = StreamInfo {
            width: spec.width,
            height: spec.height,
            fps: f64::from(spec.fps),
            video_kbps: spec.video_kbps,
            sample_rate: 48_000,
            channels: 2,
            audio_kbps: spec.audio_kbps,
        };
        let streamer = Streamer::start(connector, info, self.backoff, recorder, 512);
        let streamer = Arc::new(Mutex::new(Some(streamer)));
        let failure = Arc::new(Mutex::new(None));
        let (tx, rx) = sync_channel::<Msg>(6);
        let (st, fail, w, h) = (streamer.clone(), failure.clone(), spec.width, spec.height);
        let worker = std::thread::spawn(move || {
            let mut enc = enc;
            let feed = |enc: &mut Box<dyn ProgramEncoder>| {
                for p in enc.poll() {
                    if let Some(s) = st.lock().unwrap().as_mut() {
                        s.push(p);
                    }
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
                feed(&mut enc);
            }
            for p in enc.finish() {
                if let Some(s) = st.lock().unwrap().as_mut() {
                    s.push(p);
                }
            }
        });
        self.sessions.insert(
            id.to_owned(),
            Session {
                tx: Some(tx),
                worker: Some(worker),
                streamer,
                started: Instant::now(),
                last_video_ms: None,
                dropped_here: 0,
                backup_path,
                sample: (Instant::now(), 0, 0),
                failure,
            },
        );
        Ok(())
    }

    pub fn start_all(&mut self) -> Vec<(String, String)> {
        let ids: Vec<String> = self.specs.keys().cloned().collect();
        ids.into_iter()
            .filter_map(|id| self.start(&id).err().map(|e| (id, e)))
            .collect()
    }

    /// Stop one destination (flushing what is queued). Safe to call when it is not running.
    pub fn stop(&mut self, id: &str) {
        if let Some(mut s) = self.sessions.remove(id) {
            s.tx = None;
            if let Some(w) = s.worker.take() {
                let _ = w.join();
            }
            if let Some(st) = s.streamer.lock().unwrap().take() {
                let _ = st.stop();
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
        for (id, s) in &mut self.sessions {
            let Some(spec) = self.specs.get(id) else {
                continue;
            };
            let gap = 1000 / spec.fps.max(1);
            if s.last_video_ms
                .is_some_and(|l| now_ms.saturating_sub(l) + 2 < gap)
            {
                continue;
            }
            let Some(tx) = &s.tx else { continue };
            let frame = if spec.kind == DestKind::Srt {
                srt
            } else {
                stream
            };
            match tx.try_send(Msg::Video(frame.clone(), now_ms)) {
                Ok(()) => s.last_video_ms = Some(now_ms),
                Err(TrySendError::Full(_)) => s.dropped_here += 1,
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
        if self.sessions.is_empty() && self.ndi.is_none() {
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
        for s in self.sessions.values_mut() {
            if let Some(tx) = &s.tx {
                // sound is never dropped for a full queue of pictures; a short wait is fine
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
        };
        let key = self.store.get(&account(id)).ok().flatten();
        let Some(s) = self.sessions.get_mut(id) else {
            return idle;
        };
        let st = s.streamer.lock().unwrap();
        let Some(st) = st.as_ref() else { return idle };
        let ss = st.status();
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
        if let Some(f) = s.failure.lock().unwrap().clone() {
            phase = "error";
            message = f;
        }
        if let Some(e) = st.recorder_error() {
            message = format!("{message} The backup stopped: {e}")
                .trim()
                .to_owned();
        }
        // bitrate over at least a second
        let el = s.sample.0.elapsed();
        if el >= Duration::from_secs(1) {
            let bytes = ss.bytes_sent.saturating_sub(s.sample.1);
            s.sample = (
                Instant::now(),
                ss.bytes_sent,
                (bytes as f64 * 8.0 / 1000.0 / el.as_secs_f64()) as u32,
            );
        }
        if let Some(k) = &key {
            message = redact(&message, &[k]);
        }
        DestStatus {
            id: id.to_owned(),
            phase,
            message,
            kbps: s.sample.2,
            dropped: ss.video_dropped + s.dropped_here,
            uptime_secs: s.started.elapsed().as_secs(),
            reconnects: ss.reconnects,
            backup_path: s.backup_path.clone(),
        }
    }

    /// True while any destination is on the air.
    pub fn any_live(&mut self) -> bool {
        self.statuses().iter().any(|s| s.phase == "live")
    }

    /// Is anything receiving the program (a destination or NDI)?
    pub fn active(&self) -> bool {
        !self.sessions.is_empty() || matches!(&self.ndi, Some((_, Some(_))))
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
