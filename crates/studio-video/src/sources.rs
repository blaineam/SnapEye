//! Video sources: what feeds the compositor. Cameras and capture cards, screens and windows are
//! provided per platform behind [`VideoSource`]; this module holds the trait, the shared show
//! clock, and the sources that need no hardware (test pattern, flat colour, still image).

use std::sync::{Arc, Mutex};
use std::time::Instant;

use studio_core::time::{Fps, Micros};

use crate::frame::Frame;

/// The show clock every source stamps its frames with, in microseconds since the show started.
/// Cloning shares the same clock. Tests use [`ShowClock::manual`] and move it by hand.
#[derive(Clone)]
pub struct ShowClock(Arc<ClockInner>);

enum ClockInner {
    Real(Instant),
    Manual(Mutex<Micros>),
}

impl ShowClock {
    pub fn start() -> Self {
        ShowClock(Arc::new(ClockInner::Real(Instant::now())))
    }

    pub fn manual() -> Self {
        ShowClock(Arc::new(ClockInner::Manual(Mutex::new(0))))
    }

    pub fn now(&self) -> Micros {
        match &*self.0 {
            ClockInner::Real(t) => t.elapsed().as_micros() as Micros,
            ClockInner::Manual(m) => *m.lock().expect("clock lock"),
        }
    }

    /// Move a manual clock (does nothing on the real one).
    pub fn set(&self, t: Micros) {
        if let ClockInner::Manual(m) = &*self.0 {
            *m.lock().expect("clock lock") = t;
        }
    }

    /// Convert a time on another monotonic clock (for example a camera's 100 ns ticks) to the
    /// show clock, given what that clock read at `anchor_now` on the show clock.
    pub fn from_device(device_us: i64, device_anchor_us: i64, show_anchor_us: Micros) -> Micros {
        let delta = device_us - device_anchor_us;
        if delta >= 0 {
            show_anchor_us.saturating_add(delta as u64)
        } else {
            show_anchor_us.saturating_sub(delta.unsigned_abs())
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("{0}")]
    Open(String),
    /// The file may well be good: this computer lacks something that reads it. The words say
    /// what to install.
    #[error("{0}")]
    Missing(String),
    #[error("could not read the image: {0}")]
    Image(String),
}

/// Something that produces pictures.
pub trait VideoSource: Send {
    /// The newest picture at or before `now` that has not been returned yet, if any.
    fn poll(&mut self, now: Micros) -> Option<Frame>;
    /// The current picture size, once known.
    fn size(&self) -> Option<(u32, u32)>;
    /// A short description for the source list ("Test pattern", the camera's name).
    fn describe(&self) -> String;
}

/// The system's cameras and capture cards (a capture card is a camera to the OS), implemented per
/// platform. Windows is in [`crate::win`].
pub trait CameraProvider {
    fn list(&self) -> Vec<CameraDevice>;
    fn open(&self, device: &str, clock: &ShowClock) -> Result<Box<dyn VideoSource>, SourceError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraDevice {
    pub id: String,
    pub name: String,
}

/// SMPTE-style colour bars with a moving marker and a frame counter drawn as a row of binary
/// squares, so a test can read back which frame (and therefore which time) it is looking at.
pub struct TestPattern {
    pub width: u32,
    pub height: u32,
    pub fps: Fps,
    last: Option<u64>,
}

pub const COUNTER_BITS: u32 = 16;

impl TestPattern {
    pub fn new(width: u32, height: u32, fps: Fps) -> Self {
        TestPattern {
            width,
            height,
            fps,
            last: None,
        }
    }

    /// The picture for frame number `n`.
    pub fn frame_number(&self, n: u64) -> Frame {
        const BARS: [[u8; 3]; 7] = [
            [191, 191, 191],
            [191, 191, 0],
            [0, 191, 191],
            [0, 191, 0],
            [191, 0, 191],
            [191, 0, 0],
            [0, 0, 191],
        ];
        let (w, h) = (self.width, self.height);
        let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
        let marker_x = (n % u64::from(w.max(1))) as u32;
        let cell = (w / COUNTER_BITS).max(1);
        for y in 0..h {
            for x in 0..w {
                let px = if y < h / 8 {
                    // Counter row: bit i (least significant first) is white or black.
                    let bit = (x / cell).min(COUNTER_BITS - 1);
                    if (n >> bit) & 1 == 1 {
                        [255, 255, 255]
                    } else {
                        [0, 0, 0]
                    }
                } else if (h * 7 / 8..h).contains(&y) && x.abs_diff(marker_x) < 3 {
                    [255, 255, 255]
                } else {
                    BARS[(x as usize * BARS.len() / w.max(1) as usize).min(BARS.len() - 1)]
                };
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        Frame::new(w, h, rgba, self.fps.time_of(n))
    }

    /// Read the frame number back out of a picture (the counter row).
    pub fn read_counter(f: &Frame) -> u64 {
        let cell = (f.width / COUNTER_BITS).max(1);
        let y = (f.height / 16).min(f.height.saturating_sub(1));
        (0..COUNTER_BITS).fold(0u64, |n, bit| {
            let x = (bit * cell + cell / 2).min(f.width.saturating_sub(1));
            n | (u64::from(f.pixel(x, y)[0] > 127) << bit)
        })
    }
}

impl VideoSource for TestPattern {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        // The newest frame that has already started: never stamped in the future.
        let den = u128::from(self.fps.den) * 1_000_000;
        let n = (u128::from(now) * u128::from(self.fps.num) / den) as u64;
        if self.last == Some(n) {
            return None;
        }
        self.last = Some(n);
        Some(self.frame_number(n))
    }
    fn size(&self) -> Option<(u32, u32)> {
        Some((self.width, self.height))
    }
    fn describe(&self) -> String {
        "Test pattern".into()
    }
}

/// A flat colour (also the "no signal" picture).
pub struct ColorSource {
    frame: Frame,
    sent: bool,
}

impl ColorSource {
    pub fn new(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        ColorSource {
            frame: Frame::solid(width, height, rgba, 0),
            sent: false,
        }
    }
}

impl VideoSource for ColorSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        if self.sent {
            return None;
        }
        self.sent = true;
        let mut f = self.frame.clone();
        f.pts = now;
        Some(f)
    }
    fn size(&self) -> Option<(u32, u32)> {
        Some((self.frame.width, self.frame.height))
    }
    fn describe(&self) -> String {
        "Colour".into()
    }
}

/// A still picture from a PNG file (slides exported as images, a logo, a "please stand by" card).
pub struct ImageSource {
    frame: Frame,
    sent: bool,
    name: String,
}

impl ImageSource {
    pub fn from_png(bytes: &[u8], name: &str) -> Result<Self, SourceError> {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = dec
            .read_info()
            .map_err(|e| SourceError::Image(e.to_string()))?;
        let mut buf = vec![
            0u8;
            reader
                .output_buffer_size()
                .ok_or_else(|| SourceError::Image("too large".into()))?
        ];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| SourceError::Image(e.to_string()))?;
        let (w, h) = (info.width, info.height);
        let data = &buf[..info.buffer_size()];
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => data.to_vec(),
            png::ColorType::Rgb => data
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::Grayscale => data.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
            png::ColorType::GrayscaleAlpha => data
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Indexed => {
                return Err(SourceError::Image("indexed colour was not expanded".into()))
            }
        };
        Ok(ImageSource {
            frame: Frame::new(w, h, rgba, 0),
            sent: false,
            name: name.into(),
        })
    }

    pub fn from_file(path: &std::path::Path) -> Result<Self, SourceError> {
        let bytes = std::fs::read(path).map_err(|e| SourceError::Image(e.to_string()))?;
        Self::from_png(
            &bytes,
            &path
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into()),
        )
    }
}

impl VideoSource for ImageSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        if self.sent {
            return None;
        }
        self.sent = true;
        let mut f = self.frame.clone();
        f.pts = now;
        Some(f)
    }
    fn size(&self) -> Option<(u32, u32)> {
        Some((self.frame.width, self.frame.height))
    }
    fn describe(&self) -> String {
        self.name.clone()
    }
}

/// Encode a frame as PNG (golden images, thumbnails).
pub fn encode_png(f: &Frame) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, f.width, f.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("png header");
        w.write_image_data(&f.rgba).expect("png data");
    }
    out
}

/// A scripted stand-in for a camera: hands out frames from a list when the clock reaches their
/// time, for tests of sync, delay and re-render.
pub struct ScriptedSource {
    frames: std::collections::VecDeque<Frame>,
    size: Option<(u32, u32)>,
}

impl ScriptedSource {
    pub fn new(frames: Vec<Frame>) -> Self {
        let size = frames.first().map(|f| (f.width, f.height));
        ScriptedSource {
            frames: frames.into(),
            size,
        }
    }
}

impl VideoSource for ScriptedSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        let mut out = None;
        while self.frames.front().is_some_and(|f| f.pts <= now) {
            out = self.frames.pop_front();
        }
        out
    }
    fn size(&self) -> Option<(u32, u32)> {
        self.size
    }
    fn describe(&self) -> String {
        "Scripted".into()
    }
}

// ---- pictures pushed in from outside ----------------------------------------------------------

struct PushSlot {
    frame: Option<Frame>,
    /// The `pts` of the newest picture, for stale detection.
    last_pts: Option<Micros>,
    /// Counts pictures set, so a picture is delivered once.
    seq: u64,
    /// Pictures that came with the time they were captured at, waiting to be shown (only while a
    /// hold is set, see [`PushHandle::set_hold`]): the picture, and its capture time.
    held: std::collections::VecDeque<(Frame, Micros)>,
    /// A picture with a capture time has been set at some point (a source whose pictures are not
    /// timed is never held).
    timed: bool,
    hold_us: Micros,
    tolerance_us: Micros,
}

/// Pictures kept waiting for their time: at least this many (400 ms at 30 a second)...
const HOLD_MIN_PICTURES: usize = 12;
/// ...and more while they fit in this much memory (the person's "Mic delay" below zero holds the
/// pictures up to 300 ms longer than the sound needs), at most [`HOLD_MAX_PICTURES`].
const HOLD_BUDGET_BYTES: usize = 200 << 20;
const HOLD_MAX_PICTURES: usize = 60;

fn hold_limit(f: &Frame) -> usize {
    (HOLD_BUDGET_BYTES / f.rgba.len().max(1)).clamp(HOLD_MIN_PICTURES, HOLD_MAX_PICTURES)
}

/// A source fed from outside (a phone's camera, a capture API the engine does not own): the
/// owner keeps a [`PushHandle`] and sets pictures from any thread; the engine polls the newest.
pub struct PushSource {
    slot: std::sync::Arc<std::sync::Mutex<PushSlot>>,
    seen: u64,
    name: String,
}

/// The sending end of a [`PushSource`]; cloneable, usable from any thread.
#[derive(Clone)]
pub struct PushHandle {
    slot: std::sync::Arc<std::sync::Mutex<PushSlot>>,
}

impl PushSource {
    pub fn new(name: &str) -> (PushSource, PushHandle) {
        let slot = std::sync::Arc::new(std::sync::Mutex::new(PushSlot {
            frame: None,
            last_pts: None,
            seq: 0,
            held: Default::default(),
            timed: false,
            hold_us: 0,
            tolerance_us: 0,
        }));
        (
            PushSource {
                slot: slot.clone(),
                seen: 0,
                name: name.into(),
            },
            PushHandle { slot },
        )
    }
}

impl PushHandle {
    /// Set the newest picture (any size; an older unread one is replaced). Its `pts` should be on
    /// the show clock; recordings stamp the file with it.
    pub fn set_frame(&self, f: Frame) {
        if let Ok(mut s) = self.slot.lock() {
            let at = f.pts;
            Self::put(&mut s, f, at);
        }
    }

    /// As [`set_frame`](Self::set_frame) for a picture that was captured at `captured` (show
    /// clock) and reached the engine at `f.pts`, later. While a hold is set (see
    /// [`set_hold`](Self::set_hold)) such a picture is shown when it is `hold` old, not on arrival.
    pub fn set_frame_captured(&self, f: Frame, captured: Micros) {
        if let Ok(mut s) = self.slot.lock() {
            s.timed = true;
            let at = captured.min(f.pts);
            Self::put(&mut s, f, at);
        }
    }

    fn put(s: &mut PushSlot, f: Frame, captured: Micros) {
        s.last_pts = Some(f.pts);
        s.seq += 1;
        if s.hold_us > 0 && s.timed {
            s.held.push_back((f.clone(), captured));
            let limit = hold_limit(&f);
            while s.held.len() > limit {
                s.held.pop_front();
            }
        }
        s.frame = Some(f);
    }

    /// Show timed pictures `hold_us` after they were captured (never before they arrive), within
    /// `tolerance_us` either way: the picture whose time is nearest the tick's is the one shown.
    /// This is what lines the picture up with sound that reaches the engine later than the
    /// picture does (a microphone's buffer against a camera's frame): the picture waits the
    /// difference. 0 shows every picture as soon as it arrives. Pictures that were not given a
    /// capture time are never held.
    pub fn set_hold(&self, hold_us: Micros, tolerance_us: Micros) {
        if let Ok(mut s) = self.slot.lock() {
            if hold_us == 0 {
                s.held.clear();
            }
            s.hold_us = hold_us;
            s.tolerance_us = tolerance_us;
        }
    }

    /// How old each picture waiting for its time is at `now` (since it was captured), oldest first
    /// (for the diary).
    pub fn held_ages_us(&self, now: Micros) -> Vec<Micros> {
        self.slot.lock().map_or(vec![], |s| {
            s.held
                .iter()
                .map(|(_, cap)| now.saturating_sub(*cap))
                .collect()
        })
    }

    /// Whether pictures are being held for their time right now (a hold is set and the source's
    /// pictures carry capture times).
    pub fn holding(&self) -> bool {
        self.slot.lock().is_ok_and(|s| s.hold_us > 0 && s.timed)
    }

    /// The newest picture that arrived, held or not: what the operator's own view shows, which is
    /// never made to wait for sound (see `Engine::set_fresh_view`).
    pub fn newest(&self) -> Option<Frame> {
        self.slot.lock().ok()?.frame.clone()
    }

    /// The hold in force (see [`set_hold`](Self::set_hold)).
    pub fn hold_us(&self) -> Micros {
        self.slot.lock().map_or(0, |s| s.hold_us)
    }

    /// How long ago (on the show clock) the newest picture was stamped: `None` before any. A
    /// phone that stopped sending shows as an age that keeps growing; the program keeps showing
    /// its last picture, and the host decides when to call it stale.
    pub fn age_us(&self, now: Micros) -> Option<Micros> {
        self.slot
            .lock()
            .ok()?
            .last_pts
            .map(|p| now.saturating_sub(p))
    }

    /// How many pictures have been set.
    pub fn count(&self) -> u64 {
        self.slot.lock().map_or(0, |s| s.seq)
    }
}

impl VideoSource for PushSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        let mut s = self.slot.lock().ok()?;
        if s.hold_us > 0 && s.timed {
            // The newest picture whose time has come: captured `hold` ago (less the tolerance),
            // and not before it arrived. Older ones are dropped with it.
            self.seen = s.seq;
            let (hold, tol) = (s.hold_us, s.tolerance_us);
            let due = |f: &Frame, cap: Micros| f.pts.max(cap + hold).saturating_sub(tol) <= now;
            let n = s.held.iter().take_while(|(f, cap)| due(f, *cap)).count();
            if n == 0 {
                return None;
            }
            let (mut f, cap) = s.held.drain(..n).next_back()?;
            // Stamped with the time its content belongs at on the show clock.
            f.pts = f.pts.max(cap + hold);
            return Some(f);
        }
        if s.seq == self.seen {
            return None;
        }
        self.seen = s.seq;
        s.frame.clone()
    }
    fn size(&self) -> Option<(u32, u32)> {
        self.slot
            .lock()
            .ok()?
            .frame
            .as_ref()
            .map(|f| (f.width, f.height))
    }
    fn describe(&self) -> String {
        self.name.clone()
    }
}

/// A source polled on its own thread, for one whose `poll` can block (a camera that waits for its
/// next picture, a network feed): the engine's tick then never waits for it. `poll` returns the
/// newest picture the thread has produced since the last call.
pub struct ThreadedSource {
    slot: std::sync::Arc<std::sync::Mutex<ThreadedSlot>>,
    now: std::sync::Arc<std::sync::atomic::AtomicU64>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    name: String,
}

#[derive(Default)]
struct ThreadedSlot {
    frame: Option<Frame>,
    size: Option<(u32, u32)>,
}

impl ThreadedSource {
    pub fn new(mut inner: Box<dyn VideoSource>) -> ThreadedSource {
        use std::sync::atomic::Ordering;
        use std::sync::{atomic::AtomicBool, atomic::AtomicU64, Arc, Mutex};
        let slot = Arc::new(Mutex::new(ThreadedSlot::default()));
        let now = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let name = inner.describe();
        let (s2, n2, st2) = (slot.clone(), now.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("studio-source-poll".into())
            .spawn(move || {
                // Not background priority: this thread is the live picture (and a clip's health,
                // which holds the show's clock for it): starved, a clip stays "preparing".
                while !st2.load(Ordering::SeqCst) {
                    let f = inner.poll(n2.load(Ordering::SeqCst));
                    let size = inner.size();
                    let got = f.is_some();
                    {
                        let mut s = s2.lock().unwrap_or_else(|e| e.into_inner());
                        if f.is_some() {
                            s.frame = f;
                        }
                        s.size = size;
                    }
                    if !got {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                }
            })
            .expect("a thread can be spawned");
        ThreadedSource {
            slot,
            now,
            stop,
            thread: Some(thread),
            name,
        }
    }
}

impl VideoSource for ThreadedSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        self.now.store(now, std::sync::atomic::Ordering::SeqCst);
        self.slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .frame
            .take()
    }
    fn size(&self) -> Option<(u32, u32)> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).size
    }
    fn describe(&self) -> String {
        self.name.clone()
    }
}

impl Drop for ThreadedSource {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
