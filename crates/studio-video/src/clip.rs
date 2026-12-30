//! A video clip played on a cue (a bumper, a long clip, a walk-in loop, a countdown): its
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
/// Stops a decoder's blocked read from another thread (kills its process): see
/// [`VideoDecoder::abort_handle`].
pub type AbortFn = Arc<dyn Fn() + Send + Sync>;

pub trait VideoDecoder: Send {
    /// A way to cut short a call that is waiting on the decoder, so dropping the clip never has
    /// to wait for one. `None` when the decoder cannot be interrupted.
    fn abort_handle(&self) -> Option<AbortFn> {
        None
    }

    /// Continue from the picture at or just before `to_us`.
    fn seek(&mut self, to_us: Micros);
    /// The next picture, or `None` at the end of the clip.
    fn next(&mut self) -> Option<Frame>;
}

/// Decodes a clip's sound in order, as 48 kHz stereo interleaved float.
pub trait AudioDecoder: Send {
    /// See [`VideoDecoder::abort_handle`].
    fn abort_handle(&self) -> Option<AbortFn> {
        None
    }

    /// Continue from sample frame `frame`.
    fn seek(&mut self, frame: u64);
    /// The next run of sound (a whole number of stereo frames), or `None` at the end.
    fn next(&mut self) -> Option<Vec<f32>>;
}

/// How many pictures the decoder keeps ready ahead of the position.
const VIDEO_AHEAD: usize = 12;
/// A seek is made when the position is further than this beyond what has been decoded.
const VIDEO_REACH_US: Micros = 1_500_000;
/// As [`VIDEO_REACH_US`], for a clip whose seeks land far before their target (long groups of
/// pictures): a forward seek is only worth making when the target is this far past the decoder.
const LONG_GOP_REACH_US: Micros = 20_000_000;
/// Pictures the spare decoder keeps ready at the head (loop start / cue point).
const VIDEO_HEAD: usize = 8;
/// What a clip's decoded pictures may hold in memory: the window ahead of the position, and the head (each picture
/// is width x height x 4 bytes, 33 MB at 4K: twelve plus eight of those was 660 MB, on a phone that also runs the
/// cameras, the program and the encoder, which is where the system's memory warning stops the cameras).
const VIDEO_AHEAD_BYTES: usize = 200 << 20;
const VIDEO_HEAD_BYTES: usize = 100 << 20;

/// How many pictures of `width` x `height` the window keeps ready (12 up to 1080p, fewer above, never under 4).
pub fn video_ahead_for(width: u32, height: u32) -> usize {
    let one = (width as usize * height as usize * 4).max(1);
    (VIDEO_AHEAD_BYTES / one).clamp(4, VIDEO_AHEAD)
}

/// How many pictures of `width` x `height` the head keeps ready (8 up to 1080p, fewer above, never under 3).
pub fn video_head_for(width: u32, height: u32) -> usize {
    let one = (width as usize * height as usize * 4).max(1);
    (VIDEO_HEAD_BYTES / one).clamp(3, VIDEO_HEAD)
}
/// A jump this far past the newest head picture still counts as a hit.
const VIDEO_HEAD_SLACK_US: Micros = 80_000;
/// Sound the spare decoder keeps ready at the head: 0.5 s at 48 kHz.
const AUDIO_HEAD: usize = 24_000;
/// Sound kept ready ahead of the position: 1.5 s at 48 kHz.
const AUDIO_AHEAD: usize = 72_000;
/// The decoder is woken for room when this many frames fit in the window (a chunk of 50 ms).
const AUDIO_WAKE_ROOM: usize = 2_400;
/// How long the audio thread waits for the window's lock before it gives up and plays a short block.
const AUDIO_LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(2);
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

/// How long a clip may take to show its first picture (or sound) before it is called failed. A
/// starved machine's reader can take 6 s to answer a first call and 8 s a seek (a CI simulator
/// did), so a decoder is only given up on after a wait no healthy one needs.
pub const PREP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// Whether a clip can play yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipHealth {
    /// Opening: the first picture has not arrived.
    Preparing,
    /// Pictures (and sound) are coming.
    Ready,
    /// It will not play; the reason is in plain words.
    Failed(String),
}

impl ClipHealth {
    pub fn is_failed(&self) -> bool {
        matches!(self, ClipHealth::Failed(_))
    }

    pub fn worse(self, other: ClipHealth) -> ClipHealth {
        match (&self, &other) {
            (ClipHealth::Failed(_), _) => self,
            (_, ClipHealth::Failed(_)) => other,
            (ClipHealth::Preparing, _) | (_, ClipHealth::Preparing) => ClipHealth::Preparing,
            _ => ClipHealth::Ready,
        }
    }
}

fn health_of(
    what: &str,
    had: bool,
    eof: bool,
    born: std::time::Instant,
    timeout: std::time::Duration,
    logged: &mut bool,
) -> ClipHealth {
    if had {
        return ClipHealth::Ready;
    }
    let failed = if eof {
        Some(format!("the file's {what} could not be decoded"))
    } else if born.elapsed() > timeout {
        Some(format!(
            "the first {what} did not arrive in {} s: the decoder is not answering",
            timeout.as_secs_f32()
        ))
    } else {
        None
    };
    match failed {
        Some(why) => {
            if !*logged {
                *logged = true;
                eprintln!("studio: clip failed: {why}");
            }
            ClipHealth::Failed(why)
        }
        None => ClipHealth::Preparing,
    }
}

/// Wait for a decoder thread to end, but not for ever: one stuck inside an app's decoder call
/// (a reader that never answers) is left behind rather than hanging whoever dropped the clip.
fn join_or_detach(t: std::thread::JoinHandle<()>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(800);
    while !t.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if t.is_finished() {
        let _ = t.join();
    } else {
        eprintln!("studio: a clip decoder did not stop; it is left behind");
    }
}

/// Makes a clip's second decoder when it is wanted (see [`ClipVideo::with_spare_factory`]).
pub type SpareFactory<T> = Box<dyn FnOnce() -> Option<T> + Send>;

// ---- pictures ---------------------------------------------------------------------------------

struct VState {
    /// How many pictures the window and the head keep ready for this clip's size.
    ahead: usize,
    head_cap: usize,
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
    /// Which of the two decoder threads feeds the window; the other keeps the head. Taking the
    /// head as the new window only changes this, so nothing waits for a thread that is busy
    /// (or stuck) in its decoder.
    main: usize,
    /// A head picture was being decoded when its head became the window: (the head's epoch
    /// then, the window's epoch since). That picture is the window's next one.
    carry: Option<(u64, u64)>,
    /// When the seek still waiting in `seek_to` was asked for.
    asked: std::time::Instant,
    /// The decoder in the window was cut short for the seek waiting in `seek_to`.
    aborted: bool,
    /// Which threads are waiting for work with a decoder in hand.
    idle: [bool; 2],
    /// A picture has been decoded at least once.
    had: bool,
    /// The target of a seek whose first picture has not arrived yet.
    landing: Option<Micros>,
    /// How far before its target the last seek landed (the decoder restarts at a keyframe and
    /// decodes forward from there): a long distance means a long group of pictures, where a
    /// second seek to a later target would land on the same keyframe and start over.
    land_gap: Option<Micros>,
    born: std::time::Instant,
    timeout: std::time::Duration,
    logged: bool,
    aborts: Vec<AbortFn>,
}

/// How long a seek may wait for the window's thread to finish the read it is in before the
/// other thread, if it is free, takes the window over and makes the seek on its own decoder.
const TAKE_OVER: std::time::Duration = std::time::Duration::from_millis(500);

/// What a decoder thread is about to do: feed the window or the head.
enum Job {
    Window(u64),
    Head(u64),
}

/// One of a clip's two picture decoder threads. Whichever `main` names feeds the window; the
/// other keeps the head decoded, opening its decoder (`factory`) once the window is producing
/// (a second open at the same moment as the first is what a busy app reader may refuse or stall
/// on). Each keeps its own decoder for life, so a change of roles never waits for a call to end.
fn video_worker(
    shared: &(Mutex<VState>, Condvar),
    me: usize,
    mut dec: Option<Box<dyn VideoDecoder>>,
    mut factory: Option<SpareFactory<Box<dyn VideoDecoder>>>,
) {
    let (lock, cv) = shared;
    loop {
        // Wait for something to do: a seek, or room for another picture.
        let (job, jump) = {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if st.stop {
                    return;
                }
                let producing = st.eof || st.frames.len() >= st.ahead;
                if st.main == me {
                    if st.seek_to.is_some() || !producing {
                        break (Job::Window(st.epoch), st.seek_to.take());
                    }
                } else if producing && dec.is_none() {
                    let Some(make) = factory.take() else {
                        return;
                    };
                    drop(st);
                    dec = make();
                    if dec.is_none() {
                        return; // no second decoder: the window alone plays
                    }
                    st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    st.aborts
                        .extend(dec.as_ref().and_then(|s| s.abort_handle()));
                    continue;
                } else if producing && !st.head_eof && st.head.len() < st.head_cap {
                    let jump = st.head_seek.then_some(st.head_at);
                    st.head_seek = false;
                    break (Job::Head(st.head_epoch), jump);
                }
                st.idle[me] = dec.is_some();
                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                st.idle[me] = false;
            }
        };
        let d = dec
            .as_mut()
            .expect("only a thread with a decoder gets a job");
        if let Some(t) = jump {
            guarded("video", || d.seek(t));
        }
        let f = guarded("video", || d.next());
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        let to_window = match job {
            // A seek or a swap came in while decoding: this picture is stale.
            Job::Window(epoch) if st.epoch != epoch => continue,
            Job::Window(_) => true,
            // The head became the window while this picture was decoded: it is the next one.
            Job::Head(h) if st.main == me && st.carry == Some((h, st.epoch)) => true,
            Job::Head(h) if st.head_epoch != h => continue,
            Job::Head(_) => false,
        };
        match f {
            Some(f) if to_window => {
                st.had = true;
                if let Some(t) = st.landing.take() {
                    st.land_gap = Some(t.saturating_sub(f.pts));
                }
                st.frames.push_back(f);
            }
            Some(f) => st.head.push_back(f),
            None if to_window => st.eof = true,
            None => st.head_eof = true,
        }
        cv.notify_all(); // the head thread waits for the window to fill
    }
}

/// A clip's pictures, decoded ahead of the position on their own thread.
pub struct ClipVideo {
    shared: Arc<(Mutex<VState>, Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
    head_thread: Option<std::thread::JoinHandle<()>>,
    info: ClipInfo,
    last_pts: Option<Micros>,
    /// The newest picture shown and the position it was asked for at: while the position only
    /// moves forward, a picture older than the one shown is never shown.
    shown_max: Option<Micros>,
    last_pos: Micros,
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
        dec: Box<dyn VideoDecoder>,
        spare: Option<Box<dyn VideoDecoder>>,
        info: ClipInfo,
        fit: Option<(u32, u32)>,
    ) -> ClipVideo {
        Self::with_spare_factory(
            dec,
            spare.map(|s| Box::new(move || Some(s)) as _),
            info,
            fit,
        )
    }

    /// As [`ClipVideo::with_spare`], opening the second decoder only once the first has
    /// pictures ready (`None` from the factory: no head cache, the clip plays on one decoder).
    pub fn with_spare_factory(
        dec: Box<dyn VideoDecoder>,
        spare: Option<SpareFactory<Box<dyn VideoDecoder>>>,
        info: ClipInfo,
        fit: Option<(u32, u32)>,
    ) -> ClipVideo {
        let shared = Arc::new((
            Mutex::new(VState {
                ahead: video_ahead_for(info.width, info.height),
                head_cap: video_head_for(info.width, info.height),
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
                main: 0,
                carry: None,
                asked: std::time::Instant::now(),
                aborted: false,
                idle: [false; 2],
                had: false,
                landing: None,
                land_gap: None,
                born: std::time::Instant::now(),
                timeout: PREP_TIMEOUT,
                logged: false,
                aborts: Vec::new(),
            }),
            Condvar::new(),
        ));
        shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .aborts
            .extend(dec.abort_handle());
        let s2 = shared.clone();
        let thread = std::thread::Builder::new()
            .name("studio-clip-video".into())
            .spawn(move || video_worker(&s2, 0, Some(dec), None))
            .expect("a thread can be spawned");
        // The head: its own thread, so refilling it (starting a decoder takes a while) never holds
        // up the window.
        let head_thread = spare.map(|factory| {
            let s3 = shared.clone();
            std::thread::Builder::new()
                .name("studio-clip-video-head".into())
                .spawn(move || video_worker(&s3, 1, None, Some(factory)))
                .expect("a thread can be spawned")
        });
        ClipVideo {
            shared,
            thread: Some(thread),
            head_thread,
            info,
            last_pts: None,
            shown_max: None,
            last_pos: 0,
            fit,
        }
    }

    pub fn info(&self) -> &ClipInfo {
        &self.info
    }

    /// Whether pictures are coming: `Failed` (with the reason) once the first picture has not
    /// arrived within the preparation timeout, or the file has none.
    pub fn health(&self) -> ClipHealth {
        let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        let (had, eof, born, timeout) = (st.had, st.eof, st.born, st.timeout);
        health_of("picture", had, eof, born, timeout, &mut st.logged)
    }

    /// Change how long the first picture may take (the default is [`PREP_TIMEOUT`]).
    pub fn set_prep_timeout(&self, d: std::time::Duration) {
        self.shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .timeout = d;
    }

    /// The picture for clip position `pos_us`, or `None` if that picture has already been
    /// returned or none is ready (the caller keeps showing the last one). Never waits.
    pub fn frame_at(&mut self, pos_us: Micros) -> Option<Frame> {
        // At and past the end the picture wanted is the clip's last: ask the decoder for that one
        // (a seek to the very end, or beyond it, answers with nothing).
        let frame_us = if self.info.fps > 0.0 {
            (1_000_000.0 / self.info.fps) as Micros
        } else {
            40_000
        };
        let pos_us = pos_us.min(self.info.duration_us.saturating_sub(frame_us / 2));
        let back = pos_us < self.last_pos;
        if back {
            self.shown_max = None; // a jump back (a loop wrap, a cue): older pictures are right
        }
        self.last_pos = pos_us;
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.want = pos_us;
        if st.seek_to.is_some() && st.asked.elapsed() >= TAKE_OVER && st.idle[1 - st.main] {
            // The window's decoder has not come back to make the seek: the other one makes it.
            st.main = 1 - st.main;
            st.epoch += 1;
            st.carry = None;
            st.head.clear(); // its decoder is leaving; the one left behind decodes it again
            st.head_seek = true;
            st.head_eof = false;
            st.head_epoch += 1;
            cv.notify_all();
        } else if st.seek_to.is_some() && st.asked.elapsed() >= TAKE_OVER && !st.aborted {
            // No other decoder to make it, and this one is still inside a read (one that waits for
            // the end of a file a decoder process is slow to close): cut the read short, so the
            // seek is made as soon as it returns.
            st.aborted = true;
            if let Some(cut) = st.aborts.get(st.main) {
                cut();
            }
        }
        let first = st.frames.front().map(|f| f.pts);
        let last = st.frames.back().map(|f| f.pts);
        // Outside what has been decoded (before it, or too far past it): decode from here.
        // A seek that landed far before its target (a long group of pictures, keyframes seldom)
        // shows that another seek forward would land on the same keyframe and start the decoder
        // over from there, never catching up with a clock that runs ahead. So the decoder is left
        // to decode forward (the newest picture is shown late) unless the target is far beyond.
        let reach = match st.land_gap {
            Some(g) if g <= VIDEO_REACH_US => VIDEO_REACH_US, // seeks here land close: cheap
            // Seeks land far back, or none has been made so nothing is known of the keyframes: a
            // seek forward could rewind the decoder, so it is made only for a far jump.
            _ => LONG_GOP_REACH_US,
        };
        let outside = match (first, last) {
            (Some(a), Some(b)) => pos_us < a || (pos_us > b + reach && !st.eof),
            // Nothing decoded and nothing coming: the last seek ended with no picture (its decoder failed, or there are none
            // there). A jump back is decoded again; holding on to that empty window would freeze the clip for good.
            _ => back && st.eof,
        };
        // An empty window (its seek is still being made, or gave nothing) is no reason to pass over a head that has the picture.
        let head_hit = (outside || st.frames.is_empty())
            && match (st.head.front(), st.head.back()) {
                (Some(a), Some(b)) => a.pts <= pos_us && pos_us <= b.pts + VIDEO_HEAD_SLACK_US,
                _ => false,
            };
        if head_hit {
            // The spare decoder has this stretch ready: it becomes the window.
            st.frames = std::mem::take(&mut st.head);
            st.eof = st.head_eof;
            st.seek_to = None;
            st.landing = None;
            st.epoch += 1;
            st.carry = Some((st.head_epoch, st.epoch));
            st.main = 1 - st.main;
            st.head_seek = true;
            st.head_eof = false;
            st.head_epoch += 1;
            self.last_pts = None;
            cv.notify_all();
        } else if outside {
            // Too far past what was decoded (a slow decoder or very slow ticks): show the newest
            // picture there is, late, before restarting the decoder at the position. Throwing it
            // away unseen would let a clock that runs ahead of a slow decoder re-seek at every
            // look and never show anything after the first picture.
            let late = match (st.frames.back(), first) {
                (Some(b), Some(a))
                    if pos_us >= a && b.pts <= pos_us && self.last_pts != Some(b.pts) =>
                {
                    Some(b.clone())
                }
                _ => None,
            };
            st.frames.clear();
            if st.seek_to.is_none() {
                st.asked = std::time::Instant::now();
                st.aborted = false;
            }
            st.seek_to = Some(pos_us);
            st.landing = Some(pos_us);
            st.epoch += 1;
            st.eof = false;
            self.last_pts = None;
            cv.notify_all();
            drop(st);
            let late = late.filter(|f| self.shown_max.is_none_or(|m| f.pts > m));
            if let Some(f) = &late {
                self.shown_max = Some(f.pts);
            }
            return late.map(|f| match self.fit {
                Some((w, h)) if (f.width, f.height) != (w, h) => fit_into(&f, w, h),
                _ => f,
            });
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
        if self.shown_max.is_some_and(|m| f.pts < m) {
            return None; // moving forward: never step back to an older picture
        }
        self.shown_max = Some(f.pts);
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

    /// Whether the clip can be shown now: the head is waiting, or the decoder has already
    /// delivered (a short clip that has played to its end may never fill a head, and must not
    /// read as "preparing" for good).
    pub fn ready_to_play(&self) -> bool {
        let st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        st.head.len() >= st.head_cap || st.head_eof || st.had
    }

    /// Whether the head (the start of the clip, or the primed point) is decoded and waiting.
    pub fn head_ready(&self) -> bool {
        let st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        st.head.len() >= st.head_cap || st.head_eof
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

    /// Blocks until the decoder has pictures up to clip position `pos_us` (or the clip's end), or
    /// `ms` pass: waits on the decoder's own signal, so a test that steps a virtual clock one
    /// picture at a time sees every picture whatever the machine's speed.
    pub fn wait_decoded_to(&self, pos_us: Micros, ms: u64) -> bool {
        let (lock, cv) = &*self.shared;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if st.eof || st.frames.back().is_some_and(|f| f.pts >= pos_us) {
                return true;
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            st = cv
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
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
        let aborts = {
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.stop = true;
            cv.notify_all();
            st.aborts.clone()
        };
        // Cut short any read that is waiting on a decoder, so the threads end now.
        for a in aborts {
            a();
        }
        for t in [self.thread.take(), self.head_thread.take()]
            .into_iter()
            .flatten()
        {
            join_or_detach(t);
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
    crate::frame::work::copied(out.len());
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
    /// As in the picture's state: which thread feeds the window, and the head chunk in flight.
    main: usize,
    carry: Option<(u64, u64)>,
    /// When the seek still waiting in `seek_to` was asked for.
    asked: std::time::Instant,
    /// The decoder in the window was cut short for the seek waiting in `seek_to`.
    aborted: bool,
    /// Which threads are waiting for work with a decoder in hand.
    idle: [bool; 2],
    /// The last of the window before a head swap, so a read just behind the new position (a
    /// crossfade tail at a loop wrap) is still served.
    prev: Vec<f32>,
    prev_base: u64,
    had: bool,
    born: std::time::Instant,
    timeout: std::time::Duration,
    logged: bool,
    aborts: Vec<AbortFn>,
}

/// One of a clip's two sound decoder threads (see [`video_worker`]).
fn audio_worker(
    shared: &(Mutex<AState>, Condvar),
    me: usize,
    mut dec: Option<Box<dyn AudioDecoder>>,
    mut factory: Option<SpareFactory<Box<dyn AudioDecoder>>>,
) {
    let (lock, cv) = shared;
    loop {
        let (job, jump) = {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if st.stop {
                    return;
                }
                let producing = st.eof || st.samples.len() / 2 >= AUDIO_AHEAD;
                if st.main == me {
                    if st.seek_to.is_some() || !producing {
                        break (Job::Window(st.epoch), st.seek_to.take());
                    }
                } else if producing && dec.is_none() {
                    let Some(make) = factory.take() else {
                        return;
                    };
                    drop(st);
                    dec = make();
                    if dec.is_none() {
                        return;
                    }
                    st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    st.aborts
                        .extend(dec.as_ref().and_then(|s| s.abort_handle()));
                    continue;
                } else if producing && !st.head_eof && st.head.len() / 2 < AUDIO_HEAD {
                    let jump = st.head_seek.then_some(st.head_at);
                    st.head_seek = false;
                    break (Job::Head(st.head_epoch), jump);
                }
                st.idle[me] = dec.is_some();
                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
                st.idle[me] = false;
            }
        };
        let d = dec
            .as_mut()
            .expect("only a thread with a decoder gets a job");
        if let Some(f) = jump {
            guarded("audio", || d.seek(f));
        }
        let chunk = guarded("audio", || d.next());
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        let to_window = match job {
            Job::Window(epoch) if st.epoch != epoch => continue,
            Job::Window(_) => true,
            Job::Head(h) if st.main == me && st.carry == Some((h, st.epoch)) => true,
            Job::Head(h) if st.head_epoch != h => continue,
            Job::Head(_) => false,
        };
        match chunk {
            Some(c) if to_window => {
                st.had = true;
                st.end += (c.len() / 2) as u64;
                st.samples.extend(c);
            }
            Some(c) => st.head.extend(c),
            None if to_window => st.eof = true,
            None => st.head_eof = true,
        }
        cv.notify_all(); // the head thread waits for the window to fill
    }
}

/// Take the window's lock, waiting a moment (a spin with yields) for a decoder that has it for an
/// instant; `None` only if it stays held for [`AUDIO_LOCK_WAIT`].
fn lock_briefly<T>(m: &Mutex<T>) -> Option<std::sync::MutexGuard<'_, T>> {
    let give_up = std::time::Instant::now() + AUDIO_LOCK_WAIT;
    loop {
        match m.try_lock() {
            Ok(g) => return Some(g),
            Err(std::sync::TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => {
                if std::time::Instant::now() >= give_up {
                    return None;
                }
                std::thread::yield_now();
            }
        }
    }
}

/// A clip's sound, decoded ahead of the position on its own thread.
pub struct ClipAudio {
    shared: Arc<(Mutex<AState>, Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
    head_thread: Option<std::thread::JoinHandle<()>>,
    duration_frames: u64,
    /// A private copy of the sound just ahead of the playhead (stereo, from sample frame
    /// `near_base`), taken from the decoder's window a block at a time: the audio thread reads
    /// the 64-frame pieces it plays from this without any lock, and goes to the decoder's window
    /// (and its lock) about once per block, and then without waiting while there is still sound
    /// in hand. Reading the window piece by piece waited up to 2 ms for the lock 25 times in a
    /// block of 1600 frames, on the engine's render tick.
    near: Vec<f32>,
    near_base: u64,
    /// Where the last two reads that were not the playhead's ended, and which slot is next.
    streams: [u64; 2],
    streams_next: usize,
    /// How many times a read went to the window's lock, and how long it waited there in all.
    takes: u64,
    waited: std::time::Duration,
}

impl ClipAudio {
    pub fn new(dec: Box<dyn AudioDecoder>, duration_frames: u64) -> ClipAudio {
        Self::with_spare(dec, None, duration_frames)
    }

    /// As [`ClipAudio::new`], with a second decoder that keeps the start of the clip (or the
    /// point given to [`ClipAudio::prime`]) decoded, so a jump back there is seamless.
    pub fn with_spare(
        dec: Box<dyn AudioDecoder>,
        spare: Option<Box<dyn AudioDecoder>>,
        duration_frames: u64,
    ) -> ClipAudio {
        Self::with_spare_factory(
            dec,
            spare.map(|s| Box::new(move || Some(s)) as _),
            duration_frames,
        )
    }

    /// As [`ClipAudio::with_spare`], opening the second decoder only once the first has sound
    /// ready.
    pub fn with_spare_factory(
        dec: Box<dyn AudioDecoder>,
        spare: Option<SpareFactory<Box<dyn AudioDecoder>>>,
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
                main: 0,
                carry: None,
                asked: std::time::Instant::now(),
                aborted: false,
                idle: [false; 2],
                prev: Vec::new(),
                prev_base: 0,
                had: false,
                born: std::time::Instant::now(),
                timeout: PREP_TIMEOUT,
                logged: false,
                aborts: Vec::new(),
            }),
            Condvar::new(),
        ));
        shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .aborts
            .extend(dec.abort_handle());
        let s2 = shared.clone();
        let thread = std::thread::Builder::new()
            .name("studio-clip-audio".into())
            .spawn(move || audio_worker(&s2, 0, Some(dec), None))
            .expect("a thread can be spawned");
        let head_thread = spare.map(|factory| {
            let s3 = shared.clone();
            std::thread::Builder::new()
                .name("studio-clip-audio-head".into())
                .spawn(move || audio_worker(&s3, 1, None, Some(factory)))
                .expect("a thread can be spawned")
        });
        ClipAudio {
            shared,
            thread: Some(thread),
            head_thread,
            duration_frames,
            near: Vec::new(),
            near_base: 0,
            streams: [u64::MAX; 2],
            streams_next: 0,
            takes: 0,
            waited: std::time::Duration::ZERO,
        }
    }

    /// How many times the audio thread went to the decoder's window (its lock) and how long it
    /// waited there in all: for tests, and for a diary that says whether the render tick waited
    /// on a clip's sound.
    pub fn lock_stats(&self) -> (u64, std::time::Duration) {
        (self.takes, self.waited)
    }

    /// Where the decoding stands, in words, for a test that failed to find out why.
    pub fn debug_state(&self) -> String {
        let st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        format!(
            "window from {} for {} frames (end {}), eof {}, seek_to {:?} asked {:?} ago, epoch {}, main thread {}, idle {:?}, head from {} for {} frames (eof {}, seek pending {}), had sound {}, born {:?} ago",
            st.base,
            st.samples.len() / 2,
            st.end,
            st.eof,
            st.seek_to,
            st.asked.elapsed(),
            st.epoch,
            st.main,
            st.idle,
            st.head_at,
            st.head.len() / 2,
            st.head_eof,
            st.head_seek,
            st.had,
            st.born.elapsed()
        )
    }

    /// Whether sound is coming (see [`ClipVideo::health`]).
    pub fn health(&self) -> ClipHealth {
        let mut st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        let (had, eof, born, timeout) = (st.had, st.eof, st.born, st.timeout);
        health_of("sound", had, eof, born, timeout, &mut st.logged)
    }

    /// Change how long the first sound may take (the default is [`PREP_TIMEOUT`]).
    pub fn set_prep_timeout(&self, d: std::time::Duration) {
        self.shared
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .timeout = d;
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

    /// Whether the clip can be shown now: the head is waiting, or the decoder has already
    /// delivered (a short clip that has played to its end may never fill a head, and must not
    /// read as "preparing" for good).
    pub fn ready_to_play(&self) -> bool {
        let st = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        st.head.len() / 2 >= AUDIO_HEAD || st.head_eof || st.had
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

/// Sound taken into the private copy at a time (two blocks of 1600 frames).
const NEAR_TAKE: usize = 3_200;
/// A top-up is attempted while less than this is in hand beyond what is being read (one block).
const NEAR_LOW: usize = 1_600;

impl ClipAudio {
    /// Read from the decoder's window (taking its lock). With `wait` the lock is waited for a
    /// moment (a hole of silence is far worse than 2 ms); without it a busy lock is a refusal
    /// (0), which the caller can bear when it still has sound in hand.
    fn read_window(&mut self, start_frame: u64, out: &mut [f32], wait: bool) -> usize {
        let want = out.len() / 2;
        let shared = self.shared.clone();
        let (lock, cv) = &*shared;
        self.takes += 1;
        let t0 = std::time::Instant::now();
        let taken = if wait {
            lock_briefly(lock)
        } else {
            match lock.try_lock() {
                Ok(g) => Some(g),
                Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => None,
            }
        };
        self.waited += t0.elapsed();
        let Some(mut st) = taken else {
            return 0;
        };
        if st.seek_to.is_some() && st.asked.elapsed() >= TAKE_OVER && st.idle[1 - st.main] {
            // As for the pictures: a decoder stuck in a read must not hold up a seek.
            st.main = 1 - st.main;
            st.epoch += 1;
            st.carry = None;
            st.head.clear();
            st.head_seek = true;
            st.head_eof = false;
            st.head_epoch += 1;
            cv.notify_all();
        } else if st.seek_to.is_some() && st.asked.elapsed() >= TAKE_OVER && !st.aborted {
            // As for the pictures: with no other decoder to make the seek, cut the stuck read short.
            st.aborted = true;
            if let Some(cut) = st.aborts.get(st.main) {
                cut();
            }
        }
        let have_from = st.base;
        let have_to = st.base + (st.samples.len() / 2) as u64;
        let head_to = st.head_at + (st.head.len() / 2) as u64;
        // (An empty window, whose seek is still being made or gave nothing, does not cover its own start.)
        if (start_frame < have_from || start_frame > have_to + 24_000 || st.samples.is_empty())
            && start_frame >= st.head_at
            && start_frame < head_to
        {
            // The spare decoder has this stretch ready: it becomes the window. The end of the old
            // window stays readable for a moment (a crossfade tail).
            if !st.samples.is_empty() {
                let keep_from = have_to.saturating_sub(AUDIO_BEHIND as u64).max(have_from);
                let skip = ((keep_from - have_from) * 2) as usize;
                st.prev = st.samples.iter().skip(skip).copied().collect();
                st.prev_base = keep_from;
            }
            st.samples = std::mem::take(&mut st.head);
            st.base = st.head_at;
            st.end = head_to;
            st.eof = st.head_eof;
            st.seek_to = None;
            st.epoch += 1;
            st.carry = Some((st.head_epoch, st.epoch));
            st.main = 1 - st.main;
            st.head_seek = true;
            st.head_eof = false;
            st.head_epoch += 1;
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
            if st.seek_to.is_none() {
                st.asked = std::time::Instant::now();
                st.aborted = false;
            }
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
            // Room for the decoder: wake it once a whole chunk fits, not at every 64-frame read (each wake
            // sent it straight for the lock the next read needed).
            if st.samples.len() / 2 + AUDIO_WAKE_ROOM <= AUDIO_AHEAD {
                cv.notify_all();
            }
        }
        let skip = start_frame.saturating_sub(st.base) as usize;
        let avail = (st.samples.len() / 2).saturating_sub(skip);
        let n = avail.min(want);
        for (i, v) in st.samples.iter().skip(skip * 2).take(n * 2).enumerate() {
            out[i] = *v;
        }
        n
    }
}

impl ClipAudioSource for ClipAudio {
    fn read(&mut self, start_frame: u64, out: &mut [f32]) -> usize {
        let want = out.len() / 2;
        if want == 0 {
            return 0;
        }
        let near_end = self.near_base + (self.near.len() / 2) as u64;
        let inside = start_frame >= self.near_base && start_frame <= near_end;
        if !inside {
            // Not where the playhead has been reading: a jump, or the tail of a crossfade, or the
            // other end of a loop's blend. The window answers it directly, as it always did. A
            // read that carries on from where one of the last two such reads ended is a stream
            // that has settled (the playhead after a jump): the private copy moves there.
            let continuing = self.streams.contains(&start_frame);
            let n = self.read_window(start_frame, out, true);
            let end = start_frame + n as u64;
            match self.streams.iter().position(|e| *e == start_frame) {
                Some(i) => self.streams[i] = end,
                None => {
                    self.streams[self.streams_next] = end;
                    self.streams_next = 1 - self.streams_next;
                }
            }
            if continuing && n > 0 {
                self.near.clear();
                self.near_base = start_frame;
                self.near.extend_from_slice(&out[..n * 2]);
            }
            return n;
        }
        let mut have = (near_end - start_frame) as usize;
        if have < want + NEAR_LOW && near_end < self.duration_frames {
            // Top up with the sound after what is in hand: waiting for the lock only if what is in
            // hand cannot fill this read.
            let mut tmp = vec![0.0f32; NEAR_TAKE * 2];
            let n = self.read_window(near_end, &mut tmp, have < want);
            self.near.extend_from_slice(&tmp[..n * 2]);
            have += n;
        }
        let n = have.min(want);
        let from = ((start_frame - self.near_base) * 2) as usize;
        out[..n * 2].copy_from_slice(&self.near[from..from + n * 2]);
        // Let go of what is well behind the playhead.
        let behind = (start_frame - self.near_base) as usize;
        if behind > NEAR_TAKE * 2 {
            self.near.drain(..(behind - NEAR_TAKE) * 2);
            self.near_base += (behind - NEAR_TAKE) as u64;
        }
        n
    }
    fn duration_frames(&self) -> u64 {
        self.duration_frames
    }
}

impl Drop for ClipAudio {
    fn drop(&mut self) {
        let aborts = {
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.stop = true;
            cv.notify_all();
            st.aborts.clone()
        };
        // Cut short any read that is waiting on a decoder, so the threads end now.
        for a in aborts {
            a();
        }
        for t in [self.thread.take(), self.head_thread.take()]
            .into_iter()
            .flatten()
        {
            join_or_detach(t);
        }
    }
}

// ---- the source -------------------------------------------------------------------------------

/// A [`VideoSource`] that shows a clip at the position it is told: the host calls
/// [`ClipPosition::set`] each tick with the position the audio reports (or a [`ClipTimeline`]).
pub struct ClipSource {
    /// Pictures handed to the engine so far, and the health last reported (for
    /// `STUDIO_CLIP_TRACE=1`).
    delivered: u64,
    last_health: Option<ClipHealth>,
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
    health: Mutex<Option<ClipHealth>>,
}

impl ClipPosition {
    /// Whether the clip's pictures are coming, as the source last saw (updated every tick, so a
    /// host that holds only this can show "preparing" or why a clip failed).
    pub fn health(&self) -> ClipHealth {
        self.health
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or(ClipHealth::Preparing)
    }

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
                delivered: 0,
                last_health: None,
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
        let health = self.video.health();
        if std::env::var_os("STUDIO_CLIP_TRACE").is_some()
            && self.last_health.as_ref() != Some(&health)
        {
            eprintln!(
                "clip trace '{}': health {health:?} at position {} us, {} pictures delivered, {} buffered",
                self.name,
                self.pos.get(),
                self.delivered,
                self.video.buffered()
            );
        }
        self.last_health = Some(health.clone());
        *self.pos.health.lock().unwrap_or_else(|e| e.into_inner()) = Some(health);
        let mut f = self.video.frame_at(self.pos.get())?;
        f.pts = now; // the picture belongs to the show clock from now
        self.delivered += 1;
        if self.delivered == 1 && std::env::var_os("STUDIO_CLIP_TRACE").is_some() {
            eprintln!(
                "clip trace '{}': first picture at position {} us",
                self.name,
                self.pos.get()
            );
        }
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

    /// Open a file with the platform's decoder. A second set of decoders (for a seamless loop
    /// wrap) is opened later, once the first is producing, and shares nothing with it.
    ///
    /// The pictures come at the file's own (upright) size. They are never resized on the CPU: the
    /// compositor shows a video file whole and centred on the GPU (see `program::shown_whole`), so
    /// a CPU fit to the canvas only cost the render tick (a scalar resize, an 8 MB canvas and two
    /// copies per picture) for a picture the GPU draws the same way.
    pub fn open(path: &Path) -> Result<Clip, SourceError> {
        let parts = open_parts(path)?;
        let lazy = Arc::new(LazySpare {
            path: path.to_path_buf(),
            parts: Mutex::new(None),
        });
        let frames = (parts.info.duration_us as u128 * 48_000 / 1_000_000) as u64;
        let (lv, la) = (lazy.clone(), lazy);
        Ok(Clip {
            video: parts.video.map(|d| {
                ClipVideo::with_spare_factory(
                    d,
                    Some(Box::new(move || lv.video())),
                    parts.info.clone(),
                    None,
                )
            }),
            audio: parts.audio.map(|d| {
                ClipAudio::with_spare_factory(d, Some(Box::new(move || la.audio())), frames)
            }),
            info: parts.info,
        })
    }

    /// Whether the clip can play: the worse of its pictures and its sound.
    pub fn health(&self) -> ClipHealth {
        let v = self
            .video
            .as_ref()
            .map_or(ClipHealth::Ready, ClipVideo::health);
        let a = self
            .audio
            .as_ref()
            .map_or(ClipHealth::Ready, ClipAudio::health);
        v.worse(a)
    }

    /// Change how long the first picture or sound may take before the clip is `Failed`.
    pub fn set_prep_timeout(&self, d: std::time::Duration) {
        if let Some(v) = &self.video {
            v.set_prep_timeout(d);
        }
        if let Some(a) = &self.audio {
            a.set_prep_timeout(d);
        }
    }
}

/// The second set of decoders of a file, opened on first need and handed out in two pieces.
struct LazySpare {
    path: std::path::PathBuf,
    parts: Mutex<Option<Option<ClipParts>>>,
}

impl LazySpare {
    fn with<T>(&self, f: impl FnOnce(&mut ClipParts) -> Option<T>) -> Option<T> {
        let mut g = self.parts.lock().unwrap_or_else(|e| e.into_inner());
        let p = g.get_or_insert_with(|| open_parts(&self.path).ok());
        p.as_mut().and_then(f)
    }
    fn video(&self) -> Option<Box<dyn VideoDecoder>> {
        self.with(|p| p.video.take())
    }
    fn audio(&self) -> Option<Box<dyn AudioDecoder>> {
        self.with(|p| p.audio.take())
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

/// Whether this machine can decode video files for clips: the app's reader (Apple), Media
/// Foundation (Windows), or GStreamer with `gst-discoverer-1.0` (Linux, macOS). Tests that play
/// a clip use this to skip, loudly, where no decoder exists.
pub fn decoder_available() -> bool {
    #[cfg(windows)]
    {
        true
    }
    #[cfg(not(windows))]
    {
        use std::sync::OnceLock;
        static GST: OnceLock<bool> = OnceLock::new();
        let app = crate::callbacks::reader_callbacks().is_some()
            && crate::callbacks::clip_reader_callbacks().is_some();
        app || *GST.get_or_init(|| {
            crate::gstmedia::available()
                && std::process::Command::new("gst-discoverer-1.0")
                    .arg("--version")
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
        })
    }
}
