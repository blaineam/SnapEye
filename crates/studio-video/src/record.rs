//! ISO recording: every source goes to its own file as it arrives, the program goes to another,
//! and the switch log is written beside them as the edit list, so the mix can be changed and
//! re-rendered later (see [`crate::rerender`]).
//!
//! Where a frame goes is a [`FrameSink`]; the platform supplies the MP4 writer (Media Foundation
//! on Windows, [`crate::win`]) and tests use the lossless in-memory sink.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use studio_core::audio_track::{AudioBlock, AudioSink};
use studio_core::edit::EditList;
use studio_core::time::{Fps, Micros};

use crate::caption::CaptionLayer;
use crate::frame::Frame;

#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("could not write {0}: {1}")]
    Io(String, String),
    #[error("{0}")]
    Sink(String),
    #[error("not a valid recording folder: {0}")]
    Manifest(String),
}

/// Takes pictures, with times relative to the start of the recording, and writes a file.
pub trait FrameSink: Send {
    fn write(&mut self, frame: &Frame) -> Result<(), RecordError>;
    /// Audio for the file, in order and gap-free from time zero (the recorder fills any silence
    /// before the first block, so `block.at_us` is the stream position). Sinks that cannot carry
    /// audio keep the default and say so with [`FrameSink::carries_audio`].
    fn write_audio(&mut self, block: &AudioBlock) -> Result<(), RecordError> {
        let _ = block;
        Ok(())
    }
    /// Whether this sink puts audio in its file.
    fn carries_audio(&self) -> bool {
        false
    }
    /// Something to tell the person about this file when the recording ends (pictures its writer left out), or `None`.
    fn note(&self) -> Option<String> {
        None
    }
    /// Wait until everything handed over so far is written (a sink that writes on a thread of its own), and say if that failed.
    fn settle(&mut self) -> Result<(), RecordError> {
        Ok(())
    }
    /// Finish the file; returns how many pictures it holds.
    fn finish(self: Box<Self>) -> Result<u64, RecordError>;
}

/// The audio a recording will carry: files are made with an audio stream of this rate and channel
/// count (writers that must declare streams up front, such as Media Foundation's, need it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioFormat {
    pub rate: u32,
    pub channels: u8,
}

pub trait SinkFactory: Send {
    /// As [`SinkFactory::create`], for a file that will also carry audio. Writers that can add
    /// audio later (GStreamer, the app's callbacks) keep the default.
    fn create_av(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        fps: Fps,
        audio: Option<AudioFormat>,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let _ = audio;
        self.create(path, width, height, fps)
    }

    fn create(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        fps: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError>;

    /// The file extension this writer's files carry (`mp4`; `webm` when it falls back to VP9).
    fn extension(&self) -> &'static str {
        "mp4"
    }

    /// Something the user should be told about the files (the WebM fallback), for the Record note.
    fn note(&self) -> Option<String> {
        None
    }
}

/// Keeps every written picture in memory, by file path. Lossless, so tests can compare exactly.
#[derive(Clone, Default)]
pub struct MemoryStore(
    pub Arc<Mutex<BTreeMap<PathBuf, Vec<Frame>>>>,
    pub Arc<Mutex<BTreeMap<PathBuf, StoredAudio>>>,
);

/// Audio a memory sink was given: the rate, channel count and every sample, interleaved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredAudio {
    pub rate: u32,
    pub channels: u8,
    pub samples: Vec<f32>,
}

impl MemoryStore {
    /// The audio written to a file, if any.
    pub fn audio(&self, path: &Path) -> Option<StoredAudio> {
        self.1.lock().expect("store lock").get(path).cloned()
    }

    pub fn frames(&self, path: &Path) -> Vec<Frame> {
        self.0
            .lock()
            .expect("store lock")
            .get(path)
            .cloned()
            .unwrap_or_default()
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        self.0.lock().expect("store lock").keys().cloned().collect()
    }
}

struct MemorySink {
    store: MemoryStore,
    path: PathBuf,
}

impl FrameSink for MemorySink {
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        self.store
            .0
            .lock()
            .expect("store lock")
            .entry(self.path.clone())
            .or_default()
            .push(f.clone());
        Ok(())
    }
    fn write_audio(&mut self, b: &AudioBlock) -> Result<(), RecordError> {
        let mut g = self.store.1.lock().expect("store lock");
        let a = g.entry(self.path.clone()).or_default();
        a.rate = b.rate;
        a.channels = b.channels;
        a.samples.extend_from_slice(&b.samples);
        Ok(())
    }
    fn carries_audio(&self) -> bool {
        true
    }
    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        Ok(self.store.frames(&self.path).len() as u64)
    }
}

pub struct MemoryFactory(pub MemoryStore);

impl SinkFactory for MemoryFactory {
    fn create(
        &mut self,
        path: &Path,
        _w: u32,
        _h: u32,
        _fps: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        self.0
             .0
            .lock()
            .expect("store lock")
            .entry(path.to_path_buf())
            .or_default();
        Ok(Box::new(MemorySink {
            store: self.0.clone(),
            path: path.to_path_buf(),
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsoFile {
    pub source: String,
    pub file: String,
    pub width: u32,
    pub height: u32,
    /// Where on the recording's clock this file's first picture is, for a source whose file was restarted as a new part after its writer
    /// failed (`iso-cam-back-2.mp4`). Absent for a source's first (usually only) file. A source's parts are in time order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_us: Option<Micros>,
}

/// `iso.json`: what is in a recording folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub fps: Fps,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub program: Option<String>,
    pub sources: Vec<IsoFile>,
    pub edit_list: String,
    /// The caption track burned into the program, on the recording's clock (`captions.json`).
    #[serde(default)]
    pub captions: Option<String>,
    /// The titles that were on air, frame by frame (`titles.json`), so a re-render can show them.
    #[serde(default)]
    pub titles: Option<String>,
    /// The colour grade of each source at the end of the recording (`grades.json`).
    #[serde(default)]
    pub grades: Option<String>,
    /// Length of the recording on the show clock.
    pub length_us: Micros,
    /// Files that could not be finished or were empty and so are not listed above.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    /// Things to tell the user that are not problems (for example that the files are WebM because
    /// no H.264 encoder is installed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The shape the program file was cut to (its size and what it followed); `canvas_*` stays
    /// the canvas the show was drawn at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_format: Option<crate::format::OutputFormat>,
    /// How many pictures the program drew, and how many its rate allows for the recording's length: the rate it really kept is
    /// the first over the length, and the difference is what was skipped to keep up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_pictures: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_expected: Option<u64>,
}

pub const MANIFEST_NAME: &str = "iso.json";
pub const EDIT_LIST_NAME: &str = "edit-list.json";
pub const CAPTIONS_NAME: &str = "captions.json";
pub const TITLES_NAME: &str = "titles.json";
pub const GRADES_NAME: &str = "grades.json";

/// One title on air at one frame: its rendered HTML and animation state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TitleEntry {
    pub html: String,
    pub alpha: f32,
    pub dx: f32,
    pub dy: f32,
}

/// The titles on air at the frames that had any (times on the recording's clock).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TitleTrack {
    pub frames: Vec<(Micros, Vec<TitleEntry>)>,
}

impl TitleTrack {
    pub fn push(&mut self, t: Micros, titles: &[(String, studio_core::title::TitleLook)]) {
        if titles.is_empty() {
            return;
        }
        let entries = titles
            .iter()
            .map(|(html, l)| TitleEntry {
                html: html.clone(),
                alpha: l.alpha,
                dx: l.dx,
                dy: l.dy,
            })
            .collect();
        self.frames.push((t, entries));
    }

    /// The titles on air at `t`: the recorded frame within `window` before it, if any.
    pub fn at(&self, t: Micros, window: Micros) -> Vec<(String, studio_core::title::TitleLook)> {
        let i = self.frames.partition_point(|(ft, _)| *ft <= t);
        let Some((ft, entries)) = i.checked_sub(1).and_then(|i| self.frames.get(i)) else {
            return vec![];
        };
        if t - ft >= window {
            return vec![];
        }
        entries
            .iter()
            .map(|e| {
                (
                    e.html.clone(),
                    studio_core::title::TitleLook {
                        visible: true,
                        alpha: e.alpha,
                        dx: e.dx,
                        dy: e.dy,
                    },
                )
            })
            .collect()
    }
}

impl Manifest {
    /// The colour grades the sources had, to set on the program before a re-render.
    pub fn read_grades(
        &self,
        dir: &Path,
    ) -> Result<BTreeMap<String, studio_color::Grade>, RecordError> {
        let Some(name) = &self.grades else {
            return Ok(BTreeMap::new());
        };
        let text = std::fs::read_to_string(dir.join(name))
            .map_err(|e| RecordError::Manifest(format!("{name}: {e}")))?;
        serde_json::from_str(&text).map_err(|e| RecordError::Manifest(e.to_string()))
    }

    /// The titles recorded with the program, if any.
    pub fn read_titles(&self, dir: &Path) -> Result<Option<TitleTrack>, RecordError> {
        let Some(name) = &self.titles else {
            return Ok(None);
        };
        let text = std::fs::read_to_string(dir.join(name))
            .map_err(|e| RecordError::Manifest(format!("{name}: {e}")))?;
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| RecordError::Manifest(e.to_string()))
    }

    /// The caption track recorded with the program, on the recording's clock.
    pub fn read_captions(
        &self,
        dir: &Path,
    ) -> Result<Option<Vec<crate::caption::CaptionCue>>, RecordError> {
        let Some(name) = &self.captions else {
            return Ok(None);
        };
        let text = std::fs::read_to_string(dir.join(name))
            .map_err(|e| RecordError::Manifest(format!("{name}: {e}")))?;
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| RecordError::Manifest(e.to_string()))
    }

    pub fn read(dir: &Path) -> Result<Manifest, RecordError> {
        let p = dir.join(MANIFEST_NAME);
        let text = std::fs::read_to_string(&p)
            .map_err(|e| RecordError::Manifest(format!("{}: {e}", p.display())))?;
        serde_json::from_str(&text).map_err(|e| RecordError::Manifest(e.to_string()))
    }
}

struct Track {
    source: String,
    file: String,
    width: u32,
    height: u32,
    sink: Box<dyn FrameSink>,
    /// The newest picture written (on the recording clock), so the file can be held to the end.
    last: Option<Frame>,
    /// Which file this is for its source (0 is the first), where it starts on the recording clock, and how many pictures it holds.
    part: u32,
    start_us: Micros,
    written: u64,
}

// ---- audio into the files ---------------------------------------------------------------------

use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};

enum AudioMsg {
    Block(AudioBlock),
    End,
}

/// The audio runtime's end of one file's audio: blocks go over a channel to the recorder, which
/// writes them into the file from the engine's own thread (so file writers stay single-threaded).
struct ChannelAudioSink {
    tx: Sender<AudioMsg>,
    frames: u64,
}

impl AudioSink for ChannelAudioSink {
    fn write(&mut self, block: &AudioBlock) -> Result<(), String> {
        self.frames += block.frames() as u64;
        self.tx
            .send(AudioMsg::Block(block.clone()))
            .map_err(|_| "the recording has ended".to_string())
    }
    fn finish(self: Box<Self>) -> Result<u64, String> {
        let _ = self.tx.send(AudioMsg::End);
        Ok(self.frames)
    }
}

/// The audio sinks of a recording in progress: the program mix and one per source.
pub struct RecordingAudio {
    pub program: Box<dyn AudioSink>,
    pub sources: BTreeMap<String, Box<dyn AudioSink>>,
}

/// Where one file's audio has got to.
struct AudioLane {
    rx: Receiver<AudioMsg>,
    rate: u32,
    channels: u8,
    /// Sample frames written so far (the stream position).
    written: u64,
    ended: bool,
    /// Blocks thrown away because the file's writer cannot carry audio.
    dropped: u64,
    /// Sound past this time (recording clock) is not written: the recording has ended.
    limit_us: Option<Micros>,
    /// Clock drift correction: how far ahead of the recording clock the sound runs, in sample
    /// frames, smoothed (see [`AudioLane::steer`]).
    calib: Vec<f64>,
    baseline: Option<f64>,
    drift: f64,
    /// Single frames dropped (+) or repeated (-) to keep the sound on the recording clock.
    corrections: i64,
}

impl AudioLane {
    fn new() -> (AudioLane, Box<dyn AudioSink>) {
        let (tx, rx) = channel();
        (
            AudioLane {
                rx,
                rate: 0,
                channels: 0,
                written: 0,
                ended: false,
                dropped: 0,
                limit_us: None,
                calib: Vec::new(),
                baseline: None,
                drift: 0.0,
                corrections: 0,
            },
            Box::new(ChannelAudioSink { tx, frames: 0 }),
        )
    }

    /// Take everything waiting off the channel and let it go (the source's file was given up).
    fn discard(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            if matches!(m, AudioMsg::End) {
                self.ended = true;
            }
        }
    }

    /// Hand every waiting block to the file's sink; false when the sink cannot take audio yet.
    fn drain(
        &mut self,
        sink: &mut dyn FrameSink,
        now_us: Option<Micros>,
    ) -> Result<(), RecordError> {
        // Everything that has arrived, first; then one decision about the clocks, then the writes.
        let mut batch: Vec<AudioBlock> = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(AudioMsg::Block(b)) => batch.push(b),
                Ok(AudioMsg::End) => self.ended = true,
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if !sink.carries_audio() {
            self.dropped += batch.len() as u64; // reported when the recording ends
            return Ok(());
        }
        batch.retain(|b| b.channels > 0 && b.rate > 0);
        if let (Some(now), true) = (now_us, self.limit_us.is_none()) {
            self.steer(&mut batch, now);
        }
        for b in batch {
            if self.written == 0 && b.at_us > 0 {
                // Silence up to where the audio starts, so audio and pictures share a zero.
                let lead = (b.at_us as u128 * u128::from(b.rate) / 1_000_000) as usize;
                let silence = AudioBlock {
                    at_us: 0,
                    rate: b.rate,
                    channels: b.channels,
                    samples: vec![0.0; lead * usize::from(b.channels)],
                };
                sink.write_audio(&silence)?;
                self.written = lead as u64;
            }
            self.rate = b.rate;
            self.channels = b.channels;
            let mut placed = AudioBlock {
                at_us: (self.written as u128 * 1_000_000 / u128::from(b.rate)) as u64,
                ..b
            };
            if let Some(limit_us) = self.limit_us {
                // Nothing after the stop instant, whenever the audio side got around to
                // delivering it.
                let limit = (limit_us as u128 * u128::from(placed.rate) / 1_000_000) as u64;
                let room = limit.saturating_sub(self.written) as usize;
                placed.samples.truncate(room * usize::from(placed.channels));
                if placed.samples.is_empty() {
                    continue;
                }
            }
            self.written += placed.frames() as u64;
            sink.write_audio(&placed)?;
        }
        Ok(())
    }

    /// Keep the sound on the recording clock. The sound card's clock and the engine's differ by
    /// a few parts in ten thousand, which over a long take adds up to a visible lip-sync error.
    /// Each tick compares how much sound has been delivered with how much time has passed
    /// (after settling on the usual delivery lag over the first fifty ticks), smooths it, and
    /// when it is more than 4 ms out drops or repeats a single sample frame at the end of the
    /// newest block: at most one per tick, so a clock out by 100 ppm is steered by about one
    /// frame every five seconds, and the sound stays within a few milliseconds of the picture.
    fn steer(&mut self, batch: &mut [AudioBlock], now_us: Micros) {
        let Some(last) = batch.last() else { return };
        let rate = f64::from(last.rate);
        let after: u64 = self.written + batch.iter().map(|b| b.frames() as u64).sum::<u64>();
        if self.written == 0 && batch.first().is_some_and(|b| b.at_us > 0) {
            return; // not started yet (lead-in silence is added when it is)
        }
        let sample = after as f64 - now_us as f64 * rate / 1e6;
        let Some(base) = self.baseline else {
            self.calib.push(sample);
            if self.calib.len() >= 50 {
                let mut v = std::mem::take(&mut self.calib);
                v.sort_by(f64::total_cmp);
                self.baseline = Some(v[v.len() / 2]);
            }
            return;
        };
        self.drift = self.drift * 0.98 + (sample - base) * 0.02;
        let dead = rate * 0.004;
        let ch = usize::from(last.channels);
        let blk = batch.last_mut().expect("non-empty");
        if self.drift > dead && blk.frames() > 1 {
            // Ahead of the clock: drop a frame.
            blk.samples.truncate(blk.samples.len() - ch);
            self.drift -= 1.0;
            self.corrections += 1;
        } else if self.drift < -dead && blk.frames() > 0 {
            // Behind: repeat the last frame.
            let tail: Vec<f32> = blk.samples[blk.samples.len() - ch..].to_vec();
            blk.samples.extend(tail);
            self.drift += 1.0;
            self.corrections -= 1;
        }
    }
}

/// The size a source's own file is made at when it must fit inside `canvas`: the picture's own
/// size where that fits, otherwise the largest size with its proportions that does (even sides,
/// as the encoders need).
pub fn fit_size(picture: (u32, u32), canvas: (u32, u32)) -> (u32, u32) {
    let (pw, ph) = (picture.0.max(2), picture.1.max(2));
    let (cw, ch) = (canvas.0.max(2), canvas.1.max(2));
    if pw <= cw && ph <= ch {
        return (pw & !1, ph & !1);
    }
    let k = (cw as f64 / pw as f64).min(ch as f64 / ph as f64);
    let w = ((pw as f64 * k).floor() as u32).max(2) & !1;
    let h = ((ph as f64 * k).floor() as u32).max(2) & !1;
    (w.min(cw & !1).max(2), h.min(ch & !1).max(2))
}

/// A file's sink that fits every picture to the file's size on a thread of its own, so the
/// resize (and a slow encoder) never costs the render tick: `write` only hands the picture over
/// (the pixels are shared, not copied). When the thread is behind, pictures are left out and
/// counted (said in the file's note); a writer that failed fails the next `write`.
struct FitSink {
    tx: Option<std::sync::mpsc::SyncSender<Frame>>,
    worker: Option<std::thread::JoinHandle<()>>,
    shared: Arc<Mutex<FitShared>>,
}

struct FitShared {
    inner: Option<Box<dyn FrameSink>>,
    error: Option<RecordError>,
    left_out: u64,
}

/// Pictures waiting for the fitting thread before further ones are left out.
const FIT_QUEUE: usize = 4;

impl FitSink {
    fn new(inner: Box<dyn FrameSink>, size: (u32, u32)) -> FitSink {
        let shared = Arc::new(Mutex::new(FitShared {
            inner: Some(inner),
            error: None,
            left_out: 0,
        }));
        let (tx, rx) = std::sync::mpsc::sync_channel::<Frame>(FIT_QUEUE);
        let s2 = shared.clone();
        let worker = std::thread::Builder::new()
            .name("studio-iso-fit".into())
            .spawn(move || {
                for f in rx {
                    let g = if (f.width, f.height) == size {
                        f
                    } else {
                        crate::clip::fit_into(&f, size.0, size.1)
                    };
                    let mut st = s2.lock().unwrap_or_else(|e| e.into_inner());
                    if st.error.is_some() {
                        continue;
                    }
                    if let Some(inner) = st.inner.as_mut() {
                        if let Err(e) = inner.write(&g) {
                            st.error = Some(e);
                        }
                    }
                }
            })
            .ok();
        FitSink {
            tx: Some(tx),
            worker,
            shared,
        }
    }
}

impl FrameSink for FitSink {
    fn write(&mut self, frame: &Frame) -> Result<(), RecordError> {
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(e) = st.error.take() {
                return Err(e);
            }
        }
        match self.tx.as_ref().map(|t| t.try_send(frame.clone())) {
            Some(Err(std::sync::mpsc::TrySendError::Full(_))) => {
                self.shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .left_out += 1;
                Ok(())
            }
            Some(Err(std::sync::mpsc::TrySendError::Disconnected(_))) => Err(RecordError::Sink(
                "the thread fitting this file's pictures has ended".into(),
            )),
            _ => Ok(()),
        }
    }
    fn write_audio(&mut self, block: &AudioBlock) -> Result<(), RecordError> {
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        match st.inner.as_mut() {
            Some(i) => i.write_audio(block),
            None => Ok(()),
        }
    }
    fn carries_audio(&self) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .inner
            .as_ref()
            .is_some_and(|i| i.carries_audio())
    }
    fn note(&self) -> Option<String> {
        let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let inner = st.inner.as_ref().and_then(|i| i.note());
        match (inner, st.left_out) {
            (n, 0) => n,
            (None, k) => Some(format!("{k} pictures were left out to keep up")),
            (Some(n), k) => Some(format!("{n}; {k} pictures were left out to keep up")),
        }
    }
    fn finish(mut self: Box<Self>) -> Result<u64, RecordError> {
        self.tx = None; // the thread writes what is waiting and ends
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = st.error.take() {
            return Err(e);
        }
        match st.inner.take() {
            Some(i) => i.finish(),
            None => Ok(0),
        }
    }
}

/// A source's file gets a picture at least this often, even when nothing changed.
const UNCHANGED_KEEPALIVE_US: Micros = 1_000_000;

/// A recording in progress.
pub struct IsoRecorder {
    /// Taken from [`light_recording`] when the recording starts: only the program file is written,
    /// whatever sources show up later (a late-opened source must not add a file).
    light: bool,
    dir: PathBuf,
    started_at: Micros,
    fps: Fps,
    canvas: (u32, u32),
    factory: Box<dyn SinkFactory>,
    tracks: Vec<Track>,
    /// The program file is made at the first program picture, at that picture's size (the engine
    /// may render smaller or larger than the project's canvas).
    want_program: bool,
    program: Option<(String, Box<dyn FrameSink>)>,
    frames_written: BTreeMap<String, u64>,
    /// Program pictures written, to say how many a slow engine skipped (see `finish`).
    program_pictures: u64,
    /// Where the program's first picture was (a late start is not a skip).
    first_program_rel: Option<Micros>,
    /// Pictures of a source that were not written because they were the same as the last one (see `source_frame`).
    unchanged_skipped: BTreeMap<String, u64>,
    titles: TitleTrack,
    audio_format: Option<AudioFormat>,
    /// The recording-clock time of the last program picture, to notice a stall.
    last_program_rel: Option<Micros>,
    /// The newest program picture (on the recording clock), to hold the file to the end.
    last_program: Option<Frame>,
    /// Notes about stalls, added to the manifest's problems.
    stalls: Vec<String>,
    program_audio: Option<AudioLane>,
    /// The program file is cut to this shape from the canvas (the manifest keeps the canvas).
    program_format: Option<crate::format::OutputFormat>,
    source_audio: BTreeMap<String, AudioLane>,
    /// Per-source files whose writer failed. The program file keeps recording: a source's own file is an extra, and losing one
    /// must not end the recording. Each is kept to be closed (and its note written) at the end.
    abandoned: Vec<Abandoned>,
    /// Sources whose file failed and will be started again as a new part: the number of that part and the earliest recording time.
    restarts: BTreeMap<String, (u32, Micros)>,
    /// Sources given up for good (every part failed).
    gave_up: std::collections::BTreeSet<String>,
    /// The part each source is on.
    parts: BTreeMap<String, u32>,
}

/// A source's own file that stopped being written: why, when, and what is left of it.
struct Abandoned {
    source: String,
    file: String,
    sink: Option<Box<dyn FrameSink>>,
    note: String,
    width: u32,
    height: u32,
    part: u32,
    start_us: Micros,
}

/// A source's file may be started again as a new part this many times after its writer fails (so up to four files for one source).
const MAX_RESTARTS: u32 = 3;
/// A restart waits this long (times the number of the part) after the failure, so a phone whose encoders are all busy is not asked again at once.
const RESTART_AFTER_US: Micros = 1_000_000;

fn part_file_name(source: &str, part: u32, ext: &str) -> String {
    if part == 0 {
        return file_name(source, ext);
    }
    let base = file_name(source, ext);
    let stem = base.strip_suffix(&format!(".{ext}")).unwrap_or(&base);
    format!("{stem}-{}.{ext}", part + 1)
}

fn file_name(source: &str, ext: &str) -> String {
    let safe: String = source
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("iso-{safe}.{ext}")
}

impl IsoRecorder {
    pub fn start(
        dir: &Path,
        started_at: Micros,
        fps: Fps,
        canvas: (u32, u32),
        factory: Box<dyn SinkFactory>,
        record_program: bool,
    ) -> Result<IsoRecorder, RecordError> {
        std::fs::create_dir_all(dir)
            .map_err(|e| RecordError::Io(dir.display().to_string(), e.to_string()))?;
        Ok(IsoRecorder {
            light: light_recording(),
            dir: dir.to_path_buf(),
            started_at,
            fps,
            canvas,
            factory,
            tracks: Vec::new(),
            want_program: record_program,
            program: None,
            frames_written: BTreeMap::new(),
            unchanged_skipped: BTreeMap::new(),
            program_pictures: 0,
            first_program_rel: None,
            titles: TitleTrack::default(),
            audio_format: None,
            last_program_rel: None,
            last_program: None,
            stalls: Vec::new(),
            program_audio: None,
            program_format: None,
            source_audio: BTreeMap::new(),
            abandoned: Vec::new(),
            restarts: BTreeMap::new(),
            gave_up: Default::default(),
            parts: BTreeMap::new(),
        })
    }

    /// A source's own file failed (`why`, at `at_us` on the recording clock): stop writing it, keep what is there, and say so in
    /// the manifest. The program file and the other sources carry on. Never silent: the note always lands in `problems`.
    fn abandon(&mut self, source: &str, at_us: Micros, why: &RecordError) {
        if self.gave_up.contains(source) || self.restarts.contains_key(source) {
            return;
        }
        let part = self.parts.get(source).copied().unwrap_or(0);
        let (file, sink, width, height, start_us) =
            match self.tracks.iter().position(|t| t.source == source) {
                Some(i) => {
                    let t = self.tracks.remove(i);
                    (t.file, Some(t.sink), t.width, t.height, t.start_us)
                }
                None => (
                    part_file_name(source, part, self.factory.extension()),
                    None,
                    0,
                    0,
                    at_us,
                ),
            };
        let mut note = format!(
            "{source}: its own file stopped at {:.1} s ({why})",
            at_us as f64 / 1e6
        );
        if part < MAX_RESTARTS {
            let again = at_us + RESTART_AFTER_US * u64::from(part + 1);
            self.restarts.insert(source.into(), (part + 1, again));
            note.push_str(&format!(
                "; a new file part for it starts at about {:.1} s",
                again as f64 / 1e6
            ));
        } else {
            self.gave_up.insert(source.into());
        }
        note.push_str("; the program recording carried on");
        self.abandoned.push(Abandoned {
            source: source.into(),
            file,
            sink,
            note,
            width,
            height,
            part,
            start_us,
        });
    }

    /// Whether a source's own file was given up (a failed writer).
    pub fn is_abandoned(&self, source: &str) -> bool {
        self.gave_up.contains(source)
    }

    /// Audio sinks for this recording: the program mix and one per named source. The audio
    /// runtime writes blocks into them; each lands in the matching file when the engine next
    /// ticks (and at the end).
    pub fn audio_sinks(&mut self, sources: &[String]) -> RecordingAudio {
        let (lane, program) = AudioLane::new();
        self.program_audio = Some(lane);
        let mut map = BTreeMap::new();
        for id in sources {
            let (lane, sink) = AudioLane::new();
            self.source_audio.insert(id.clone(), lane);
            map.insert(id.clone(), sink);
        }
        RecordingAudio {
            program,
            sources: map,
        }
    }

    /// Bring every file to `length_us` on the recording clock: the last picture of the program
    /// and of each source is held up to the final frame slot, sound that arrived after the stop
    /// is dropped, and sound that is short is topped up with silence.
    fn close_to(&mut self, length_us: Micros) -> Result<(), RecordError> {
        let slots = self.fps.frame_at(length_us);
        if slots > 0 {
            let at = self.fps.time_of(slots - 1);
            if let (Some(f), Some((_, sink))) = (&self.last_program, &mut self.program) {
                if f.pts < at {
                    let mut hold = f.clone();
                    hold.pts = at;
                    sink.write(&hold)?;
                }
            }
            let mut failed: Vec<(String, RecordError)> = Vec::new();
            for t in &mut self.tracks {
                if let Some(f) = &t.last {
                    if f.pts < at {
                        let mut hold = f.clone();
                        hold.pts = at;
                        if let Err(e) = t.sink.write(&hold) {
                            failed.push((t.source.clone(), e));
                        }
                    }
                }
            }
            for (id, e) in failed {
                self.abandon(&id, at, &e);
            }
        }
        let top_up = |lane: &mut AudioLane, sink: &mut dyn FrameSink| -> Result<(), RecordError> {
            lane.limit_us = Some(length_us);
            lane.drain(sink, None)?;
            // A lane that never saw a block has no format to top up.
            if lane.rate > 0 && lane.channels > 0 && sink.carries_audio() {
                let limit = (length_us as u128 * u128::from(lane.rate) / 1_000_000) as u64;
                if lane.written < limit {
                    let gap = (limit - lane.written) as usize;
                    sink.write_audio(&AudioBlock {
                        at_us: (lane.written as u128 * 1_000_000 / u128::from(lane.rate)) as u64,
                        rate: lane.rate,
                        channels: lane.channels,
                        samples: vec![0.0; gap * usize::from(lane.channels)],
                    })?;
                    lane.written = limit;
                }
            }
            Ok(())
        };
        if let (Some(lane), Some((_, sink))) = (&mut self.program_audio, &mut self.program) {
            top_up(lane, sink.as_mut())?;
        }
        let mut failed: Vec<(String, RecordError)> = Vec::new();
        for (id, lane) in &mut self.source_audio {
            if let Some(t) = self.tracks.iter_mut().find(|t| &t.source == id) {
                if let Err(e) = top_up(lane, t.sink.as_mut()) {
                    failed.push((id.clone(), e));
                }
            }
        }
        for (id, e) in failed {
            self.abandon(&id, length_us, &e);
        }
        Ok(())
    }

    fn settle(&mut self, at_us: Micros) -> Result<(), RecordError> {
        let mut failed: Vec<(String, RecordError)> = Vec::new();
        for t in &mut self.tracks {
            if let Err(e) = t.sink.settle() {
                failed.push((t.source.clone(), e));
            }
        }
        for (id, e) in failed {
            self.abandon(&id, at_us, &e);
        }
        match &mut self.program {
            Some((_, sink)) => sink.settle(),
            None => Ok(()),
        }
    }

    /// Write the audio that has arrived into the files. Called on every engine tick.
    pub fn drain_audio(&mut self) -> Result<(), RecordError> {
        self.drain_audio_at(None)
    }

    /// As [`IsoRecorder::drain_audio`], at show-clock time `now`: the sound is also steered onto
    /// the recording clock (see `AudioLane::steer`), so a long take does not drift.
    pub fn tick_audio(&mut self, now: Micros) -> Result<(), RecordError> {
        let rel = self.rel(now);
        self.drain_audio_at(Some(rel))
    }

    fn drain_audio_at(&mut self, now_rel: Option<Micros>) -> Result<(), RecordError> {
        if let (Some(lane), Some((_, sink))) = (&mut self.program_audio, &mut self.program) {
            lane.drain(sink.as_mut(), now_rel)?;
        }
        let at = now_rel.unwrap_or(self.last_program_rel.unwrap_or(0));
        let mut failed: Vec<(String, RecordError)> = Vec::new();
        for (id, lane) in &mut self.source_audio {
            match self.tracks.iter_mut().find(|t| &t.source == id) {
                Some(t) => {
                    if let Err(e) = lane.drain(t.sink.as_mut(), now_rel) {
                        failed.push((id.clone(), e));
                    }
                }
                // No file for this source (given up, or none made): its sound is taken off the channel and let go, so it does
                // not pile up in memory.
                None if self.light || self.gave_up.contains(id) => lane.discard(),
                None => {}
            }
        }
        for (id, e) in failed {
            self.abandon(&id, at, &e);
        }
        Ok(())
    }

    /// Single sample frames dropped (+) or repeated (-) so far to keep the program sound on the
    /// recording clock.
    pub fn program_audio_corrections(&self) -> i64 {
        self.program_audio.as_ref().map_or(0, |l| l.corrections)
    }

    /// Make the program file now, at `size`, so that the slow part of opening a writer happens
    /// before the recording's clock starts rather than inside it.
    pub fn open_program(&mut self, size: (u32, u32)) -> Result<(), RecordError> {
        if self.want_program && self.program.is_none() {
            let name = format!("program.{}", self.factory.extension());
            let sink = self.factory.create_av(
                &self.dir.join(&name),
                size.0,
                size.1,
                self.fps,
                self.audio_format,
            )?;
            if self.program_format.is_none() {
                self.canvas = size;
            }
            self.program = Some((name, sink));
        }
        Ok(())
    }

    /// Make a source's file now, at its picture's size (see [`IsoRecorder::open_program`]).
    pub fn open_source(&mut self, source: &str, size: (u32, u32)) -> Result<(), RecordError> {
        if self.light {
            return Ok(());
        }
        if !self.tracks.iter().any(|t| t.source == source) {
            if self.is_abandoned(source) {
                return Ok(());
            }
            let file = file_name(source, self.factory.extension());
            match self.factory.create_av(
                &self.dir.join(&file),
                size.0,
                size.1,
                self.fps,
                self.audio_format,
            ) {
                Ok(sink) => {
                    self.parts.insert(source.into(), 0);
                    self.tracks.push(Track {
                        source: source.into(),
                        file,
                        width: size.0,
                        height: size.1,
                        sink,
                        last: None,
                        part: 0,
                        start_us: 0,
                        written: 0,
                    })
                }
                // A source's own file that cannot be opened is not the recording's end.
                Err(e) => self.abandon(source, 0, &e),
            }
        }
        Ok(())
    }

    /// The recording's one origin: every picture's and sound's time is measured from here. Call
    /// it once, after all the slow setup, and before the first picture is written.
    pub fn begin(&mut self, origin: Micros) {
        self.started_at = origin;
    }

    /// Make every file from now on with an audio stream of this format. Call right after `start`.
    /// The shape the program file is cut to; the manifest says so, so a re-render does the same.
    pub fn set_program_format(&mut self, f: Option<crate::format::OutputFormat>) {
        self.program_format = f;
    }

    pub fn set_audio_format(&mut self, f: Option<AudioFormat>) {
        self.audio_format = f;
    }

    pub fn started_at(&self) -> Micros {
        self.started_at
    }

    fn rel(&self, pts: Micros) -> Micros {
        pts.saturating_sub(self.started_at)
    }

    /// A new picture from a source. The file for a source is created at its first picture, at
    /// that picture's own size (never rescaled: the ISO is the original).
    pub fn source_frame(&mut self, source: &str, f: &Frame) -> Result<(), RecordError> {
        self.source_frame_fit(source, f, None)
    }

    /// As [`IsoRecorder::source_frame`], for a source whose own file must not be larger than
    /// `fit` (a video file played in a scene: its file is made at the picture's size where that
    /// fits the canvas, otherwise at the size that does, and every picture is fitted to it on a
    /// thread of its own, never on the render tick). `None`: the file is as large as the source.
    pub fn source_frame_fit(
        &mut self,
        source: &str,
        f: &Frame,
        fit: Option<(u32, u32)>,
    ) -> Result<(), RecordError> {
        if self.light || self.is_abandoned(source) {
            return Ok(());
        }
        let rel = self.rel(f.pts);
        // A source whose file failed is started again as a new part once its wait is over (until then its pictures are not written).
        let mut part = 0;
        if let Some(&(next, not_before)) = self.restarts.get(source) {
            if rel < not_before {
                return Ok(());
            }
            self.restarts.remove(source);
            part = next;
        }
        let idx = match self.tracks.iter().position(|t| t.source == source) {
            Some(i) => i,
            None => {
                let file = part_file_name(source, part, self.factory.extension());
                let (tw, th) = match fit {
                    Some(canvas) => fit_size((f.width, f.height), canvas),
                    None => (f.width, f.height),
                };
                match self.factory.create_av(
                    &self.dir.join(&file),
                    tw,
                    th,
                    self.fps,
                    self.audio_format,
                ) {
                    Ok(sink) => {
                        // A picture that is not the file's size is fitted by a thread of its own.
                        let sink: Box<dyn FrameSink> = if fit.is_some() {
                            Box::new(FitSink::new(sink, (tw, th)))
                        } else {
                            sink
                        };
                        self.parts.insert(source.into(), part);
                        self.tracks.push(Track {
                            source: source.into(),
                            file,
                            width: tw,
                            height: th,
                            sink,
                            last: None,
                            part,
                            start_us: rel,
                            written: 0,
                        });
                        self.tracks.len() - 1
                    }
                    Err(e) => {
                        self.parts.insert(source.into(), part);
                        self.abandon(source, rel, &e);
                        return Ok(());
                    }
                }
            }
        };
        // A picture identical to the last one written (a pause card, a still, a source that has not moved) is not encoded again: the
        // file holds the last picture until the next, which is what a re-render and the end of the file already do (see
        // `close_to`). One picture a second is still written, so the file never goes quiet. This is what stopped a still 4K source
        // costing a whole 4K encoder session at the full rate.
        if let Some(last) = &self.tracks[idx].last {
            if rel.saturating_sub(last.pts) < UNCHANGED_KEEPALIVE_US
                && last.width == f.width
                && last.height == f.height
                && last.rgba == f.rgba
            {
                *self.unchanged_skipped.entry(source.into()).or_default() += 1;
                return Ok(());
            }
        }
        let mut out = f.clone();
        out.pts = rel;
        // The source's own file failing drops that file only (see `abandon`); the program is not touched.
        if let Err(e) = self.tracks[idx].sink.write(&out) {
            self.abandon(source, rel, &e);
            return Ok(());
        }
        self.tracks[idx].last = Some(out);
        self.tracks[idx].written += 1;
        *self.frames_written.entry(source.into()).or_default() += 1;
        Ok(())
    }

    pub fn program_frame(&mut self, f: &Frame) -> Result<(), RecordError> {
        let rel = self.rel(f.pts);
        // A long gap between program pictures is held on the frame grid (so sound and picture stay
        // together), and said out loud: something stopped the engine.
        if let Some(last) = self.last_program_rel {
            if rel.saturating_sub(last) > 1_000_000 {
                self.stalls.push(format!(
                    "the picture stalled for {:.1} s at {:.1} s",
                    (rel - last) as f64 / 1e6,
                    last as f64 / 1e6
                ));
            }
        }
        self.last_program_rel = Some(rel);
        self.first_program_rel.get_or_insert(rel);
        if self.want_program && self.program.is_none() {
            let name = format!("program.{}", self.factory.extension());
            let sink = self.factory.create_av(
                &self.dir.join(&name),
                f.width,
                f.height,
                self.fps,
                self.audio_format,
            )?;
            if self.program_format.is_none() {
                self.canvas = (f.width, f.height);
            }
            self.program = Some((name, sink));
        }
        if let Some((_, sink)) = &mut self.program {
            let mut out = f.clone();
            out.pts = rel;
            sink.write(&out)?;
            self.program_pictures += 1;
            self.last_program = Some(out);
        }
        Ok(())
    }

    /// Note the titles on air in the frame at `now` (show clock).
    pub fn title_frame(&mut self, now: Micros, titles: &[(String, studio_core::title::TitleLook)]) {
        let rel = self.rel(now);
        self.titles.push(rel, titles);
    }

    /// Say something in the manifest's problems.
    pub fn note_problem(&mut self, text: String) {
        self.stalls.push(text);
    }

    /// How many pictures of `source` were left out of its file because they matched the one before.
    pub fn unchanged_skipped(&self, source: &str) -> u64 {
        self.unchanged_skipped.get(source).copied().unwrap_or(0)
    }

    pub fn frames_written(&self, source: &str) -> u64 {
        self.frames_written.get(source).copied().unwrap_or(0)
    }

    /// Close every file and write `edit-list.json` and `iso.json`.
    pub fn finish(
        mut self,
        edit: &EditList,
        length_us: Micros,
        captions: Option<&CaptionLayer>,
        grades: &BTreeMap<String, studio_color::Grade>,
    ) -> Result<Manifest, RecordError> {
        let mut problems = std::mem::take(&mut self.stalls);
        let program_counts = self.program.is_some().then(|| {
            let from = self.first_program_rel.unwrap_or(0);
            (
                self.program_pictures,
                self.fps
                    .frame_at(length_us)
                    .saturating_sub(self.fps.frame_at(from)),
            )
        });
        // An engine that could not keep its rate made fewer pictures than the rate allows. The file's times are true (each picture
        // carries the clock it was made at, and the last one is held), so nothing runs slow; but the person is told how many were left out.
        if self.program.is_some() && problems.is_empty() {
            let from = self.first_program_rel.unwrap_or(0);
            let expected = self
                .fps
                .frame_at(length_us)
                .saturating_sub(self.fps.frame_at(from));
            let missing = expected.saturating_sub(self.program_pictures);
            if expected >= 30 && missing * 100 > expected * 5 {
                problems.push(format!(
                    "program: {missing} pictures were skipped to keep up (the program drew {} of the {expected} its rate allows)",
                    self.program_pictures
                ));
            }
        }
        // Hold every file to the recording's real length: the last picture stays up to the stop
        // instant, and sound is cut at it (or topped up with silence if the audio side was behind).
        if let Err(e) = self.close_to(length_us) {
            problems.push(format!("closing the files at the stop time: {e}"));
        }
        // What was handed to the writers' own threads is written before their notes are read, and a failure there is said as
        // one here is.
        if let Err(e) = self.settle(length_us) {
            problems.push(format!("closing the files at the stop time: {e}"));
        }
        // Audio the writers could not take is said out loud, never silently missing.
        if self.program_audio.as_ref().is_some_and(|l| l.dropped > 0) {
            problems.push(
                "program: its writer has no audio stream, so the audio was not recorded".into(),
            );
        }
        for (id, l) in &self.source_audio {
            if l.dropped > 0 {
                problems.push(format!(
                    "{id}: its writer has no audio stream, so the audio was not recorded"
                ));
            }
        }
        // Source files given up while recording: the reason is always said; what the writer could still close is kept on disk
        // (not listed as a source: it ends early).
        let mut kept_parts: Vec<IsoFile> = Vec::new();
        for a in std::mem::take(&mut self.abandoned) {
            let mut note = a.note;
            let path = self.dir.join(&a.file);
            match a.sink.map(|s| s.finish()) {
                Some(Ok(n)) if n > 0 => {
                    note.push_str(&format!(". The part before it is kept in {}", a.file));
                    // What the writer could close is a part of its source, in time order (a re-render holds each part's last picture).
                    kept_parts.push(IsoFile {
                        source: a.source.clone(),
                        file: a.file.clone(),
                        width: a.width,
                        height: a.height,
                        start_us: (a.part > 0).then_some(a.start_us),
                    });
                }
                _ => {
                    let _ = std::fs::remove_file(&path);
                    note.push_str(". Nothing usable was kept of it");
                }
            }
            problems.push(note);
        }
        // Pictures a writer left out of a file (its encoder was behind) are said, never silent.
        for t in &self.tracks {
            if let Some(n) = t.sink.note() {
                problems.push(format!("{}: {n}", t.source));
            }
        }
        if let Some((_, sink)) = &self.program {
            if let Some(n) = sink.note() {
                problems.push(format!("program: {n}"));
            }
        }
        let mut sources = Vec::new();
        // One file that cannot be finished (an encoder that failed, a camera that never sent a
        // picture) must not lose the others, the edit list or the manifest. The files are finished
        // side by side: a writer that is slow to close (the platform's can take seconds) then
        // costs the stop its own time, not the sum of every file's.
        let mut to_finish: Vec<(IsoFile, Box<dyn FrameSink>)> = Vec::new();
        for t in self.tracks {
            let written = t.written;
            let path = self.dir.join(&t.file);
            if written == 0 {
                drop(t.sink);
                let _ = std::fs::remove_file(&path);
                problems.push(format!("{}: no pictures arrived", t.source));
                continue;
            }
            to_finish.push((
                IsoFile {
                    source: t.source,
                    file: t.file,
                    width: t.width,
                    height: t.height,
                    start_us: (t.part > 0).then_some(t.start_us),
                },
                t.sink,
            ));
        }
        let program_sink = self.program;
        let want_program = self.want_program;
        let (results, program_result) = std::thread::scope(|sc| {
            let handles: Vec<_> = to_finish
                .into_iter()
                .map(|(f, sink)| (f, sc.spawn(move || sink.finish())))
                .collect();
            let program = program_sink.map(|(name, sink)| (name, sc.spawn(move || sink.finish())));
            let results: Vec<_> = handles
                .into_iter()
                .map(|(f, h)| {
                    (
                        f,
                        h.join().unwrap_or_else(|_| {
                            Err(RecordError::Manifest("the file's writer panicked".into()))
                        }),
                    )
                })
                .collect();
            let program_result = program.map(|(name, h)| {
                (
                    name,
                    h.join().unwrap_or_else(|_| {
                        Err(RecordError::Manifest(
                            "the program's writer panicked".into(),
                        ))
                    }),
                )
            });
            (results, program_result)
        });
        for (f, r) in results {
            match r {
                Ok(_) => sources.push(f),
                Err(e) => problems.push(format!("{}: {e}", f.source)),
            }
        }
        let program = match program_result {
            Some((name, Ok(_))) => Some(name),
            Some((_, Err(e))) => {
                problems.push(format!("program: {e}"));
                None
            }
            None => {
                if want_program {
                    problems.push("program: no pictures were rendered".into());
                }
                None
            }
        };
        sources.extend(kept_parts);
        sources.sort_by(|a, b| {
            (&a.source, a.start_us.unwrap_or(0)).cmp(&(&b.source, b.start_us.unwrap_or(0)))
        });
        let manifest = Manifest {
            version: 1,
            fps: self.fps,
            canvas_width: self.canvas.0,
            canvas_height: self.canvas.1,
            program,
            sources,
            edit_list: EDIT_LIST_NAME.into(),
            captions: captions.map(|_| CAPTIONS_NAME.into()),
            titles: (!self.titles.frames.is_empty()).then(|| TITLES_NAME.into()),
            grades: (!grades.is_empty()).then(|| GRADES_NAME.into()),
            length_us,
            problems,
            notes: self.factory.note().into_iter().collect(),
            program_format: self.program_format.clone(),
            program_pictures: program_counts.map(|c| c.0),
            program_expected: program_counts.map(|c| c.1),
        };
        let w = |name: &str, text: String| {
            std::fs::write(self.dir.join(name), text)
                .map_err(|e| RecordError::Io(name.into(), e.to_string()))
        };
        w(EDIT_LIST_NAME, edit.to_json())?;
        if !grades.is_empty() {
            w(
                GRADES_NAME,
                serde_json::to_string_pretty(grades).expect("grades serialise"),
            )?;
        }
        if !self.titles.frames.is_empty() {
            w(
                TITLES_NAME,
                serde_json::to_string(&self.titles).expect("titles serialise"),
            )?;
        }
        if let Some(c) = captions {
            let rebased = c.rebased(self.started_at);
            w(
                CAPTIONS_NAME,
                serde_json::to_string_pretty(&rebased.cues).expect("cues serialise"),
            )?;
        }
        w(
            MANIFEST_NAME,
            serde_json::to_string_pretty(&manifest).expect("a manifest serialises"),
        )?;
        Ok(manifest)
    }
}

static LIGHT_RECORDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Record the program file only (no file per source) while on: far fewer encoders at once, for a
/// small or busy machine (a phone, a CI simulator). Also on when the environment variable
/// `SNAPEYE_STUDIO_LIGHT` is set to anything but `0`.
pub fn set_light_recording(on: bool) {
    LIGHT_RECORDING.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// Whether recordings are the light kind (see [`set_light_recording`]).
pub fn light_recording() -> bool {
    LIGHT_RECORDING.load(std::sync::atomic::Ordering::SeqCst)
        || std::env::var("SNAPEYE_STUDIO_LIGHT").is_ok_and(|v| v != "0" && !v.is_empty())
}
