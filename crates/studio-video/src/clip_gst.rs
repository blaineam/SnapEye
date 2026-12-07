//! Clips through GStreamer (macOS and Linux): the picture and the sound are decoded by two
//! `gst-launch-1.0` processes (arm's length, like the file readers), each writing raw data to a
//! pipe. A seek restarts the process and decodes forward to the target, so a far seek costs the
//! time it takes to decode up to it (a bumper or a walk-in loop: instant; a long talk: not).
//!
//! The picture is made a constant rate (`videorate`) at the clip's nominal rate, so a clip of
//! variable frame rate plays at the right speed, and keeps its alpha channel (VP9 with alpha,
//! ProRes 4444). Rotation metadata is not applied on this path.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

use studio_core::time::Micros;

use crate::clip::{AudioDecoder, ClipInfo, ClipParts, VideoDecoder};
use crate::frame::Frame;
use crate::sources::SourceError;

/// Parse the text `gst-discoverer-1.0` prints.
pub fn parse_discoverer(text: &str) -> Option<(ClipInfo, (u32, u32))> {
    let mut duration_us = None;
    let (mut w, mut h) = (0u32, 0u32);
    let mut fps = 0.0f64;
    let mut fps_frac = (30u32, 1u32);
    let (mut has_video, mut has_audio) = (false, false);
    for line in text.lines() {
        let l = line.trim();
        if let Some(d) = l.strip_prefix("Duration:") {
            // 0:00:01.021200000
            let parts: Vec<&str> = d.trim().split(':').collect();
            if let [h_, m, s] = parts.as_slice() {
                let secs: f64 = s.parse().ok()?;
                duration_us = Some(
                    ((h_.parse::<f64>().ok()? * 3600.0 + m.parse::<f64>().ok()? * 60.0 + secs)
                        * 1e6) as Micros,
                );
            }
        } else if l.starts_with("video #") {
            has_video = true;
        } else if l.starts_with("audio #") {
            has_audio = true;
        } else if let Some(v) = l.strip_prefix("Width:") {
            w = v.trim().parse().unwrap_or(w);
        } else if let Some(v) = l.strip_prefix("Height:") {
            h = v.trim().parse().unwrap_or(h);
        } else if let Some(v) = l.strip_prefix("Frame rate:") {
            if let Some((n, d)) = v.trim().split_once('/') {
                if let (Ok(n), Ok(d)) = (n.parse::<u32>(), d.parse::<u32>()) {
                    if n > 0 && d > 0 {
                        fps = f64::from(n) / f64::from(d);
                        fps_frac = (n, d);
                    }
                }
            }
        }
    }
    let info = ClipInfo {
        duration_us: duration_us?,
        width: w,
        height: h,
        fps: if fps > 0.0 { fps } else { 30.0 },
        has_video,
        has_audio,
        rotation: 0,
    };
    Some((info, fps_frac))
}

/// What `gst-discoverer-1.0` says this computer cannot decode in a file it could otherwise read
/// (it still exits well, and the clip would play as nothing): a missing picture decoder, or a
/// missing sound decoder when the file is only sound.
pub fn missing_decoder(text: &str) -> Option<String> {
    let has_video = text.lines().any(|l| l.trim().starts_with("video"));
    let after = &text[text.find("Missing plugins")?..];
    // (gstreamer|1.0|gst-discoverer-1.0|H.264 (High Profile) decoder|decoder-video/x-h264, ...)
    after.lines().find_map(|l| {
        let mut f = l.trim().trim_start_matches('(').split('|').skip(3);
        let (what, detail) = (f.next()?, f.next()?);
        let wanted = detail.starts_with("decoder-video")
            || (!has_video && detail.starts_with("decoder-audio"));
        wanted.then(|| {
            let hint = decoder_hint(std::env::consts::OS, detail);
            format!("This computer has no {what}, so SnapEye can't play this file. {hint}")
        })
    })
}

/// What to do about a missing decoder, in words for the system the engine is running on.
pub fn decoder_hint(os: &str, detail: &str) -> &'static str {
    if os != "linux" {
        return needs_gstreamer(os);
    }
    if detail.starts_with("decoder-video/x-h264") {
        "Install gstreamer1.0-libav (Debian, Ubuntu), gst-libav (Arch) or gstreamer1-plugin-openh264 (Fedora)."
    } else {
        "Install the GStreamer plug-in that provides it."
    }
}

/// Said when there is no GStreamer to read files with. Only Linux builds ship this way: the Mac
/// and iPhone apps read files with AVFoundation, so there it means the engine was built from
/// source without the app around it.
pub fn needs_gstreamer(os: &str) -> &'static str {
    if os == "linux" {
        "SnapEye needs GStreamer to read video and sound files. On Debian or Ubuntu install gstreamer1.0-tools, gstreamer1.0-plugins-base-apps, gstreamer1.0-plugins-good and gstreamer1.0-libav; on Fedora gstreamer1-plugins-base-tools, gstreamer1-plugins-good and gstreamer1-plugin-openh264."
    } else {
        "The SnapEye app reads video and sound files with the system's own AVFoundation. This copy of the engine was built without the app's reader; to use it on its own, install GStreamer (brew install gstreamer)."
    }
}

/// What a file is, without decoding it.
pub fn probe(path: &Path) -> Result<(ClipInfo, (u32, u32)), SourceError> {
    if !crate::gstmedia::available() {
        return Err(SourceError::Missing(
            needs_gstreamer(std::env::consts::OS).into(),
        ));
    }
    let uri = format!("file://{}", path.display());
    let out = Command::new("gst-discoverer-1.0")
        .arg(&uri)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            SourceError::Missing(format!("{} ({e})", needs_gstreamer(std::env::consts::OS)))
        })?;
    let text = String::from_utf8_lossy(&out.stdout);
    if let Some(m) = missing_decoder(&text) {
        return Err(SourceError::Missing(m));
    }
    if !out.status.success() {
        return Err(SourceError::Open(format!(
            "{} could not be read: {}",
            path.display(),
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .last()
                .unwrap_or("")
                .trim()
        )));
    }
    parse_discoverer(&text)
        .ok_or_else(|| SourceError::Open(format!("{}: no duration found", path.display())))
}

/// The arguments of the pipeline that writes raw RGBA pictures at a constant rate.
pub fn video_pipeline(path: &Path, fps: (u32, u32)) -> Vec<String> {
    let mut a = vec![
        "-q".to_string(),
        "filesrc".into(),
        format!("location=\"{}\"", path.display()),
    ];
    a.extend(
        format!(
            "! decodebin ! videoconvert ! videorate ! video/x-raw,format=RGBA,framerate={}/{} ! fdsink fd=1 sync=false",
            fps.0, fps.1
        )
        .split_whitespace()
        .map(String::from),
    );
    a
}

/// The arguments of the pipeline that writes 48 kHz stereo float sound.
pub fn audio_pipeline(path: &Path) -> Vec<String> {
    let mut a = vec![
        "-q".to_string(),
        "filesrc".into(),
        format!("location=\"{}\"", path.display()),
    ];
    a.extend(
        "! decodebin name=d d. ! queue ! audioconvert ! audioresample ! audio/x-raw,format=F32LE,layout=interleaved,rate=48000,channels=2 ! fdsink fd=1 sync=false"
            .split_whitespace()
            .map(String::from),
    );
    a
}

struct Pipe {
    child: std::sync::Arc<std::sync::Mutex<Child>>,
    out: ChildStdout,
    /// Something has come out of it (the first answer is allowed longer: starting takes a while).
    fed: bool,
    /// How long the first answer may take.
    start_patience: std::time::Duration,
}

/// Where a decoder's current process can be reached from another thread, to stop a read that is
/// waiting on it (dropping a clip must not wait for a decoder that has not answered yet).
#[derive(Clone, Default)]
struct Killer(std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<std::sync::Mutex<Child>>>>>);

impl Killer {
    fn set(&self, c: &std::sync::Arc<std::sync::Mutex<Child>>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(c.clone());
    }

    fn handle(&self) -> crate::clip::AbortFn {
        let k = self.clone();
        std::sync::Arc::new(move || {
            let child = k.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(c) = child {
                let _ = c.lock().unwrap_or_else(|e| e.into_inner()).kill();
            }
        })
    }
}

impl Pipe {
    fn spawn(args: &[String], killer: &Killer) -> Option<Pipe> {
        let mut cmd = Command::new("gst-launch-1.0");
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        crate::gst_guard::prepare(&mut cmd);
        let mut child = cmd.spawn().ok()?;
        let Some(out) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        };
        crate::gst_guard::track(child.id());
        let child = std::sync::Arc::new(std::sync::Mutex::new(child));
        killer.set(&child);
        Some(Pipe {
            child,
            out,
            fed: false,
            start_patience: crate::clip::PREP_TIMEOUT,
        })
    }
}

/// A decoder process that has given nothing for this long while being read is hung (a local
/// file decodes far faster; `gst-launch-1.0` has been seen never to end): it is restarted.
const STALLED: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a decoder process just started may stay silent before it is started once more (the
/// second one is given [`crate::clip::PREP_TIMEOUT`], for a computer that is merely slow).
const FIRST_ANSWER: std::time::Duration = std::time::Duration::from_secs(5);

/// Read from a decoder's pipe, giving up with `TimedOut` when nothing arrives for `patience`.
pub fn read_or_stall(
    out: &mut (impl Read + std::os::fd::AsRawFd),
    buf: &mut [u8],
    patience: std::time::Duration,
) -> std::io::Result<usize> {
    let mut fd = libc::pollfd {
        fd: out.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = patience.as_millis().min(i32::MAX as u128) as i32;
    loop {
        // SAFETY: one valid pollfd, for a descriptor `out` keeps open during the call.
        match unsafe { libc::poll(&mut fd, 1, ms) } {
            0 => return Err(std::io::ErrorKind::TimedOut.into()),
            n if n > 0 => return out.read(buf),
            _ => {
                let e = std::io::Error::last_os_error();
                if e.kind() != std::io::ErrorKind::Interrupted {
                    return Err(e);
                }
            }
        }
    }
}

/// The decoder process stopped answering.
struct Stalled;

impl Pipe {
    /// Fill `buf` from the process; fewer bytes mean it ended.
    fn fill(&mut self, buf: &mut [u8]) -> Result<usize, Stalled> {
        let mut got = 0;
        while got < buf.len() {
            let patience = if self.fed {
                STALLED
            } else {
                self.start_patience
            };
            match read_or_stall(&mut self.out, &mut buf[got..], patience) {
                Ok(0) => break,
                Ok(n) => {
                    got += n;
                    self.fed = true;
                }
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => return Err(Stalled),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        Ok(got)
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let mut c = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = c.kill();
        let _ = c.wait();
        crate::gst_guard::untrack(c.id());
    }
}

pub struct GstVideo {
    path: PathBuf,
    size: (u32, u32),
    fps: (u32, u32),
    pipe: Option<Pipe>,
    killer: Killer,
    /// The index of the next picture the pipe will give.
    next_index: u64,
    /// Pictures to throw away before the one wanted.
    skip: u64,
    buf: Vec<u8>,
}

impl GstVideo {
    pub fn new(path: &Path, size: (u32, u32), fps: (u32, u32)) -> Self {
        GstVideo {
            path: path.to_path_buf(),
            size,
            fps,
            pipe: None,
            killer: Killer::default(),
            next_index: 0,
            skip: 0,
            buf: vec![0; size.0 as usize * size.1 as usize * 4],
        }
    }

    fn rate(&self) -> f64 {
        f64::from(self.fps.0) / f64::from(self.fps.1)
    }
}

impl VideoDecoder for GstVideo {
    fn abort_handle(&self) -> Option<crate::clip::AbortFn> {
        Some(self.killer.handle())
    }

    fn seek(&mut self, to_us: Micros) {
        let target = (to_us as f64 * self.rate() / 1e6).floor() as u64;
        // Already there or just behind: keep reading. Otherwise start the pipe again.
        match &self.pipe {
            Some(_) if target >= self.next_index && target - self.next_index < 8 => {
                self.skip = target - self.next_index;
            }
            _ => {
                self.pipe = None;
                self.next_index = 0;
                self.skip = target;
            }
        }
    }

    fn next(&mut self) -> Option<Frame> {
        for attempt in 0..2 {
            match self.try_next(attempt) {
                Ok(f) => return f,
                Err(Stalled) => {
                    eprintln!(
                        "studio: the clip's picture decoder stopped answering (try {attempt})"
                    );
                    // Start it again and decode forward to the same picture.
                    self.pipe = None;
                    self.skip += self.next_index;
                    self.next_index = 0;
                }
            }
        }
        None
    }
}

impl GstVideo {
    fn try_next(&mut self, attempt: u32) -> Result<Option<Frame>, Stalled> {
        if self.pipe.is_none() {
            let spawned = Pipe::spawn(&video_pipeline(&self.path, self.fps), &self.killer);
            let Some(mut spawned) = spawned else {
                return Ok(None);
            };
            if attempt == 0 {
                spawned.start_patience = FIRST_ANSWER;
            }
            self.pipe = Some(spawned);
            self.next_index = 0;
        }
        let Some(pipe) = self.pipe.as_mut() else {
            return Ok(None);
        };
        loop {
            if pipe.fill(&mut self.buf)? < self.buf.len() {
                self.pipe = None;
                return Ok(None);
            }
            let idx = self.next_index;
            self.next_index += 1;
            if self.skip > 0 {
                self.skip -= 1;
                continue;
            }
            let pts = (idx as f64 / self.rate() * 1e6) as Micros;
            return Ok(Some(Frame::new(
                self.size.0,
                self.size.1,
                self.buf.clone(),
                pts,
            )));
        }
    }
}

pub struct GstAudio {
    path: PathBuf,
    pipe: Option<Pipe>,
    killer: Killer,
    next_frame: u64,
    skip: u64,
}

impl GstAudio {
    pub fn new(path: &Path) -> Self {
        GstAudio {
            path: path.to_path_buf(),
            pipe: None,
            killer: Killer::default(),
            next_frame: 0,
            skip: 0,
        }
    }
}

impl AudioDecoder for GstAudio {
    fn abort_handle(&self) -> Option<crate::clip::AbortFn> {
        Some(self.killer.handle())
    }

    fn seek(&mut self, frame: u64) {
        match &self.pipe {
            Some(_) if frame >= self.next_frame && frame - self.next_frame < 48_000 => {
                self.skip = frame - self.next_frame;
            }
            _ => {
                self.pipe = None;
                self.next_frame = 0;
                self.skip = frame;
            }
        }
    }

    fn next(&mut self) -> Option<Vec<f32>> {
        for attempt in 0..2 {
            match self.try_next(attempt) {
                Ok(c) => return c,
                Err(Stalled) => {
                    eprintln!("studio: the clip's sound decoder stopped answering (try {attempt})");
                    self.pipe = None;
                    self.skip += self.next_frame;
                    self.next_frame = 0;
                }
            }
        }
        None
    }
}

impl GstAudio {
    fn try_next(&mut self, attempt: u32) -> Result<Option<Vec<f32>>, Stalled> {
        if self.pipe.is_none() {
            let Some(mut spawned) = Pipe::spawn(&audio_pipeline(&self.path), &self.killer) else {
                return Ok(None);
            };
            if attempt == 0 {
                spawned.start_patience = FIRST_ANSWER;
            }
            self.pipe = Some(spawned);
            self.next_frame = 0;
        }
        let Some(pipe) = self.pipe.as_mut() else {
            return Ok(None);
        };
        // 20 ms of stereo at a time.
        let mut raw = vec![0u8; 960 * 2 * 4];
        loop {
            let got = pipe.fill(&mut raw)?;
            if got < 8 {
                self.pipe = None;
                return Ok(None);
            }
            let frames = (got / 8) as u64;
            let mut samples: Vec<f32> = raw[..frames as usize * 8]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            self.next_frame += frames;
            if self.skip > 0 {
                let drop = self.skip.min(frames);
                self.skip -= drop;
                samples.drain(..drop as usize * 2);
                if samples.is_empty() {
                    continue;
                }
            }
            return Ok(Some(samples));
        }
    }
}

/// Open a file with GStreamer.
pub fn open(path: &Path) -> Result<ClipParts, SourceError> {
    let (info, fps) = probe(path)?;
    let video = (info.has_video && info.width > 0).then(|| {
        Box::new(GstVideo::new(path, (info.width, info.height), fps)) as Box<dyn VideoDecoder>
    });
    let audio = info
        .has_audio
        .then(|| Box::new(GstAudio::new(path)) as Box<dyn AudioDecoder>);
    Ok(ClipParts { info, video, audio })
}

/// One picture of a clip (for the media pool), at most `max_w` wide.
pub fn thumbnail(path: &Path, at_us: Micros, max_w: u32) -> Result<Frame, SourceError> {
    let (info, fps) = probe(path)?;
    if !info.has_video {
        return Err(SourceError::Open("the clip has no picture".into()));
    }
    let mut v = GstVideo::new(path, (info.width, info.height), fps);
    v.seek(at_us.min(info.duration_us.saturating_sub(1)));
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
