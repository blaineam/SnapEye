//! MP4 files on macOS and Linux (and anywhere GStreamer is installed): the ISO and program
//! recordings and the re-render's inputs, using the platform's own encoder (VideoToolbox on a
//! Mac, VA-API / NVENC / V4L2 where there is hardware, x264 or OpenH264 otherwise).
//!
//! GStreamer runs as a separate `gst-launch-1.0` process fed through a pipe, so SnapEye (AGPL)
//! links none of it, the same arm's-length route the screen recorder takes. Pictures go in as raw
//! BGRA on stdin; the file is on a constant frame grid, so a picture that arrives late is
//! preceded by copies of the one before it, and one that arrives early is dropped.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

use studio_core::time::{Fps, Micros};

use crate::frame::Frame;
use crate::record::{FrameSink, RecordError, SinkFactory};
use crate::rerender::IsoReader;
use crate::sources::SourceError;

/// An H.264 encoder element and its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoder {
    pub element: &'static str,
    pub label: &'static str,
    pub hardware: bool,
}

/// Encoders to try, best first, from what is installed. `mac` puts VideoToolbox first. Pure, so
/// every combination is tested on every OS; `GstSinks` probes each in turn on a real machine
/// (an installed plugin does not mean its device works).
pub fn encoder_candidates(has: &dyn Fn(&str) -> bool, hardware: bool, mac: bool) -> Vec<Encoder> {
    let mut list = Vec::new();
    let mut add = |element: &'static str, label: &'static str, hw: bool| {
        if has(element) {
            list.push(Encoder {
                element,
                label,
                hardware: hw,
            });
        }
    };
    if hardware {
        if mac {
            add("vtenc_h264_hw", "H.264 (VideoToolbox hardware)", true);
        }
        add("vah264enc", "H.264 (VA-API)", true);
        add("nvh264enc", "H.264 (NVENC)", true);
    }
    if mac {
        add("vtenc_h264", "H.264 (VideoToolbox)", false);
    }
    add("x264enc", "H.264 (software, x264)", false);
    add("openh264enc", "H.264 (software, OpenH264)", false);
    list
}

/// The encoder element with settings for `kbps`: no B-frames, so times only go forward.
pub fn encoder_fragment(e: &Encoder, kbps: u32, fps: u32) -> String {
    match e.element {
        "x264enc" => format!(
            "x264enc bitrate={kbps} speed-preset=veryfast tune=zerolatency key-int-max={} bframes=0 ! video/x-h264,profile=main",
            fps * 2
        ),
        "openh264enc" => format!("openh264enc bitrate={}", kbps * 1000),
        "vtenc_h264" | "vtenc_h264_hw" => format!(
            "{} bitrate={kbps} allow-frame-reordering=false realtime=true",
            e.element
        ),
        other => format!("{other} bitrate={kbps}"),
    }
}

/// Bits per second worth spending on a picture of this size and rate (in kbit/s).
pub fn auto_kbps(w: u32, h: u32, fps: u32) -> u32 {
    ((w as u64 * h as u64 * fps as u64) / 10_000).clamp(1_000, 60_000) as u32
}

/// The `gst-launch-1.0` arguments that write BGRA from stdin to an MP4 file.
pub fn write_pipeline(path: &Path, w: u32, h: u32, fps: u32, enc: &Encoder) -> Vec<String> {
    let head = format!(
        "fdsrc fd=0 ! rawvideoparse format=bgra width={w} height={h} framerate={fps}/1 ! videoconvert ! {} ! h264parse ! mp4mux ! filesink",
        encoder_fragment(enc, auto_kbps(w, h, fps), fps)
    );
    let mut args: Vec<String> = vec!["-e".into(), "-q".into()];
    args.extend(head.split_whitespace().map(String::from));
    // The path is one argument whatever it holds; GStreamer's parser takes the quotes off.
    args.push(format!("location=\"{}\"", path.display()));
    args
}

/// The arguments that decode an MP4 to raw RGBA on stdout.
pub fn read_pipeline(path: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-q".into(),
        "filesrc".into(),
        format!("location=\"{}\"", path.display()),
    ];
    args.extend(
        "! decodebin ! videoconvert ! video/x-raw,format=RGBA ! fdsink fd=1"
            .split_whitespace()
            .map(String::from),
    );
    args
}

/// The arguments that decode a video, alpha and all, to numbered PNG files in `dir`.
pub fn png_pipeline(path: &Path, dir: &Path) -> Vec<String> {
    let mut args = vec![
        "-q".to_string(),
        "filesrc".into(),
        format!("location=\"{}\"", path.display()),
    ];
    args.extend(
        "! decodebin ! videoconvert ! video/x-raw,format=RGBA ! pngenc ! multifilesink"
            .split_whitespace()
            .map(String::from),
    );
    args.push(format!("location=\"{}\"", dir.join("f%05d.png").display()));
    args
}

/// Decode a video with alpha to `dir/f00000.png`, `f00001.png`, ...
pub fn decode_to_pngs(path: &Path, dir: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("{} does not exist", path.display()));
    }
    let out = Command::new("gst-launch-1.0")
        .args(png_pipeline(path, dir))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not start GStreamer: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "GStreamer could not decode {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Is a GStreamer element installed?
pub fn has_element(name: &str) -> bool {
    Command::new("gst-inspect-1.0")
        .args(["--exists", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// True when `gst-launch-1.0` can be run at all.
pub fn available() -> bool {
    Command::new("gst-launch-1.0")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn encoder_works(e: &Encoder) -> bool {
    let frag = encoder_fragment(e, 1000, 25);
    let line = format!(
        "videotestsrc num-buffers=5 ! video/x-raw,width=128,height=96,framerate=25/1 ! videoconvert ! {frag} ! fakesink"
    );
    Command::new("gst-launch-1.0")
        .args(["-q"])
        .args(line.split_whitespace())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The first encoder that really runs here.
pub fn pick_encoder(hardware: bool) -> Option<Encoder> {
    encoder_candidates(&has_element, hardware, cfg!(target_os = "macos"))
        .into_iter()
        .find(encoder_works)
}

/// MP4 files through the platform's encoder.
pub struct GstSinks {
    encoder: Encoder,
}

impl GstSinks {
    /// `None` when GStreamer or an H.264 encoder is not installed.
    pub fn new(hardware: bool) -> Option<Self> {
        if !available() {
            return None;
        }
        pick_encoder(hardware).map(|encoder| GstSinks { encoder })
    }

    pub fn encoder(&self) -> &Encoder {
        &self.encoder
    }
}

impl SinkFactory for GstSinks {
    fn create(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        fps: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let (ew, eh) = (width & !1, height & !1);
        let args = write_pipeline(path, ew, eh, fps.nominal(), &self.encoder);
        let mut child = Command::new("gst-launch-1.0")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| RecordError::Sink(format!("could not start GStreamer: {e}")))?;
        let stdin = child.stdin.take();
        Ok(Box::new(GstSink {
            child,
            stdin,
            width,
            ew: ew as usize,
            eh: eh as usize,
            fps,
            next: 0,
            last: None,
            path: path.to_path_buf(),
        }))
    }
}

struct GstSink {
    child: Child,
    stdin: Option<ChildStdin>,
    /// The width pictures arrive with (the file is that rounded down to even).
    width: u32,
    ew: usize,
    eh: usize,
    fps: Fps,
    /// The next grid slot to fill.
    next: u64,
    last: Option<Vec<u8>>,
    path: PathBuf,
}

impl GstSink {
    fn put(&mut self, bgra: &[u8]) -> Result<(), RecordError> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(RecordError::Sink("the file is already finished".into()));
        };
        stdin.write_all(bgra).map_err(|e| {
            RecordError::Sink(format!(
                "GStreamer stopped taking pictures ({e}) for {}",
                self.path.display()
            ))
        })?;
        self.next += 1;
        Ok(())
    }
}

impl FrameSink for GstSink {
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        let w = f.width as usize;
        if w < self.ew || (f.height as usize) < self.eh || f.width != self.width {
            return Err(RecordError::Sink("picture is smaller than the file".into()));
        }
        let mut out = Vec::with_capacity(self.ew * self.eh * 4);
        for y in 0..self.eh {
            let row = &f.rgba[y * w * 4..y * w * 4 + self.ew * 4];
            for p in row.as_chunks::<4>().0 {
                out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
        let slot = self.fps.frame_at(f.pts);
        if slot < self.next {
            return Ok(()); // another picture already holds this slot
        }
        // Fill any gap with the picture before (or this one, at the very start).
        let filler = self.last.take().unwrap_or_else(|| out.clone());
        while self.next < slot {
            self.put(&filler)?;
        }
        self.put(&out)?;
        self.last = Some(out);
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<u64, RecordError> {
        drop(self.stdin.take()); // end of input: GStreamer ends the stream and closes the file
        let mut err = String::new();
        if let Some(mut e) = self.child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let status = self
            .child
            .wait()
            .map_err(|e| RecordError::Sink(format!("GStreamer did not finish: {e}")))?;
        if !status.success() {
            return Err(RecordError::Sink(format!(
                "GStreamer failed on {} ({status}): {}",
                self.path.display(),
                err.trim()
            )));
        }
        Ok(self.next)
    }
}

/// An MP4 written by `GstSinks` as a re-render input: decodes in order, rewinds by starting over.
pub struct GstIso {
    path: PathBuf,
    width: u32,
    height: u32,
    fps: Fps,
    child: Option<Child>,
    next: u64,
    current: Option<Frame>,
    ahead: Option<Frame>,
    done: bool,
}

impl GstIso {
    /// `width` and `height` are those the file was recorded with (they are rounded down to even,
    /// as the writer does); `fps` is the recording's.
    pub fn open(path: &Path, width: u32, height: u32, fps: Fps) -> Result<Self, SourceError> {
        if !path.exists() {
            return Err(SourceError::Open(format!(
                "{} does not exist",
                path.display()
            )));
        }
        let mut s = GstIso {
            path: path.to_path_buf(),
            width: width & !1,
            height: height & !1,
            fps,
            child: None,
            next: 0,
            current: None,
            ahead: None,
            done: false,
        };
        s.start()?;
        Ok(s)
    }

    fn start(&mut self) -> Result<(), SourceError> {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let child = Command::new("gst-launch-1.0")
            .args(read_pipeline(&self.path))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| SourceError::Open(format!("could not start GStreamer: {e}")))?;
        self.child = Some(child);
        self.next = 0;
        Ok(())
    }

    fn pull(&mut self) -> Option<Frame> {
        let child = self.child.as_mut()?;
        let out = child.stdout.as_mut()?;
        let mut buf = vec![0u8; self.width as usize * self.height as usize * 4];
        out.read_exact(&mut buf).ok()?;
        let pts = self.fps.time_of(self.next);
        self.next += 1;
        Some(Frame::new(self.width, self.height, buf, pts))
    }
}

impl Drop for GstIso {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl IsoReader for GstIso {
    fn frame_at(&mut self, t: Micros) -> Option<Frame> {
        if self.current.as_ref().is_some_and(|c| c.pts > t) {
            self.start().ok()?;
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
