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

/// Files written through the app's callbacks.
pub struct CallbackSinks(pub SinkCallbacks);

struct CallbackSink {
    cb: SinkCallbacks,
    handle: *mut c_void,
    path: String,
    written: u64,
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
        Ok(Box::new(CallbackSink {
            cb: self.0,
            handle,
            path: path.display().to_string(),
            written: 0,
        }))
    }
}

impl FrameSink for CallbackSink {
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        let bgra = f.to_bgra();
        let rc = (self.cb.write)(
            self.cb.user,
            self.handle,
            bgra.as_ptr(),
            f.width,
            f.height,
            f.width * 4,
            f.pts,
        );
        if rc != 0 {
            return Err(RecordError::Sink(format!(
                "the app could not write a picture to {} ({rc})",
                self.path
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
                "the app could not write audio to {} ({rc})",
                self.path
            )));
        }
        Ok(())
    }

    fn carries_audio(&self) -> bool {
        self.cb.write_audio.is_some()
    }

    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        let n = (self.cb.finish)(self.cb.user, self.handle);
        if n < 0 {
            return Err(RecordError::Sink(format!(
                "the app could not finish {} ({n})",
                self.path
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
