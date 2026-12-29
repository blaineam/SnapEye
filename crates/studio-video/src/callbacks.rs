//! MP4 recording and reading through the host application's own media stack, for platforms where
//! the engine is a library inside a native app (iOS and macOS: VideoToolbox through
//! `AVAssetWriter` and `AVAssetReader` in Swift). The app registers C-callable functions once;
//! `studio_video::default_sinks` and `open_iso` then use them ahead of GStreamer.
//!
//! Contract for the writer: `create` makes the file and returns an opaque handle (null on failure);
//! `write` gets top-down BGRA with a row stride and a presentation time in microseconds from the
//! start of the file (times only go forward, one call per picture, any gaps are the file's to
//! keep); `finish` closes the file and returns the number of pictures it holds (negative on error).
//!
//! Contract for the reader: `open` returns a handle and the picture size; `next` copies the next
//! picture as top-down RGBA (tightly packed) into the buffer and returns 1, or 0 at the end, or
//! negative on error, writing the time in microseconds; `rewind` starts again from the first
//! picture; `close` releases the handle.

use std::ffi::{c_char, c_void, CString};
use std::path::Path;
use std::sync::Mutex;

use studio_core::audio_track::AudioBlock;
use studio_core::time::{Fps, Micros};

use crate::frame::Frame;
use crate::record::{FrameSink, RecordError, SinkFactory};
use crate::rerender::IsoReader;
use crate::sources::SourceError;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SinkCallbacks {
    pub user: *mut c_void,
    pub create: extern "C" fn(
        user: *mut c_void,
        path: *const c_char,
        width: u32,
        height: u32,
        fps_num: u32,
        fps_den: u32,
    ) -> *mut c_void,
    pub write: extern "C" fn(
        user: *mut c_void,
        handle: *mut c_void,
        bgra: *const u8,
        width: u32,
        height: u32,
        stride: u32,
        pts_us: u64,
    ) -> i32,
    pub finish: extern "C" fn(user: *mut c_void, handle: *mut c_void) -> i64,
    /// Optional (null): audio for the same file. Interleaved 32-bit float samples, `frames` sample
    /// frames of `channels` (1 or 2) at `rate`, in order and gap-free from the start of the file;
    /// `at_us` is the stream position of the first sample. Encode AAC and mux it with the video
    /// (AVAssetWriterInput with kAudioFormatMPEG4AAC), stamping from the same zero as the pictures.
    pub write_audio: Option<
        extern "C" fn(
            user: *mut c_void,
            handle: *mut c_void,
            samples: *const f32,
            frames: u32,
            channels: u32,
            rate: u32,
            at_us: u64,
        ) -> i32,
    >,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ReaderCallbacks {
    pub user: *mut c_void,
    pub open: extern "C" fn(
        user: *mut c_void,
        path: *const c_char,
        width: *mut u32,
        height: *mut u32,
    ) -> *mut c_void,
    pub next: extern "C" fn(
        user: *mut c_void,
        handle: *mut c_void,
        rgba: *mut u8,
        capacity: usize,
        pts_us: *mut u64,
    ) -> i32,
    pub rewind: extern "C" fn(user: *mut c_void, handle: *mut c_void) -> i32,
    pub close: extern "C" fn(user: *mut c_void, handle: *mut c_void),
    /// Optional (null): the file's sound, pulled by time. Fill `out` with `frames` interleaved
    /// stereo 32-bit float sample frames at 48 kHz, starting `at_us` microseconds into the file
    /// (zero-padded past the end). Return how many of them are real audio: 0 for a file with no
    /// sound track, negative on error. The decoder is the app's (AVAssetReader), which also takes
    /// off any encoder delay, so the sound lines up with the picture.
    pub read_audio: Option<
        extern "C" fn(
            user: *mut c_void,
            handle: *mut c_void,
            at_us: u64,
            frames: u32,
            out: *mut f32,
        ) -> i32,
    >,
}

/// What the app knows about a file it opened, for [`ClipReaderCallbacks::info`].
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ClipInfoC {
    pub duration_us: u64,
    /// The picture size after the file's rotation (what `next` delivers).
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    /// 1 when the file has a sound track.
    pub has_audio: u32,
    /// Degrees (0, 90, 180, 270) the file turns its picture by; informational, `next` already
    /// delivers upright pictures.
    pub rotation: u32,
}

/// Extra reader functions for playing a file on a cue (a bumper, a long clip), registered beside
/// [`ReaderCallbacks`]: the pictures come from the same `open`/`next`/`close`, the sound from
/// `read_audio` (pulled by time, so it needs no seek of its own).
///
/// `seek` positions the handle so the next `next` returns the picture at or just before `at_us`
/// (the app decodes from the keyframe before it and discards up to there: frame-accurate); at the
/// very start that is the first picture. Return 0, or negative on error. `info` fills in the file's
/// facts; return 0, or negative on error.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClipReaderCallbacks {
    pub user: *mut c_void,
    pub seek: extern "C" fn(user: *mut c_void, handle: *mut c_void, at_us: u64) -> i32,
    pub info: extern "C" fn(user: *mut c_void, handle: *mut c_void, out: *mut ClipInfoC) -> i32,
}

// SAFETY: as for the other callbacks.
unsafe impl Send for ClipReaderCallbacks {}
unsafe impl Sync for ClipReaderCallbacks {}

/// The app's live H.264 decoder (VideoToolbox through Swift): for a phone's camera arriving as
/// H.264 access units. `create` makes a decoder for pictures `width` x `height` (called when the
/// stream's first parameter set, or a new size, arrives) and returns a handle (null on failure);
/// `push` gets Annex-B bytes that arrived at `pts_us` (parameter sets included; return 0 or
/// negative on error); `latest` copies the newest decoded picture since the last call as
/// tightly packed top-down RGBA into `rgba` (`capacity` bytes), writes its time, and returns 1, or
/// 0 when there is none; `destroy` releases the handle.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LiveDecodeCallbacks {
    pub user: *mut c_void,
    pub create: extern "C" fn(user: *mut c_void, width: u32, height: u32) -> *mut c_void,
    pub push: extern "C" fn(
        user: *mut c_void,
        handle: *mut c_void,
        data: *const u8,
        len: usize,
        pts_us: u64,
    ) -> i32,
    pub latest: extern "C" fn(
        user: *mut c_void,
        handle: *mut c_void,
        rgba: *mut u8,
        capacity: usize,
        pts_us: *mut u64,
    ) -> i32,
    pub destroy: extern "C" fn(user: *mut c_void, handle: *mut c_void),
}

// SAFETY: as for the other callbacks.
unsafe impl Send for LiveDecodeCallbacks {}
unsafe impl Sync for LiveDecodeCallbacks {}

/// One encoded packet from the app's live encoder (see [`LiveEncodeCallbacks`]).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct EncodedPacketC {
    /// 1 = a video access unit (Annex B, with the parameter sets in front of every keyframe),
    /// 2 = one raw AAC frame (no ADTS header), 3 = the AAC AudioSpecificConfig (2 or more bytes,
    /// sent once before the first frame).
    pub kind: u32,
    /// 1 when a video access unit is a keyframe (an IDR picture).
    pub key: u32,
    /// Presentation time in microseconds (the `pts_us` / `at_us` of the input it came from for
    /// video; counted from the first audio sample for sound).
    pub pts_us: u64,
    /// Bytes written to the buffer (on a return of -2, the bytes the packet needs).
    pub len: usize,
}

/// The app's live encoder for streaming (VideoToolbox and AudioToolbox through Swift): H.264 and
/// AAC for RTMP, SRT and WHIP, where the machine has no other encoder.
///
/// `create` makes an encoder for the given size, frame rate and bitrates (stereo 48 kHz sound)
/// and returns a handle (null on failure). `push_video` gets one top-down BGRA picture (`stride`
/// bytes per row) with its time in microseconds; `push_audio` gets `frames` interleaved stereo
/// 32-bit float samples at 48 kHz starting at `at_us`. Both return 0, or negative on error. The
/// engine calls `next_packet` until it returns 0 (nothing ready): it returns 1 after filling `out`
/// and writing the packet into `buf` (`capacity` bytes), 0 for none, -2 when `capacity` is too
/// small (set `out.len` to what it needs; the engine calls again with a bigger buffer), other
/// negatives on error. Keyframes come at least every 2 seconds; no B-frames, so presentation and
/// decode order agree. `finish` flushes (the remaining packets come out of `next_packet`) and
/// `destroy` releases the handle.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LiveEncodeCallbacks {
    pub user: *mut c_void,
    pub create: extern "C" fn(
        user: *mut c_void,
        width: u32,
        height: u32,
        fps: u32,
        video_kbps: u32,
        audio_kbps: u32,
    ) -> *mut c_void,
    pub push_video: extern "C" fn(
        user: *mut c_void,
        handle: *mut c_void,
        bgra: *const u8,
        stride: usize,
        width: u32,
        height: u32,
        pts_us: u64,
    ) -> i32,
    pub push_audio: extern "C" fn(
        user: *mut c_void,
        handle: *mut c_void,
        samples: *const f32,
        frames: usize,
        at_us: u64,
    ) -> i32,
    pub next_packet: extern "C" fn(
        user: *mut c_void,
        handle: *mut c_void,
        out: *mut EncodedPacketC,
        buf: *mut u8,
        capacity: usize,
    ) -> i32,
    pub finish: extern "C" fn(user: *mut c_void, handle: *mut c_void) -> i32,
    pub destroy: extern "C" fn(user: *mut c_void, handle: *mut c_void),
}

// SAFETY: as for the other callbacks.
unsafe impl Send for LiveEncodeCallbacks {}
unsafe impl Sync for LiveEncodeCallbacks {}

static LIVE_ENCODERS: Mutex<Option<LiveEncodeCallbacks>> = Mutex::new(None);

/// Register (or remove) the app's live encoder.
pub fn set_live_encode_callbacks(cb: Option<LiveEncodeCallbacks>) {
    *LIVE_ENCODERS.lock().expect("live encode callbacks lock") = cb;
}

pub fn live_encode_callbacks() -> Option<LiveEncodeCallbacks> {
    *LIVE_ENCODERS.lock().expect("live encode callbacks lock")
}

static LIVE_DECODERS: Mutex<Option<LiveDecodeCallbacks>> = Mutex::new(None);

/// Register (or remove) the app's live H.264 decoder.
pub fn set_live_decode_callbacks(cb: Option<LiveDecodeCallbacks>) {
    *LIVE_DECODERS.lock().expect("live decode callbacks lock") = cb;
}

pub fn live_decode_callbacks() -> Option<LiveDecodeCallbacks> {
    *LIVE_DECODERS.lock().expect("live decode callbacks lock")
}

static CLIP_READERS: Mutex<Option<ClipReaderCallbacks>> = Mutex::new(None);

/// Register (or remove) the app's clip reader functions.
pub fn set_clip_reader_callbacks(cb: Option<ClipReaderCallbacks>) {
    *CLIP_READERS.lock().expect("clip reader callbacks lock") = cb;
}

pub fn clip_reader_callbacks() -> Option<ClipReaderCallbacks> {
    *CLIP_READERS.lock().expect("clip reader callbacks lock")
}

// SAFETY: the app promises its callbacks and `user` pointer may be used from any thread (the
// engine records and re-renders on its own threads).
unsafe impl Send for SinkCallbacks {}
unsafe impl Sync for SinkCallbacks {}
unsafe impl Send for ReaderCallbacks {}
unsafe impl Sync for ReaderCallbacks {}

static SINKS: Mutex<Option<SinkCallbacks>> = Mutex::new(None);
static READERS: Mutex<Option<ReaderCallbacks>> = Mutex::new(None);

/// Register (or, with `None`, remove) the app's MP4 writer.
pub fn set_sink_callbacks(cb: Option<SinkCallbacks>) {
    *SINKS.lock().expect("sink callbacks lock") = cb;
}

/// Register (or remove) the app's MP4 reader.
pub fn set_reader_callbacks(cb: Option<ReaderCallbacks>) {
    *READERS.lock().expect("reader callbacks lock") = cb;
}

pub fn sink_callbacks() -> Option<SinkCallbacks> {
    *SINKS.lock().expect("sink callbacks lock")
}

pub fn reader_callbacks() -> Option<ReaderCallbacks> {
    *READERS.lock().expect("reader callbacks lock")
}

/// Fills `buf` (at most `cap` bytes, UTF-8, no terminator needed) with the writer's own words for why its last call failed (or
/// what it skipped) and returns how many bytes it wrote; 0 when it has nothing to say. Optional: without it a failure reads
/// only as the call's number.
pub type ReasonFn =
    extern "C" fn(user: *mut c_void, handle: *mut c_void, buf: *mut c_char, cap: usize) -> usize;

static REASON: Mutex<Option<(ReasonFn, usize)>> = Mutex::new(None);

/// Register (or, with `None`, clear) the writer's reason callback.
pub fn set_reason_callback(user: *mut c_void, f: Option<ReasonFn>) {
    *REASON.lock().expect("reason callback lock") = f.map(|f| (f, user as usize));
}

/// The writer's own words for a failure of `handle`, empty when it gave none.
fn writer_reason(handle: *mut c_void) -> String {
    let Some((f, user)) = *REASON.lock().expect("reason callback lock") else {
        return String::new();
    };
    let mut buf = vec![0u8; 512];
    let n = f(
        user as *mut c_void,
        handle,
        buf.as_mut_ptr().cast(),
        buf.len(),
    )
    .min(buf.len());
    buf.truncate(n);
    String::from_utf8_lossy(&buf).trim().to_string()
}

/// ` — <reason>` for an error text, or nothing.
fn with_reason(handle: *mut c_void) -> String {
    let r = writer_reason(handle);
    if r.is_empty() {
        r
    } else {
        format!(": {r}")
    }
}

/// Files written through the app's callbacks.
pub struct CallbackSinks(pub SinkCallbacks);

struct CallbackSink {
    cb: SinkCallbacks,
    handle: *mut c_void,
    path: String,
    written: u64,
    /// Pictures the writer skipped (its answer 1: the encoder was behind; the file holds a gap, nothing else is lost), and the
    /// recording-clock time of the first.
    skipped: u64,
    first_skip_us: Option<u64>,
    /// The picture in the encoder's byte order, kept between pictures.
    bgra: Vec<u8>,
    /// The program's own file (the others are the sources').
    program: bool,
}

// SAFETY: see the callbacks' own promise above; the handle is only used by this sink.
unsafe impl Send for CallbackSink {}

impl SinkFactory for CallbackSinks {
    fn create(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        fps: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let c = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| RecordError::Sink("a path with a NUL byte".into()))?;
        let handle = (self.0.create)(self.0.user, c.as_ptr(), width, height, fps.num, fps.den);
        if handle.is_null() {
            return Err(RecordError::Sink(format!(
                "the app could not create {}",
                path.display()
            )));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sink = CallbackSink {
            cb: self.0,
            handle,
            path: path.display().to_string(),
            written: 0,
            skipped: 0,
            first_skip_us: None,
            bgra: Vec::new(),
            program: name.starts_with("program"),
        };
        // Only a source's own file may leave a picture out; the program (and any file made offline) waits for its writer.
        let may_skip = name.starts_with("iso-");
        Ok(Box::new(crate::writer_thread::QueuedSink::new(
            Box::new(sink),
            may_skip,
        )?))
    }
}

impl FrameSink for CallbackSink {
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        use crate::perf::STAGES;
        let (swap, write) = if self.program {
            (&STAGES.program_swap, &STAGES.program_write)
        } else {
            (&STAGES.source_swap, &STAGES.source_write)
        };
        swap.time(|| f.to_bgra_into(&mut self.bgra));
        let rc = write.time(|| {
            (self.cb.write)(
                self.cb.user,
                self.handle,
                self.bgra.as_ptr(),
                f.width,
                f.height,
                f.width * 4,
                f.pts,
            )
        });
        if rc == 1 {
            // Answer 1: the picture was not taken because this file's encoder was behind. A gap in a file, said at the end.
            self.skipped += 1;
            if !self.program {
                STAGES
                    .source_left_out
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            self.first_skip_us.get_or_insert(f.pts);
            return Ok(());
        }
        if rc != 0 {
            return Err(RecordError::Sink(format!(
                "the app could not write a picture to {} ({rc}){}",
                self.path,
                with_reason(self.handle)
            )));
        }
        self.written += 1;
        Ok(())
    }

    fn write_audio(&mut self, b: &AudioBlock) -> Result<(), RecordError> {
        let Some(f) = self.cb.write_audio else {
            return Ok(());
        };
        let rc = f(
            self.cb.user,
            self.handle,
            b.samples.as_ptr(),
            b.frames() as u32,
            u32::from(b.channels),
            b.rate,
            b.at_us,
        );
        if rc != 0 {
            return Err(RecordError::Sink(format!(
                "the app could not write audio to {} ({rc}){}",
                self.path,
                with_reason(self.handle)
            )));
        }
        Ok(())
    }

    fn carries_audio(&self) -> bool {
        self.cb.write_audio.is_some()
    }

    fn note(&self) -> Option<String> {
        (self.skipped > 0).then(|| {
            format!(
                "{} pictures were left out of its own file because the video encoder was behind (the first at {:.1} s); the file has gaps there",
                self.skipped,
                self.first_skip_us.unwrap_or(0) as f64 / 1e6
            )
        })
    }

    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        let reason_handle = self.handle;
        let n = (self.cb.finish)(self.cb.user, self.handle);
        if n < 0 {
            // The handle is released by `finish`; the writer keeps its last words in a place that outlives it.
            return Err(RecordError::Sink(format!(
                "the app could not finish {} ({n}){}",
                self.path,
                with_reason(reason_handle)
            )));
        }
        Ok(n as u64)
    }
}

/// A recorded file read through the app's decoder.
pub struct CallbackIso {
    cb: ReaderCallbacks,
    handle: *mut c_void,
    width: u32,
    height: u32,
    current: Option<Frame>,
    ahead: Option<Frame>,
    done: bool,
}

// SAFETY: as above.
unsafe impl Send for CallbackIso {}

impl CallbackIso {
    pub fn open(cb: ReaderCallbacks, path: &Path) -> Result<Self, SourceError> {
        let c = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| SourceError::Open("a path with a NUL byte".into()))?;
        let (mut w, mut h) = (0u32, 0u32);
        let handle = (cb.open)(cb.user, c.as_ptr(), &mut w, &mut h);
        if handle.is_null() || w == 0 || h == 0 {
            return Err(SourceError::Open(format!(
                "the app could not open {}",
                path.display()
            )));
        }
        Ok(CallbackIso {
            cb,
            handle,
            width: w,
            height: h,
            current: None,
            ahead: None,
            done: false,
        })
    }

    fn pull(&mut self) -> Option<Frame> {
        let mut buf = vec![0u8; self.width as usize * self.height as usize * 4];
        let mut pts = 0u64;
        let rc = (self.cb.next)(
            self.cb.user,
            self.handle,
            buf.as_mut_ptr(),
            buf.len(),
            &mut pts,
        );
        (rc == 1).then(|| Frame::new(self.width, self.height, buf, pts))
    }
}

impl Drop for CallbackIso {
    fn drop(&mut self) {
        (self.cb.close)(self.cb.user, self.handle);
    }
}

impl IsoReader for CallbackIso {
    fn frame_at(&mut self, t: Micros) -> Option<Frame> {
        if self.current.as_ref().is_some_and(|c| c.pts > t) {
            if (self.cb.rewind)(self.cb.user, self.handle) != 0 {
                return None;
            }
            self.current = None;
            self.ahead = None;
            self.done = false;
        }
        loop {
            if self.ahead.is_none() && !self.done {
                self.ahead = self.pull();
                self.done = self.ahead.is_none();
            }
            match self.ahead.take() {
                Some(f) if f.pts <= t => self.current = Some(f),
                Some(f) => {
                    self.ahead = Some(f);
                    break;
                }
                None => break,
            }
        }
        if self.current.is_none() {
            self.current = self.ahead.clone();
        }
        self.current.clone()
    }
}

/// The recorded sound of a file through the app's `read_audio` callback (48 kHz stereo), or `None`
/// when the app has none, the file has no sound, or reading failed.
pub fn callback_audio(
    cb: ReaderCallbacks,
    path: &Path,
) -> Option<crate::rerender_audio::DecodedAudio> {
    let read = cb.read_audio?;
    let c = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    let (mut w, mut h) = (0u32, 0u32);
    let handle = (cb.open)(cb.user, c.as_ptr(), &mut w, &mut h);
    if handle.is_null() {
        return None;
    }
    const CHUNK: u32 = 48_000;
    let mut samples: Vec<f32> = Vec::new();
    let mut at_frames = 0u64;
    let mut ok = true;
    loop {
        let mut buf = vec![0f32; CHUNK as usize * 2];
        let at_us = (at_frames as u128 * 1_000_000 / 48_000) as u64;
        let n = read(cb.user, handle, at_us, CHUNK, buf.as_mut_ptr());
        if n < 0 {
            ok = false;
            break;
        }
        if n == 0 {
            break; // no sound track, or the end
        }
        let real = (n as usize).min(CHUNK as usize);
        samples.extend_from_slice(&buf[..real * 2]);
        at_frames += real as u64;
        if real < CHUNK as usize {
            break;
        }
    }
    (cb.close)(cb.user, handle);
    (ok && !samples.is_empty()).then_some(crate::rerender_audio::DecodedAudio {
        rate: 48_000,
        channels: 2,
        samples,
    })
}

// ---- clips through the app's reader -------------------------------------------------------------

struct AppleVideo {
    cb: ReaderCallbacks,
    extra: ClipReaderCallbacks,
    handle: *mut c_void,
    width: u32,
    height: u32,
}

// SAFETY: see the callbacks' promise; the handle is only used by this decoder.
unsafe impl Send for AppleVideo {}

impl Drop for AppleVideo {
    fn drop(&mut self) {
        (self.cb.close)(self.cb.user, self.handle);
    }
}

impl crate::clip::VideoDecoder for AppleVideo {
    fn seek(&mut self, to_us: Micros) {
        let _ = (self.extra.seek)(self.extra.user, self.handle, to_us);
    }

    fn next(&mut self) -> Option<Frame> {
        let mut buf = vec![0u8; self.width as usize * self.height as usize * 4];
        let mut pts = 0u64;
        let rc = (self.cb.next)(
            self.cb.user,
            self.handle,
            buf.as_mut_ptr(),
            buf.len(),
            &mut pts,
        );
        (rc == 1).then(|| Frame::new(self.width, self.height, buf, pts))
    }
}

struct AppleAudio {
    cb: ReaderCallbacks,
    read: extern "C" fn(*mut c_void, *mut c_void, u64, u32, *mut f32) -> i32,
    handle: *mut c_void,
    /// The next sample frame to read.
    at: u64,
    duration_frames: u64,
}

// SAFETY: as above.
unsafe impl Send for AppleAudio {}

impl Drop for AppleAudio {
    fn drop(&mut self) {
        (self.cb.close)(self.cb.user, self.handle);
    }
}

impl crate::clip::AudioDecoder for AppleAudio {
    fn seek(&mut self, frame: u64) {
        self.at = frame;
    }

    fn next(&mut self) -> Option<Vec<f32>> {
        const CHUNK: u32 = 2_400; // 50 ms
        if self.at >= self.duration_frames {
            return None;
        }
        let mut out = vec![0f32; CHUNK as usize * 2];
        let at_us = (self.at as u128 * 1_000_000 / 48_000) as u64;
        let real = (self.read)(self.cb.user, self.handle, at_us, CHUNK, out.as_mut_ptr());
        if real <= 0 {
            return None;
        }
        let real = (real as usize).min(CHUNK as usize);
        out.truncate(real * 2);
        self.at += real as u64;
        Some(out)
    }
}

fn open_handle(cb: &ReaderCallbacks, path: &Path) -> Result<(*mut c_void, u32, u32), SourceError> {
    let c = CString::new(path.to_string_lossy().as_bytes())
        .map_err(|_| SourceError::Open("a path with a NUL byte".into()))?;
    let (mut w, mut h) = (0u32, 0u32);
    let handle = (cb.open)(cb.user, c.as_ptr(), &mut w, &mut h);
    if handle.is_null() {
        return Err(SourceError::Open(format!(
            "the app could not open {}",
            path.display()
        )));
    }
    Ok((handle, w, h))
}

/// Open a file for playing with the app's decoder, when the app registered its reader and clip
/// reader functions; `None` otherwise (the caller then uses the platform's own decoder).
pub fn open_clip(path: &Path) -> Option<Result<crate::clip::ClipParts, SourceError>> {
    let cb = reader_callbacks()?;
    let extra = clip_reader_callbacks()?;
    // One open at a time: an app's reader may refuse or stall on two at once.
    static OPEN: Mutex<()> = Mutex::new(());
    let _one = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    Some(open_clip_with(cb, extra, path))
}

fn open_clip_with(
    cb: ReaderCallbacks,
    extra: ClipReaderCallbacks,
    path: &Path,
) -> Result<crate::clip::ClipParts, SourceError> {
    let (handle, w, h) = open_handle(&cb, path)?;
    let mut c = ClipInfoC::default();
    let rc = (extra.info)(extra.user, handle, &mut c);
    if rc < 0 {
        (cb.close)(cb.user, handle);
        return Err(SourceError::Open(format!(
            "the app could not describe {}",
            path.display()
        )));
    }
    let (width, height) = if c.width > 0 && c.height > 0 {
        (c.width, c.height)
    } else {
        (w, h)
    };
    let has_video = width > 0 && height > 0;
    let info = crate::clip::ClipInfo {
        duration_us: c.duration_us,
        width,
        height,
        fps: if c.fps_den > 0 && c.fps_num > 0 {
            f64::from(c.fps_num) / f64::from(c.fps_den)
        } else {
            30.0
        },
        has_video,
        has_audio: c.has_audio != 0 && cb.read_audio.is_some(),
        rotation: c.rotation as u16,
    };
    let video: Option<Box<dyn crate::clip::VideoDecoder>> = if has_video {
        Some(Box::new(AppleVideo {
            cb,
            extra,
            handle,
            width,
            height,
        }))
    } else {
        (cb.close)(cb.user, handle);
        None
    };
    let audio: Option<Box<dyn crate::clip::AudioDecoder>> = match cb.read_audio {
        Some(read) if info.has_audio => {
            let (h2, _, _) = open_handle(&cb, path)?;
            Some(Box::new(AppleAudio {
                cb,
                read,
                handle: h2,
                at: 0,
                duration_frames: (info.duration_us as u128 * 48_000 / 1_000_000) as u64,
            }))
        }
        _ => None,
    };
    Ok(crate::clip::ClipParts { info, video, audio })
}
