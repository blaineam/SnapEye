//! Cameras and capture cards on Linux and macOS, through GStreamer run as its own process (so
//! SnapEye, which is AGPL, links none of it; the same rule as [`crate::gstmedia`]).
//!
//! * Linux: V4L2 devices (`v4l2src`), found by reading `/sys/class/video4linux`. A capture card is a
//!   V4L2 device too. PipeWire cameras that are not V4L2 devices are not covered.
//! * macOS: AVFoundation cameras (`avfvideosrc`), found with `gst-device-monitor-1.0`, which also
//!   lists a phone used as a Continuity Camera.
//! * Any platform: the device `test` (or `test:<pattern>`, e.g. `test:red`) is GStreamer's own test
//!   source, for CI and for trying the rest of Studio without a camera.
//!
//! A camera is opened as `id` or `id#WIDTHxHEIGHT@FPS` (default 1280x720 at 30). GStreamer scales and
//! converts whatever the camera gives to RGBA at that size, so the source's size is known at once.
//! Frames are stamped with the show clock when they arrive.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use studio_core::time::Micros;

use crate::frame::Frame;
use crate::sources::{CameraDevice, CameraProvider, ShowClock, SourceError, VideoSource};

pub const DEFAULT_SIZE: (u32, u32) = (1280, 720);
pub const DEFAULT_FPS: u32 = 30;

/// One size a camera offers, with the best frame rate GStreamer reports for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    pub width: u32,
    pub height: u32,
    pub max_fps: u32,
}

/// A camera as `gst-device-monitor-1.0` describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub formats: Vec<Format>,
}

fn int_after(s: &str, key: &str) -> Option<u32> {
    let rest = &s[s.find(key)? + key.len()..];
    let digits: String = rest
        .trim_start_matches(['{', ' ', '(', ')'])
        .trim_start_matches("int")
        .trim_start_matches(['{', ' ', ')'])
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// The largest frame rate in a caps line: `framerate=30/1`, `[ 15/1, 30/1 ]` or a list.
fn max_fps(line: &str) -> u32 {
    let Some(i) = line.find("framerate=") else {
        return 0;
    };
    let rest = &line[i + 10..];
    let end = rest
        .find(']')
        .or_else(|| rest.find('}'))
        .unwrap_or(rest.len());
    let end = if rest.starts_with('[') || rest.starts_with('{') {
        end
    } else {
        rest.find([',', ' ']).unwrap_or(rest.len())
    };
    rest[..end]
        .split(|c: char| !c.is_ascii_digit() && c != '/')
        .filter_map(|t| {
            let (n, d) = t.split_once('/')?;
            Some(n.parse::<u32>().ok()? / d.parse::<u32>().ok()?.max(1))
        })
        .max()
        .unwrap_or(0)
}

/// Read the output of `gst-device-monitor-1.0 -f Video/Source`: each `Device found:` block has a
/// `name`, caps lines, properties, and a `gst-launch-1.0 <source> ! ...` hint that names the source
/// element and its device. Caps with special memory (`GLMemory`) are ignored: the plain ones list
/// the same sizes.
pub fn parse_monitor(text: &str) -> Vec<Found> {
    let mut out = Vec::new();
    for block in text.split("Device found:").skip(1) {
        let mut name = None;
        let mut hint = None;
        let mut formats: Vec<Format> = vec![];
        let mut in_caps = false;
        for raw in block.lines() {
            let line = raw.trim();
            if let Some(n) = line.strip_prefix("name") {
                if let Some(v) = n.trim_start().strip_prefix(':') {
                    name = Some(v.trim().to_string());
                    in_caps = false;
                    continue;
                }
            }
            if let Some(c) = line.strip_prefix("caps") {
                if c.trim_start().starts_with(':') {
                    in_caps = true;
                    add_format(&mut formats, line);
                    continue;
                }
            }
            if line.starts_with("properties:") {
                in_caps = false;
            }
            if in_caps && line.starts_with("video/") {
                add_format(&mut formats, line);
            }
            if let Some(h) = line.strip_prefix("gst-launch-1.0 ") {
                hint = Some(h.split(" ! ").next().unwrap_or("").trim().to_string());
            }
        }
        let (Some(name), Some(hint)) = (name, hint) else {
            continue;
        };
        let id = if let Some(i) = hint.strip_prefix("avfvideosrc device-index=") {
            format!("avf:{}", i.trim())
        } else if let Some(d) = hint.strip_prefix("v4l2src device=") {
            d.trim().to_string()
        } else {
            continue;
        };
        formats.sort_by_key(|f| std::cmp::Reverse((f.width * f.height, f.width, f.max_fps)));
        out.push(Found { id, name, formats });
    }
    out
}

fn add_format(formats: &mut Vec<Format>, line: &str) {
    if line.contains("memory:") {
        return;
    }
    let (Some(width), Some(height)) = (int_after(line, "width="), int_after(line, "height="))
    else {
        return;
    };
    let max_fps = max_fps(line);
    if !formats
        .iter()
        .any(|f| f.width == width && f.height == height)
    {
        formats.push(Format {
            width,
            height,
            max_fps,
        });
    }
}

/// Linux: the picture node of every V4L2 device under `root` (`/sys/class/video4linux`). A webcam
/// has several nodes (picture, metadata); index 0 is the picture.
pub fn list_sysfs(root: &Path) -> Vec<CameraDevice> {
    let Ok(dir) = std::fs::read_dir(root) else {
        return vec![];
    };
    let mut names: Vec<String> = dir
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("video"))
        .collect();
    names.sort_by_key(|n| n[5..].parse::<u32>().unwrap_or(u32::MAX));
    names
        .into_iter()
        .filter_map(|n| {
            let base = root.join(&n);
            let index = std::fs::read_to_string(base.join("index")).unwrap_or_else(|_| "0".into());
            if index.trim() != "0" {
                return None;
            }
            let name = std::fs::read_to_string(base.join("name"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| n.clone());
            Some(CameraDevice {
                id: format!("/dev/{n}"),
                name,
            })
        })
        .collect()
}

/// What to open and at what size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub device: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Request {
    /// `id`, or `id#1920x1080` or `id#1920x1080@25`.
    pub fn parse(s: &str) -> Result<Request, SourceError> {
        let (device, opts) = match s.split_once('#') {
            Some((d, o)) => (d, Some(o)),
            None => (s, None),
        };
        let (mut width, mut height, mut fps) = (DEFAULT_SIZE.0, DEFAULT_SIZE.1, DEFAULT_FPS);
        if let Some(o) = opts {
            let (size, rate) = match o.split_once('@') {
                Some((a, b)) => (a, Some(b)),
                None => (o, None),
            };
            let bad =
                || SourceError::Open(format!("'{o}' is not a size like 1280x720 or 1920x1080@25"));
            let (w, h) = size.split_once('x').ok_or_else(bad)?;
            width = w.parse().map_err(|_| bad())?;
            height = h.parse().map_err(|_| bad())?;
            if let Some(r) = rate {
                fps = r.parse().map_err(|_| bad())?;
            }
            if width == 0 || height == 0 || fps == 0 || width > 8192 || height > 8192 || fps > 240 {
                return Err(bad());
            }
        }
        Ok(Request {
            device: device.to_string(),
            width,
            height,
            fps,
        })
    }
}

/// The source element and its properties for a device id.
pub fn source_tokens(device: &str) -> Result<Vec<String>, SourceError> {
    let t = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
    if device == "test" {
        return Ok(t("videotestsrc is-live=true pattern=smpte"));
    }
    if let Some(p) = device.strip_prefix("test:") {
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(SourceError::Open(format!("'{p}' is not a test pattern")));
        }
        return Ok(t(&format!("videotestsrc is-live=true pattern={p}")));
    }
    if let Some(i) = device.strip_prefix("avf:") {
        let n: u32 = i
            .parse()
            .map_err(|_| SourceError::Open(format!("'{device}' is not a camera")))?;
        return Ok(t(&format!("avfvideosrc device-index={n}")));
    }
    if device.starts_with("/dev/video") && !device.contains(char::is_whitespace) {
        return Ok(vec!["v4l2src".into(), format!("device={device}")]);
    }
    Err(SourceError::Open(format!(
        "'{device}' is not a camera Studio can open here"
    )))
}

/// The `gst-launch-1.0` arguments that put RGBA frames of the requested size on stdout.
pub fn capture_args(r: &Request) -> Result<Vec<String>, SourceError> {
    let mut a = vec!["-q".to_string()];
    a.extend(source_tokens(&r.device)?);
    a.extend(
        format!(
            "! videoconvert ! videoscale ! videorate ! video/x-raw,format=RGBA,width={},height={},framerate={}/1 ! queue leaky=downstream max-size-buffers=2 ! fdsink fd=1 sync=false",
            r.width, r.height, r.fps
        )
        .split_whitespace()
        .map(String::from),
    );
    Ok(a)
}

/// True when GStreamer can be run at all.
pub fn available() -> bool {
    crate::gstmedia::available()
}

/// The cameras of this platform: V4L2 nodes on Linux, AVFoundation cameras on macOS (through
/// GStreamer's device monitor), plus the `test` camera.
pub struct GstCameras;

impl GstCameras {
    /// Sizes and frame rates a camera offers (empty when unknown). macOS only; on Linux ask
    /// `v4l2-ctl --list-formats-ext` or just open it at a size.
    pub fn formats(&self, id: &str) -> Vec<Format> {
        monitor()
            .into_iter()
            .find(|f| f.id == id)
            .map(|f| f.formats)
            .unwrap_or_default()
    }
}

fn monitor() -> Vec<Found> {
    let Ok(mut child) = Command::new("gst-device-monitor-1.0")
        .args(["-f", "Video/Source"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
    else {
        return vec![];
    };
    // The monitor keeps waiting for hot-plug events, so read what it has printed after a moment and
    // stop it.
    let mut out = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = vec![];
        let mut chunk = [0u8; 8192];
        if let Some(o) = out.as_mut() {
            while let Ok(n) = o.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
            }
        }
    });
    let mut last = String::new();
    let end = Instant::now() + Duration::from_secs(6);
    while Instant::now() < end {
        match rx.recv_timeout(Duration::from_millis(600)) {
            Ok(s) => last = s,
            Err(_) if !last.is_empty() => break,
            Err(_) => {}
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    parse_monitor(&last)
}

impl CameraProvider for GstCameras {
    fn list(&self) -> Vec<CameraDevice> {
        let mut v = if cfg!(target_os = "linux") {
            list_sysfs(Path::new("/sys/class/video4linux"))
        } else if available() {
            monitor()
                .into_iter()
                .map(|f| CameraDevice {
                    id: f.id,
                    name: f.name,
                })
                .collect()
        } else {
            vec![]
        };
        v.push(CameraDevice {
            id: "test".into(),
            name: "Test pattern camera".into(),
        });
        v
    }

    fn open(&self, device: &str, clock: &ShowClock) -> Result<Box<dyn VideoSource>, SourceError> {
        GstCamera::open(&Request::parse(device)?, clock)
            .map(|c| Box::new(c) as Box<dyn VideoSource>)
    }
}

struct Latest {
    frame: Mutex<Option<(Vec<u8>, Micros)>>,
    seq: AtomicU64,
    ended: AtomicBool,
}

/// One running camera: a GStreamer process and a thread that cuts its output into frames.
pub struct GstCamera {
    name: String,
    width: u32,
    height: u32,
    child: Child,
    latest: Arc<Latest>,
    last_seq: u64,
    reader: Option<JoinHandle<()>>,
}

impl GstCamera {
    pub fn open(r: &Request, clock: &ShowClock) -> Result<GstCamera, SourceError> {
        let args = capture_args(r)?;
        let mut child = Command::new("gst-launch-1.0")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| SourceError::Open(format!("could not start GStreamer: {e}")))?;
        let mut out = child
            .stdout
            .take()
            .ok_or_else(|| SourceError::Open("no pipe".into()))?;
        let latest = Arc::new(Latest {
            frame: Mutex::new(None),
            seq: AtomicU64::new(0),
            ended: AtomicBool::new(false),
        });
        let (w, h) = (r.width, r.height);
        let size = w as usize * h as usize * 4;
        let (l, clk) = (latest.clone(), clock.clone());
        let reader = std::thread::spawn(move || {
            loop {
                let mut buf = vec![0u8; size];
                if out.read_exact(&mut buf).is_err() {
                    break;
                }
                if let Ok(mut g) = l.frame.lock() {
                    *g = Some((buf, clk.now()));
                }
                l.seq.fetch_add(1, Ordering::SeqCst);
            }
            l.ended.store(true, Ordering::SeqCst);
        });
        let mut cam = GstCamera {
            name: r.device.clone(),
            width: w,
            height: h,
            child,
            latest,
            last_seq: 0,
            reader: Some(reader),
        };
        // Wait for the first picture so a missing or busy camera is an error now, not a black tile.
        let end = Instant::now() + Duration::from_secs(15);
        while cam.latest.seq.load(Ordering::SeqCst) == 0 {
            if cam.latest.ended.load(Ordering::SeqCst) || Instant::now() > end {
                let why = cam.failure();
                return Err(SourceError::Open(why));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(cam)
    }

    fn failure(&mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let mut err = String::new();
        if let Some(mut e) = self.child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let err = err.trim();
        let first = err.lines().next().unwrap_or("").trim();
        if first.is_empty() {
            format!("camera {} gave no picture", self.name)
        } else {
            format!("camera {} gave no picture: {first}", self.name)
        }
    }

    /// True once the camera's process has ended (unplugged, or stopped).
    pub fn ended(&self) -> bool {
        self.latest.ended.load(Ordering::SeqCst)
    }
}

impl VideoSource for GstCamera {
    fn poll(&mut self, _now: Micros) -> Option<Frame> {
        let seq = self.latest.seq.load(Ordering::SeqCst);
        if seq == self.last_seq {
            return None;
        }
        self.last_seq = seq;
        let (rgba, pts) = self.latest.frame.lock().ok()?.clone()?;
        Some(Frame::new(self.width, self.height, rgba, pts))
    }

    fn size(&self) -> Option<(u32, u32)> {
        Some((self.width, self.height))
    }

    fn describe(&self) -> String {
        self.name.clone()
    }
}

impl Drop for GstCamera {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}
