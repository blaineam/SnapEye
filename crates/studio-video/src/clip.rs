//! A video clip played on a cue (a bumper, a sermon clip, a walk-in loop, a countdown): its
//! pictures and its sound, decoded on threads of their own and served by position.
//!
//! The audio engine is the clock. It asks [`ClipAudio`] for sound by sample position (the
//! `ClipAudioSource` trait in `studio_core::audio_track`), and the host tells [`ClipVideo`] the
//! position the sound has reached with [`ClipVideo::follow`]; the picture shown is the decoded
//! frame at that position, dropping or repeating frames as needed, so the two cannot drift. A clip
//! with no sound can be driven by a [`ClipTimeline`] instead.
//!
//! Decoding happens behind small windows: the decoder runs ahead of the position into a bounded
//! queue, and a jump (a seek, or a loop wrapping) outside the window restarts the decoder there.
//! Nothing on the tick or the audio thread ever waits for a decoder: a read that is not ready
//! yet is a short read (sound) or the previous picture (video).
//!
//! The decoders themselves are platform code behind [`VideoDecoder`] and [`AudioDecoder`]:
//! GStreamer on macOS and Linux (`clip_gst`), Media Foundation on Windows, and the app's own
//! reader on Apple platforms.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use studio_core::audio_track::ClipAudioSource;
use studio_core::time::Micros;

use crate::frame::Frame;
use crate::sources::{SourceError, VideoSource};

/// What a clip is, for the media pool and for the host.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipInfo {
    pub duration_us: Micros,
    pub width: u32,
    pub height: u32,
    /// Pictures per second (the nominal rate for a clip of variable rate).
    pub fps: f64,
    pub has_video: bool,
    pub has_audio: bool,
    /// Degrees the picture is turned by metadata (0, 90, 180 or 270), already applied by the
    /// decoders that can.
    pub rotation: u16,
}

/// Decodes a clip's pictures in order. Pictures carry their time in the clip (`pts`).
pub trait VideoDecoder: Send {
    /// Continue from the picture at or just before `to_us`.
    fn seek(&mut self, to_us: Micros);
    /// The next picture, or `None` at the end of the clip.
    fn next(&mut self) -> Option<Frame>;
}

/// Decodes a clip's sound in order, as 48 kHz stereo interleaved float.
pub trait AudioDecoder: Send {
    /// Continue from sample frame `frame`.
    fn seek(&mut self, frame: u64);
    /// The next run of sound (a whole number of stereo frames), or `None` at the end.
    fn next(&mut self) -> Option<Vec<f32>>;
}

/// How many pictures the decoder keeps ready ahead of the position.
const VIDEO_AHEAD: usize = 12;
/// A seek is made when the position is further than this beyond what has been decoded.
const VIDEO_REACH_US: Micros = 1_500_000;
/// Pictures the spare decoder keeps ready at the head (loop start / cue point).
const VIDEO_HEAD: usize = 8;
/// A jump this far past the newest head picture still counts as a hit.
const VIDEO_HEAD_SLACK_US: Micros = 80_000;
/// Sound the spare decoder keeps ready at the head: 0.5 s at 48 kHz.
const AUDIO_HEAD: usize = 24_000;
/// Sound kept ready ahead of the position: 1.5 s at 48 kHz.
const AUDIO_AHEAD: usize = 72_000;
/// Sound kept behind the position, so a read that steps back a little does not seek.
const AUDIO_BEHIND: usize = 4_800;

/// Run a decoder call so that a panic inside it ends that clip's decoding (as the end of the
/// file, with the reason logged) instead of killing the thread that reads the clip.
fn guarded<T: Default>(what: &str, f: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(_) => {
            eprintln!("studio: the clip's {what} decoder panicked; the clip stops");
            T::default()
        }
    }
}

// ---- pictures ---------------------------------------------------------------------------------

struct VState {
    /// Decoded pictures, in order of `pts`.
    frames: VecDeque<Frame>,
    /// Where the next decode will come from, when it must jump there first.
    seek_to: Option<Micros>,
    /// Changes at every seek, so a picture decoded for the old position is thrown away.
    epoch: u64,
    eof: bool,
    stop: bool,
    /// The newest position asked for.
    want: Micros,
    /// The head cache: pictures decoded by the spare decoder from `head_at`, kept ready so a loop
    /// wrap or a jump back to the cue point shows its picture at once.
    head: VecDeque<Frame>,
    head_at: Micros,
    head_seek: bool,
    head_eof: bool,
    head_epoch: u64,
    /// The head was taken as the new window: the two threads swap their decoders.
    swap: bool,
    to_main: Option<Box<dyn VideoDecoder>>,
    to_head: Option<Box<dyn VideoDecoder>>,
}

/// A clip's pictures, decoded ahead of the position on their own thread.
pub struct ClipVideo {
    shared: Arc<(Mutex<VState>, Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
    head_thread: Option<std::thread::JoinHandle<()>>,
    info: ClipInfo,
    last_pts: Option<Micros>,
    fit: Option<(u32, u32)>,
}

impl ClipVideo {
    /// Start decoding at the beginning of the clip, so the first picture is ready when asked for.
    pub fn new(dec: Box<dyn VideoDecoder>, info: ClipInfo, fit: Option<(u32, u32)>) -> ClipVideo {
        Self::with_spare(dec, None, info, fit)
    }

    /// As [`ClipVideo::new`], with a second decoder of the same file that keeps the start of the
    /// clip (or the point given to [`ClipVideo::prime`]) decoded, so a jump back there is seamless.
    pub fn with_spare(
        mut dec: Box<dyn VideoDecoder>,
        spare: Option<Box<dyn VideoDecoder>>,
        info: ClipInfo,
        fit: Option<(u32, u32)>,
    ) -> ClipVideo {
        let shared = Arc::new((
            Mutex::new(VState {
                frames: VecDeque::new(),
                seek_to: None,
                epoch: 0,
                eof: false,
                stop: false,
                want: 0,
                head: VecDeque::new(),
                head_at: 0,
                head_seek: true,
                head_eof: false,
                head_epoch: 0,
                swap: false,
                to_main: None,
                to_head: None,
            }),
            Condvar::new(),
        ));
        let s2 = shared.clone();
        let thread = std::thread::Builder::new()
            .name("studio-clip-video".into())
            .spawn(move || {
                let (lock, cv) = &*s2;
                loop {
                    // Wait for something to do: a swap, a seek, or room for another picture.
                    let (epoch, jump) = {
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if st.stop {
                                return;
                            }
                            if st.swap {
                                // The head became the window: take over the spare decoder (it is
                                // positioned right after the head), and give it ours to refill
                                // the head with.
                                while st.to_main.is_none() {
                                    if st.stop {
                                        return;
                                    }
                                    st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                                }
                                let newdec = st.to_main.take().expect("handed over");
                                st.to_head = Some(std::mem::replace(&mut dec, newdec));
                                st.swap = false;
                                cv.notify_all();
                                continue;
                            }
                            if st.seek_to.is_some() || (!st.eof && st.frames.len() < VIDEO_AHEAD) {
                                break;
                            }
                            st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                        }
                        (st.epoch, st.seek_to.take())
                    };
                    if let Some(t) = jump {
                        guarded("video", || dec.seek(t));
                    }
                    let f = guarded("video", || dec.next());
                    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if st.epoch != epoch {
                        continue; // a seek came in while decoding: this picture is stale
                    }
                    match f {
                        Some(f) => st.frames.push_back(f),
                        None => st.eof = true,
                    }
                    cv.notify_all(); // the head thread waits for the window to fill
                }
            })
            .expect("a thread can be spawned");
        // The head: its own thread, so refilling it (starting a decoder takes a while) never holds
        // up the window.
        let head_thread = spare.map(|mut spare| {
            let s3 = shared.clone();
            std::thread::Builder::new()
                .name("studio-clip-video-head".into())
                .spawn(move || {
                    let (lock, cv) = &*s3;
                    loop {
                        let (epoch, jump) = {
                            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                            loop {
                                if st.stop {
                                    return;
                                }
                                if st.swap && st.to_main.is_none() {
                                    st.to_main = Some(spare);
                                    cv.notify_all();
                                    while st.to_head.is_none() {
                                        if st.stop {
                                            return;
                                        }
                                        st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                                    }
                                    spare = st.to_head.take().expect("handed back");
                                    st.head.clear();
                                    st.head_seek = true;
                                    st.head_eof = false;
                                    st.head_epoch += 1;
                                    continue;
                                }
                                if !st.swap
                                    && (st.eof || st.frames.len() >= VIDEO_AHEAD)
                                    && !st.head_eof
                                    && st.head.len() < VIDEO_HEAD
                                {
                                    let jump = st.head_seek.then_some(st.head_at);
                                    st.head_seek = false;
                                    break (st.head_epoch, jump);
                                }
                                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                            }
                        };
                        if let Some(t) = jump {
                            guarded("video", || spare.seek(t));
                        }
                        let f = guarded("video", || spare.next());
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        if st.swap {
                            // The head became the window while this picture was decoded: it is
                            // the next picture of the window.
                            match f {
                                Some(f) => st.frames.push_back(f),
                                None => st.eof = true,
                            }
                            cv.notify_all();
                        } else if st.head_epoch == epoch {
                            match f {
                                Some(f) => st.head.push_back(f),
                                None => st.head_eof = true,
                            }
                        }
                    }
                })
                .expect("a thread can be spawned")
        });
        ClipVideo {
            shared,
            thread: Some(thread),
            head_thread,
            info,
            last_pts: None,
            fit,
        }
    }

    pub fn info(&self) -> &ClipInfo {
        &self.info
    }

    /// The picture for clip position `pos_us`, or `None` if that picture has already been
    /// returned or none is ready (the caller keeps showing the last one). Never waits.
    pub fn frame_at(&mut self, pos_us: Micros) -> Option<Frame> {
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.want = pos_us;
        let first = st.frames.front().map(|f| f.pts);
        let last = st.frames.back().map(|f| f.pts);
        // Outside what has been decoded (before it, or too far past it): decode from here.
        let outside = match (first, last) {
            (Some(a), Some(b)) => pos_us < a || (pos_us > b + VIDEO_REACH_US && !st.eof),
            _ => false,
        };
        let head_hit = outside
            && !st.swap
            && match (st.head.front(), st.head.back()) {
                (Some(a), Some(b)) => a.pts <= pos_us && pos_us <= b.pts + VIDEO_HEAD_SLACK_US,
                _ => false,
            };
        if head_hit {
            // The spare decoder has this stretch ready: it becomes the window.
            st.frames = std::mem::take(&mut st.head);
            st.eof = st.head_eof;
            st.seek_to = None;
            st.epoch += 1;
            st.swap = true;
            self.last_pts = None;
            cv.notify_all();
        } else if outside {
            st.frames.clear();
            st.seek_to = Some(pos_us);
            st.epoch += 1;
            st.eof = false;
            self.last_pts = None;
            cv.notify_all();
            return None;
        }
        // Everything older than the newest picture at or before the position goes.
        let mut take = None;
        while st.frames.len() > 1 && st.frames[1].pts <= pos_us {
            st.frames.pop_front();
            take = Some(());
        }
        if take.is_some() {
            cv.notify_all(); // room for the decoder
        }
        let f = st.frames.front()?.clone();
        if f.pts > pos_us || self.last_pts == Some(f.pts) {
            return None;
        }
        self.last_pts = Some(f.pts);
        drop(st);
        Some(match self.fit {
            Some((w, h)) if (f.width, f.height) != (w, h) => fit_into(&f, w, h),
            _ => f,
        })
    }

    /// Keep the stretch from `pos_us` decoded in the spare decoder (a loop's start point, a cue
    /// point), so a jump there shows its picture at once. The start of the clip is primed already.
    pub fn prime(&self, pos_us: Micros) {
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if st.head_at.abs_diff(pos_us) < 20_000 && !st.head_seek {
            return;
        }
        st.head.clear();
        st.head_at = pos_us;
        st.head_seek = true;
        st.head_eof = false;
        st.head_epoch += 1;
        cv.notify_all();
    }

    /// Whether the head (the start of the clip, or the primed point) is decoded and waiting.
    pub fn head_ready(&self) -> bool {
        let st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        st.head.len() >= VIDEO_HEAD || st.head_eof
    }

    /// Blocks until a picture is ready (for tests and for arming a cue), or `ms` pass.
    pub fn wait_ready(&self, ms: u64) -> bool {
        let (lock, cv) = &*self.shared;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        while st.frames.is_empty() && !st.eof {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            st = cv
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        !st.frames.is_empty()
    }

    /// Pictures decoded and waiting.
    pub fn buffered(&self) -> usize {
        self.shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .frames
            .len()
    }
}

impl Drop for ClipVideo {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.shared;
            lock.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
            cv.notify_all();
        }
        for t in [self.thread.take(), self.head_thread.take()]
            .into_iter()
            .flatten()
        {
            let _ = t.join();
        }
    }
}

/// A picture scaled to fit inside `w` x `h` keeping its proportions, centred, with clear bars.
pub fn fit_into(f: &Frame, w: u32, h: u32) -> Frame {
    let k = (w as f32 / f.width as f32).min(h as f32 / f.height as f32);
    let (sw, sh) = (
        ((f.width as f32 * k).round() as u32).max(1),
        ((f.height as f32 * k).round() as u32).max(1),
    );
    let scaled = f.scaled(sw.min(w), sh.min(h));
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let (ox, oy) = ((w - scaled.width) / 2, (h - scaled.height) / 2);
    for y in 0..scaled.height as usize {
        let src = y * scaled.width as usize * 4;
        let dst = ((oy as usize + y) * w as usize + ox as usize) * 4;
        out[dst..dst + scaled.width as usize * 4]
            .copy_from_slice(&scaled.rgba[src..src + scaled.width as usize * 4]);
    }
    Frame::new(w, h, out, f.pts)
}

// ---- sound ------------------------------------------------------------------------------------

struct AState {
    /// Decoded sound from sample frame `base`.
    samples: VecDeque<f32>,
    base: u64,
    seek_to: Option<u64>,
    epoch: u64,
    eof: bool,
    stop: bool,
    /// Where decoding has got to (the frame after the last decoded).
    end: u64,
    /// The head cache: sound decoded by the spare decoder from `head_at`.
    head: VecDeque<f32>,
    head_at: u64,
    head_seek: bool,
    head_eof: bool,
    head_epoch: u64,
    swap: bool,
    /// The last of the window before a head swap, so a read just behind the new position (a
    /// crossfade tail at a loop wrap) is still served.
    prev: Vec<f32>,
    prev_base: u64,
    to_main: Option<Box<dyn AudioDecoder>>,
    to_head: Option<Box<dyn AudioDecoder>>,
}

/// A clip's sound, decoded ahead of the position on its own thread.
pub struct ClipAudio {
    shared: Arc<(Mutex<AState>, Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
    head_thread: Option<std::thread::JoinHandle<()>>,
    duration_frames: u64,
}

impl ClipAudio {
    pub fn new(dec: Box<dyn AudioDecoder>, duration_frames: u64) -> ClipAudio {
        Self::with_spare(dec, None, duration_frames)
    }

    /// As [`ClipAudio::new`], with a second decoder that keeps the start of the clip (or the
    /// point given to [`ClipAudio::prime`]) decoded, so a jump back there is seamless.
    pub fn with_spare(
        mut dec: Box<dyn AudioDecoder>,
        spare: Option<Box<dyn AudioDecoder>>,
        duration_frames: u64,
    ) -> ClipAudio {
        let shared = Arc::new((
            Mutex::new(AState {
                samples: VecDeque::new(),
                base: 0,
                seek_to: None,
                epoch: 0,
                eof: false,
                stop: false,
                end: 0,
                head: VecDeque::new(),
                head_at: 0,
                head_seek: true,
                head_eof: false,
                head_epoch: 0,
                swap: false,
                prev: Vec::new(),
                prev_base: 0,
                to_main: None,
                to_head: None,
            }),
            Condvar::new(),
        ));
        let s2 = shared.clone();
        let thread = std::thread::Builder::new()
            .name("studio-clip-audio".into())
            .spawn(move || {
                let (lock, cv) = &*s2;
                loop {
                    let (epoch, jump) = {
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if st.stop {
                                return;
                            }
                            if st.swap {
                                while st.to_main.is_none() {
                                    if st.stop {
                                        return;
                                    }
                                    st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                                }
                                let newdec = st.to_main.take().expect("handed over");
                                st.to_head = Some(std::mem::replace(&mut dec, newdec));
                                st.swap = false;
                                cv.notify_all();
                                continue;
                            }
                            if st.seek_to.is_some()
                                || (!st.eof && st.samples.len() / 2 < AUDIO_AHEAD)
                            {
                                break;
                            }
                            st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                        }
                        (st.epoch, st.seek_to.take())
                    };
                    if let Some(f) = jump {
                        guarded("audio", || dec.seek(f));
                    }
                    let chunk = guarded("audio", || dec.next());
                    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if st.epoch != epoch {
                        continue;
                    }
                    match chunk {
                        Some(c) => {
                            st.end += (c.len() / 2) as u64;
                            st.samples.extend(c);
                        }
                        None => st.eof = true,
                    }
                    cv.notify_all(); // the head thread waits for the window to fill
                }
            })
            .expect("a thread can be spawned");
        let head_thread = spare.map(|mut spare| {
            let s3 = shared.clone();
            std::thread::Builder::new()
                .name("studio-clip-audio-head".into())
                .spawn(move || {
                    let (lock, cv) = &*s3;
                    loop {
                        let (epoch, jump) = {
                            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                            loop {
                                if st.stop {
                                    return;
                                }
                                if st.swap && st.to_main.is_none() {
                                    st.to_main = Some(spare);
                                    cv.notify_all();
                                    while st.to_head.is_none() {
                                        if st.stop {
                                            return;
                                        }
                                        st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                                    }
                                    spare = st.to_head.take().expect("handed back");
                                    st.head.clear();
                                    st.head_seek = true;
                                    st.head_eof = false;
                                    st.head_epoch += 1;
                                    continue;
                                }
                                if !st.swap
                                    && (st.eof || st.samples.len() / 2 >= AUDIO_AHEAD)
                                    && !st.head_eof
                                    && st.head.len() / 2 < AUDIO_HEAD
                                {
                                    let jump = st.head_seek.then_some(st.head_at);
                                    st.head_seek = false;
                                    break (st.head_epoch, jump);
                                }
                                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                            }
                        };
                        if let Some(f) = jump {
                            guarded("audio", || spare.seek(f));
                        }
                        let chunk = guarded("audio", || spare.next());
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        if st.swap {
                            match chunk {
                                Some(c) => {
                                    st.end += (c.len() / 2) as u64;
                                    st.samples.extend(c);
                                }
                                None => st.eof = true,
                            }
                            cv.notify_all();
                        } else if st.head_epoch == epoch {
                            match chunk {
                                Some(c) => st.head.extend(c),
                                None => st.head_eof = true,
                            }
                        }
                    }
                })
                .expect("a thread can be spawned")
        });
        ClipAudio {
            shared,
            thread: Some(thread),
            head_thread,
            duration_frames,
        }
    }

    /// Keep the sound from sample frame `frame` decoded in the spare decoder (a loop's start
    /// point), so a jump there plays at once. The start of the clip is primed already.
    pub fn prime(&self, frame: u64) {
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if st.head_at == frame && !st.head_seek {
            return;
        }
        st.head.clear();
        st.head_at = frame;
        st.head_seek = true;
        st.head_eof = false;
        st.head_epoch += 1;
        cv.notify_all();
    }

    /// Whether the head (the start of the clip, or the primed point) is decoded and waiting.
    pub fn head_ready(&self) -> bool {
        let st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        st.head.len() / 2 >= AUDIO_HEAD || st.head_eof
    }

    /// Blocks until `frames` sample frames are ready from the start, for tests and arming.
    pub fn wait_ready(&self, frames: usize, ms: u64) -> bool {
        let (lock, cv) = &*self.shared;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        while st.samples.len() / 2 < frames && !st.eof {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            st = cv
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        st.samples.len() / 2 >= frames
    }
}

impl ClipAudioSource for ClipAudio {
    fn read(&mut self, start_frame: u64, out: &mut [f32]) -> usize {
        let want = out.len() / 2;
        let (lock, cv) = &*self.shared;
        let Ok(mut st) = lock.try_lock() else {
            return 0; // the decoder holds the lock for an instant: a short read, not a wait
        };
        let have_from = st.base;
        let have_to = st.base + (st.samples.len() / 2) as u64;
        let head_to = st.head_at + (st.head.len() / 2) as u64;
        if (start_frame < have_from || start_frame > have_to + 24_000)
            && !st.swap
            && start_frame >= st.head_at
            && start_frame < head_to
        {
            // The spare decoder has this stretch ready: it becomes the window. The end of the old
            // window stays readable for a moment (a crossfade tail).
            let keep_from = have_to.saturating_sub(AUDIO_BEHIND as u64).max(have_from);
            let skip = ((keep_from - have_from) * 2) as usize;
            st.prev = st.samples.iter().skip(skip).copied().collect();
            st.prev_base = keep_from;
            st.samples = std::mem::take(&mut st.head);
            st.base = st.head_at;
            st.end = head_to;
            st.eof = st.head_eof;
            st.seek_to = None;
            st.epoch += 1;
            st.swap = true;
            cv.notify_all();
        } else if start_frame < have_from || start_frame > have_to + 24_000 {
            // Just behind a swap: the last of the old window.
            let pb = st.prev_base;
            let pe = pb + (st.prev.len() / 2) as u64;
            if start_frame >= pb && start_frame < pe {
                let n = ((pe - start_frame) as usize).min(want);
                let from = ((start_frame - pb) * 2) as usize;
                out[..n * 2].copy_from_slice(&st.prev[from..from + n * 2]);
                return n;
            }
            // A jump: decode from there. Nothing to play until it arrives.
            st.samples.clear();
            st.base = start_frame;
            st.end = start_frame;
            st.seek_to = Some(start_frame);
            st.epoch += 1;
            st.eof = false;
            cv.notify_all();
            return 0;
        }
        // Throw away what is behind the position (keeping a little for a small step back).
        let drop_to = start_frame.saturating_sub(AUDIO_BEHIND as u64).max(st.base);
        // (The decoder may not have produced up to the position yet: drop only what there is.)
        let drop_frames = ((drop_to - st.base) as usize).min(st.samples.len() / 2);
        if drop_frames > 0 {
            st.samples.drain(..drop_frames * 2);
            st.base += drop_frames as u64;
            cv.notify_all(); // room for the decoder
        }
        let skip = start_frame.saturating_sub(st.base) as usize;
        let avail = (st.samples.len() / 2).saturating_sub(skip);
        let n = avail.min(want);
        for (i, v) in st.samples.iter().skip(skip * 2).take(n * 2).enumerate() {
            out[i] = *v;
        }
        n
    }

    fn duration_frames(&self) -> u64 {
        self.duration_frames
    }
}

impl Drop for ClipAudio {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.shared;
            lock.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
            cv.notify_all();
        }
        for t in [self.thread.take(), self.head_thread.take()]
            .into_iter()
            .flatten()
        {
            let _ = t.join();
        }
    }
}

// ---- the source -------------------------------------------------------------------------------

/// A [`VideoSource`] that shows a clip at the position it is told: the host calls
/// [`ClipPosition::set`] each tick with the position the audio reports (or a [`ClipTimeline`]).
pub struct ClipSource {
    video: ClipVideo,
    pos: Arc<ClipPosition>,
    name: String,
}

/// The position a clip's picture follows, shared between the host and the source.
#[derive(Default)]
pub struct ClipPosition {
    pos_us: AtomicU64,
    /// Whether the clip's picture is wanted at all (a clip that is not playing or armed shows
    /// nothing new).
    active: AtomicBool,
}

impl ClipPosition {
    /// Set the clip position and whether the clip is on.
    pub fn set(&self, pos_us: Micros, active: bool) {
        self.pos_us.store(pos_us, Ordering::SeqCst);
        self.active.store(active, Ordering::SeqCst);
    }
    pub fn get(&self) -> Micros {
        self.pos_us.load(Ordering::SeqCst)
    }
}

impl ClipSource {
    pub fn new(video: ClipVideo, name: &str) -> (ClipSource, Arc<ClipPosition>) {
        let pos = Arc::new(ClipPosition::default());
        (
            ClipSource {
                video,
                pos: pos.clone(),
                name: name.into(),
            },
            pos,
        )
    }

    pub fn video(&self) -> &ClipVideo {
        &self.video
    }
}

impl VideoSource for ClipSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        let mut f = self.video.frame_at(self.pos.get())?;
        f.pts = now; // the picture belongs to the show clock from now
        Some(f)
    }
    fn size(&self) -> Option<(u32, u32)> {
        let i = self.video.info();
        Some((i.width, i.height))
    }
    fn describe(&self) -> String {
        self.name.clone()
    }
}

// ---- a clock for a clip with no sound ---------------------------------------------------------

/// Where a clip is on the show clock when nothing else (the audio) keeps time: play, pause, seek,
/// loop, start and end points.
#[derive(Clone, Debug)]
pub struct ClipTimeline {
    /// `Some((show_time, clip_position))` while playing.
    playing: Option<(Micros, Micros)>,
    held: Micros,
    pub start_at: Micros,
    pub end_at: Option<Micros>,
    pub looping: bool,
    duration: Micros,
}

impl ClipTimeline {
    pub fn new(duration_us: Micros) -> Self {
        ClipTimeline {
            playing: None,
            held: 0,
            start_at: 0,
            end_at: None,
            looping: false,
            duration: duration_us,
        }
    }

    fn end(&self) -> Micros {
        self.end_at
            .unwrap_or(self.duration)
            .min(self.duration)
            .max(self.start_at + 1)
    }

    pub fn play(&mut self, now: Micros) {
        if self.playing.is_none() {
            let p = if self.held >= self.end() {
                self.start_at
            } else {
                self.held
            };
            self.playing = Some((now, p));
        }
    }

    pub fn pause(&mut self, now: Micros) {
        if self.playing.is_some() {
            self.held = self.position(now);
            self.playing = None;
        }
    }

    /// Back to the start point, stopped.
    pub fn stop(&mut self) {
        self.playing = None;
        self.held = self.start_at;
    }

    pub fn seek(&mut self, now: Micros, to: Micros) {
        let to = to.clamp(self.start_at, self.end());
        if self.playing.is_some() {
            self.playing = Some((now, to));
        }
        self.held = to;
    }

    pub fn is_playing(&self, now: Micros) -> bool {
        self.playing.is_some() && !self.ended(now)
    }

    /// Has a clip that does not loop reached its end point?
    pub fn ended(&self, now: Micros) -> bool {
        match self.playing {
            Some((t0, p0)) => !self.looping && p0 + now.saturating_sub(t0) >= self.end(),
            None => false,
        }
    }

    /// The position in the clip at show time `now`.
    pub fn position(&self, now: Micros) -> Micros {
        match self.playing {
            None => self.held,
            Some((t0, p0)) => {
                let raw = p0 + now.saturating_sub(t0);
                let end = self.end();
                if raw < end {
                    raw
                } else if self.looping {
                    self.start_at + (raw - self.start_at) % (end - self.start_at)
                } else {
                    end
                }
            }
        }
    }
}

// ---- opening a clip ---------------------------------------------------------------------------

/// What opening a clip gives: what it is, and its decoders.
pub struct ClipParts {
    pub info: ClipInfo,
    pub video: Option<Box<dyn VideoDecoder>>,
    pub audio: Option<Box<dyn AudioDecoder>>,
}

/// An opened clip, ready to be played on a cue.
pub struct Clip {
    pub info: ClipInfo,
    pub video: Option<ClipVideo>,
    pub audio: Option<ClipAudio>,
}

impl Clip {
    pub fn from_parts(parts: ClipParts, fit: Option<(u32, u32)>) -> Clip {
        Self::from_parts_with_spare(parts, None, fit)
    }

    /// As [`Clip::from_parts`], with a second set of decoders of the same file that keep the start
    /// of the clip ready, so a loop wrap or a jump back to the start is seamless.
    pub fn from_parts_with_spare(
        parts: ClipParts,
        spare: Option<ClipParts>,
        fit: Option<(u32, u32)>,
    ) -> Clip {
        let frames = (parts.info.duration_us as u128 * 48_000 / 1_000_000) as u64;
        let (sv, sa) = spare.map_or((None, None), |s| (s.video, s.audio));
        Clip {
            video: parts
                .video
                .map(|d| ClipVideo::with_spare(d, sv, parts.info.clone(), fit)),
            audio: parts.audio.map(|d| ClipAudio::with_spare(d, sa, frames)),
            info: parts.info,
        }
    }

    /// Open a file with the platform's decoder.
    pub fn open(path: &Path, fit: Option<(u32, u32)>) -> Result<Clip, SourceError> {
        let parts = open_parts(path)?;
        // The spare decoders are for the loop wrap; if they cannot be opened the clip still plays.
        let spare = open_parts(path).ok();
        Ok(Clip::from_parts_with_spare(parts, spare, fit))
    }
}

/// Open a file's decoders with the platform's decoder.
pub fn open_parts(path: &Path) -> Result<ClipParts, SourceError> {
    #[cfg(not(windows))]
    {
        // The app's own decoder (AVAssetReader), when it registered one for clips.
        if let Some(r) = crate::callbacks::open_clip(path) {
            return r;
        }
        crate::clip_gst::open(path)
    }
    #[cfg(windows)]
    {
        crate::clip_win::open(path)
    }
}

/// What a file is (for the media pool), without decoding it.
pub fn probe(path: &Path) -> Result<ClipInfo, SourceError> {
    #[cfg(not(windows))]
    {
        if let Some(r) = crate::callbacks::open_clip(path) {
            return r.map(|p| p.info);
        }
        crate::clip_gst::probe(path).map(|(i, _)| i)
    }
    #[cfg(windows)]
    {
        crate::clip_win::open(path).map(|p| p.info)
    }
}

/// One picture of a clip (for the media pool), at most `max_w` wide.
pub fn thumbnail(path: &Path, at_us: Micros, max_w: u32) -> Result<Frame, SourceError> {
    #[cfg(not(windows))]
    {
        if crate::callbacks::clip_reader_callbacks().is_some()
            && crate::callbacks::reader_callbacks().is_some()
        {
            return thumbnail_from(open_parts(path)?, at_us, max_w);
        }
        crate::clip_gst::thumbnail(path, at_us, max_w)
    }
    #[cfg(windows)]
    {
        crate::clip_win::thumbnail(path, at_us, max_w)
    }
}

/// One picture from opened decoders, at most `max_w` wide.
pub fn thumbnail_from(parts: ClipParts, at_us: Micros, max_w: u32) -> Result<Frame, SourceError> {
    let mut v = parts
        .video
        .ok_or_else(|| SourceError::Open("the clip has no picture".into()))?;
    v.seek(at_us.min(parts.info.duration_us.saturating_sub(1)));
    let f = v
        .next()
        .ok_or_else(|| SourceError::Open("no picture at that time".into()))?;
    Ok(if f.width > max_w {
        let h = (f.height as f32 * max_w as f32 / f.width as f32)
            .round()
            .max(1.0) as u32;
        f.scaled(max_w, h)
    } else {
        f
    })
}
