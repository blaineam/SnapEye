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
        }))
    }
}

struct WinCamera {
    cam: w::Camera,
    anchor_device_100ns: i64,
    anchor_show: Micros,
    last_seq: u64,
}

impl VideoSource for WinCamera {
    fn poll(&mut self, _now: Micros) -> Option<Frame> {
        let seq = self.cam.latest.seq();
        if seq == self.last_seq {
            return None;
        }
        self.last_seq = seq;
        let f = self.cam.latest.get()?;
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

struct Mp4Sink {
    writer: w::Mp4Writer,
    width: u32,
}

impl FrameSink for Mp4Sink {
    fn write_audio(&mut self, b: &studio_core::audio_track::AudioBlock) -> Result<(), RecordError> {
        self.writer
            .write_audio_f32(&b.samples)
            .map_err(|e| RecordError::Sink(e.to_string()))
    }
    fn carries_audio(&self) -> bool {
        self.writer.has_audio()
    }
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        self.writer
            .write_bgra(&f.to_bgra(), self.width, (f.pts * 10) as i64)
            .map_err(|e| RecordError::Sink(e.to_string()))
    }
    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        self.writer
            .finish()
            .map_err(|e| RecordError::Sink(e.to_string()))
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
        .map_err(|e| RecordError::Sink(e.to_string()))?;
        Ok(Box::new(Mp4Sink { writer, width }))
    }

    fn create(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        fps: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let writer = w::Mp4Writer::create(path, width, height, fps.nominal(), self.hardware)
            .map_err(|e| RecordError::Sink(e.to_string()))?;
        Ok(Box::new(Mp4Sink { writer, width }))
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
