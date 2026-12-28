//! Windows glue: Media Foundation cameras and capture cards, MP4 files for ISO and program
//! recording and the re-render, and output windows. The work is in
//! `snapeye_platform::studio_win`; these wrap it in `studio-video`'s traits.

use std::path::Path;

use snapeye_core::camera::CameraChoice;
use snapeye_platform::studio_win as w;
use studio_core::time::{Fps, Micros};

use crate::frame::Frame;
use crate::outputs::OutputSurface;
use crate::record::{FrameSink, RecordError, SinkFactory};
use crate::rerender::IsoReader;
use crate::sources::{CameraDevice, CameraProvider, ShowClock, SourceError, VideoSource};

/// Cameras and capture cards (a capture card is a camera to Windows). The device name `test`
/// opens SnapEye's built-in test-pattern camera, for CI.
pub struct WinCameras;

impl CameraProvider for WinCameras {
    fn list(&self) -> Vec<CameraDevice> {
        w::list_cameras()
            .into_iter()
            .map(|c| CameraDevice {
                id: c.name.clone(),
                name: c.name,
            })
            .collect()
    }

    fn open(&self, device: &str, clock: &ShowClock) -> Result<Box<dyn VideoSource>, SourceError> {
        let cam = w::open_camera(&CameraChoice::parse(device), None)
            .map_err(|e| SourceError::Open(e.to_string()))?;
        Ok(Box::new(WinCamera {
            cam,
            anchor_device_100ns: w::now_100ns(),
            anchor_show: clock.now(),
            last_seq: 0,
            last_at_100ns: None,
        }))
    }
}

struct WinCamera {
    cam: w::Camera,
    anchor_device_100ns: i64,
    anchor_show: Micros,
    last_seq: u64,
    /// The device time of the last picture handed on. The camera thread stores a picture and then
    /// counts it, so a poll between the two sees the old count with the new picture, and the next
    /// poll sees a new count with that same picture: it must not be delivered twice.
    last_at_100ns: Option<i64>,
}

impl VideoSource for WinCamera {
    fn poll(&mut self, _now: Micros) -> Option<Frame> {
        let seq = self.cam.latest.seq();
        if seq == self.last_seq {
            return None;
        }
        self.last_seq = seq;
        let f = self.cam.latest.get()?;
        if self.last_at_100ns.is_some_and(|t| f.at_100ns <= t) {
            return None;
        }
        self.last_at_100ns = Some(f.at_100ns);
        let pts = ShowClock::from_device(
            f.at_100ns / 10,
            self.anchor_device_100ns / 10,
            self.anchor_show,
        );
        let mut rgba = Vec::with_capacity(f.bgra.len());
        for p in f.bgra.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
        Some(Frame::new(f.width, f.height, rgba, pts))
    }
    fn size(&self) -> Option<(u32, u32)> {
        Some((self.cam.width, self.cam.height))
    }
    fn describe(&self) -> String {
        self.cam.name.clone()
    }
}

/// MP4 files through Media Foundation (a hardware encoder when there is one).
pub struct Mp4Sinks {
    pub hardware: bool,
}

/// What the writer thread is told to do.
enum Cmd {
    Picture { bgra: Vec<u8>, pts_100ns: i64 },
    Sound(Vec<f32>),
}

/// An MP4 writer on its own thread behind a bounded queue, so the engine's tick never waits for
/// the encoder (a software H.264 encode of a 720p picture takes a good part of a frame time, and
/// the first write can take far longer while the transform starts up). The sound is trimmed the
/// way the GStreamer writer does it: the first 1024 frames dropped (the AAC encoder's delay puts
/// the rest back in place) and the last 1024 held back (its padding brings the length back to the
/// true one). Whether Media Foundation's MP4 sink already hides that delay is measured by the
/// strict sync test on a Windows runner, not assumed.
struct Mp4Sink {
    tx: Option<std::sync::mpsc::SyncSender<Cmd>>,
    thread: Option<std::thread::JoinHandle<Result<u64, String>>>,
    width: u32,
    audio: bool,
    channels: u8,
    audio_skip: usize,
    audio_hold: Vec<f32>,
    /// One picture period, and whether a picture has been written yet: the file must start at its
    /// clock zero even when the first picture arrives late (a slow tick), as the GStreamer
    /// writer's does, or the video would start late and end short of the sound.
    frame_us: u64,
    started: bool,
    /// What was handed to the writer, for the line `finish` prints: sound frames, the chunks they
    /// came in, pictures, and the stamp of the last picture (µs). When a file's sound is longer than
    /// the recording this says whether the writer was given too much or made too much of it.
    fed_sound_frames: u64,
    fed_chunks: u64,
    fed_pictures: u64,
    last_picture_us: u64,
}

const AAC_DELAY: usize = 1024;

impl Mp4Sink {
    fn new(writer: w::Mp4Writer, width: u32, audio: Option<(u32, u8)>, frame_us: u64) -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Cmd>(24);
        let thread = std::thread::Builder::new()
            .name("studio-mp4-writer".into())
            .spawn(move || -> Result<u64, String> {
                let mut writer = writer;
                let mut failed: Option<String> = None;
                for cmd in rx {
                    if failed.is_some() {
                        continue; // keep draining so the sender is never stuck
                    }
                    let r = match cmd {
                        Cmd::Picture { bgra, pts_100ns } => {
                            writer.write_bgra(&bgra, width, pts_100ns)
                        }
                        Cmd::Sound(s) => writer.write_audio_f32(&s),
                    };
                    if let Err(e) = r {
                        failed = Some(e.to_string());
                    }
                }
                match failed {
                    Some(e) => Err(e),
                    None => writer.finish().map_err(|e| e.to_string()),
                }
            })
            .expect("a thread can be spawned");
        Mp4Sink {
            tx: Some(tx),
            thread: Some(thread),
            width,
            audio: audio.is_some(),
            channels: audio.map_or(2, |a| a.1),
            audio_skip: AAC_DELAY * usize::from(audio.map_or(2, |a| a.1)),
            audio_hold: Vec::new(),
            frame_us,
            started: false,
            fed_sound_frames: 0,
            fed_chunks: 0,
            fed_pictures: 0,
            last_picture_us: 0,
        }
    }

    fn send(&self, c: Cmd) -> Result<(), RecordError> {
        self.tx
            .as_ref()
            .ok_or_else(|| RecordError::Sink("the file is already finished".into()))?
            .send(c)
            .map_err(|_| RecordError::Sink("the MP4 writer stopped".into()))
    }
}

impl FrameSink for Mp4Sink {
    fn write_audio(&mut self, b: &studio_core::audio_track::AudioBlock) -> Result<(), RecordError> {
        if !self.audio {
            return Ok(());
        }
        let cut = self.audio_skip.min(b.samples.len());
        self.audio_skip -= cut;
        self.audio_hold.extend_from_slice(&b.samples[cut..]);
        let hold = AAC_DELAY * usize::from(self.channels);
        if self.audio_hold.len() > hold {
            let out = self.audio_hold.len() - hold;
            let chunk: Vec<f32> = self.audio_hold.drain(..out).collect();
            self.fed_sound_frames += (chunk.len() / usize::from(self.channels.max(1))) as u64;
            self.fed_chunks += 1;
            self.send(Cmd::Sound(chunk))?;
        }
        Ok(())
    }
    fn carries_audio(&self) -> bool {
        self.audio
    }
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        let _ = self.width;
        if !self.started {
            self.started = true;
            // The first picture came more than a picture period after time zero: show it from
            // zero too.
            if f.pts >= self.frame_us {
                self.send(Cmd::Picture {
                    bgra: f.to_bgra(),
                    pts_100ns: 0,
                })?;
            }
        }
        self.fed_pictures += 1;
        self.last_picture_us = f.pts;
        self.send(Cmd::Picture {
            bgra: f.to_bgra(),
            pts_100ns: (f.pts * 10) as i64,
        })
    }
    fn finish(mut self: Box<Self>) -> Result<u64, RecordError> {
        if self.audio {
            eprintln!(
                "studio-mp4: the writer was given {} frames of sound ({:.3} s) in {} chunks, {} pictures, the last stamped {:.3} s",
                self.fed_sound_frames,
                self.fed_sound_frames as f64 / 48_000.0,
                self.fed_chunks,
                self.fed_pictures,
                self.last_picture_us as f64 / 1e6,
            );
        }
        drop(self.tx.take()); // the thread drains its queue, then finishes the file
        match self.thread.take() {
            Some(t) => t
                .join()
                .map_err(|_| RecordError::Sink("the MP4 writer thread stopped".into()))?
                .map_err(RecordError::Sink),
            None => Err(RecordError::Sink("the file is already finished".into())),
        }
    }
}

/// What to tell the user when the writer could not be made. Windows N editions ship without the
/// media codecs (no H.264 or AAC encoder), which Microsoft offers as the Media Feature Pack; when
/// the failure looks like a missing encoder, say so in these words (so every host shows the same).
///
/// UNVERIFIED on a real Windows machine: the Settings path (Windows 11: Settings > System >
/// Optional features; Windows 10: Settings > Apps > Optional features) and the exact HRESULTs. To
/// be confirmed by hand on an N edition (a manual gate item).
pub const MEDIA_FEATURE_PACK_HINT: &str = "Windows N editions need the Media Feature Pack. Open Settings > System > Optional features (or Apps > Optional features on Windows 10) > View features, search for \"Media Feature Pack\", install it and restart SnapEye.";

pub fn explain_writer_error(e: &str) -> String {
    let low = e.to_lowercase();
    let codec_missing = [
        "encoder",
        "h.264",
        "h264",
        "0xc00d5212",
        "0xc00d36b4",
        "0xc00d36fa",
        "codec",
        "transform",
    ]
    .iter()
    .any(|k| low.contains(k));
    if codec_missing {
        format!("No H.264 encoder is available ({e}). {MEDIA_FEATURE_PACK_HINT}")
    } else {
        e.to_string()
    }
}

impl SinkFactory for Mp4Sinks {
    fn create_av(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        fps: Fps,
        audio: Option<crate::record::AudioFormat>,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let writer = w::Mp4Writer::create_with_audio(
            path,
            width,
            height,
            fps.nominal(),
            self.hardware,
            audio.map(|a| (a.rate, a.channels)),
        )
        .map_err(|e| RecordError::Sink(explain_writer_error(&e.to_string())))?;
        Ok(Box::new(Mp4Sink::new(
            writer,
            width,
            audio.map(|a| (a.rate, a.channels)),
            1_000_000 / u64::from(fps.nominal().max(1)),
        )))
    }

    fn create(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        fps: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let writer = w::Mp4Writer::create(path, width, height, fps.nominal(), self.hardware)
            .map_err(|e| RecordError::Sink(explain_writer_error(&e.to_string())))?;
        Ok(Box::new(Mp4Sink::new(
            writer,
            width,
            None,
            1_000_000 / u64::from(fps.nominal().max(1)),
        )))
    }
}

/// An ISO or program MP4 as a re-render input.
pub struct Mp4Iso {
    reader: w::Mp4Reader,
    current: Option<Frame>,
    ahead: Option<Frame>,
    done: bool,
    /// The first picture's stamp: the H.264 encoder starts a frame late, files begin at zero.
    origin: Option<Micros>,
}

impl Mp4Iso {
    pub fn open(path: &Path) -> Result<Self, SourceError> {
        let reader = w::Mp4Reader::open(path).map_err(|e| SourceError::Open(e.to_string()))?;
        Ok(Mp4Iso {
            reader,
            current: None,
            ahead: None,
            done: false,
            origin: None,
        })
    }

    fn pull(&mut self) -> Option<Frame> {
        let d = self.reader.next_frame().ok()??;
        let mut rgba = Vec::with_capacity(d.bgra.len());
        for p in d.bgra.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
        let pts = (d.pts_100ns.max(0) / 10) as Micros;
        let origin = *self.origin.get_or_insert(pts);
        Some(Frame::new(d.width, d.height, rgba, pts - origin))
    }
}

impl IsoReader for Mp4Iso {
    fn frame_at(&mut self, t: Micros) -> Option<Frame> {
        if self.current.as_ref().is_some_and(|c| c.pts > t) {
            // Asked for an earlier time than the one we are at: start over.
            if self.reader.rewind().is_err() {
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
            // Before the first picture's stamp (an encoder may start a little after zero): show it.
            self.current = self.ahead.clone();
        }
        self.current.clone()
    }
}

/// A window on a screen.
pub struct WinOutput {
    window: w::OutputWindow,
    name: String,
}

impl WinOutput {
    pub fn open(name: &str, place: w::OutputPlacement) -> Result<Self, SourceError> {
        let window =
            w::OutputWindow::open(name, place).map_err(|e| SourceError::Open(e.to_string()))?;
        Ok(WinOutput {
            window,
            name: name.into(),
        })
    }

    pub fn presented(&self) -> u64 {
        self.window.presented()
    }
}

impl OutputSurface for WinOutput {
    fn present(&mut self, frame: &Frame) {
        self.window
            .present(&frame.to_bgra(), frame.width, frame.height);
    }
    fn describe(&self) -> String {
        format!("window {}", self.name)
    }
}

#[cfg(test)]
mod hint_tests {
    use super::*;

    #[test]
    fn a_missing_encoder_gets_the_media_feature_pack_words_and_other_errors_stay_as_they_are() {
        let m = explain_writer_error("could not find an H.264 encoder (0xC00D5212)");
        assert!(
            m.contains("Media Feature Pack") && m.contains("Optional features"),
            "{m}"
        );
        assert_eq!(explain_writer_error("disk full"), "disk full");
    }
}
