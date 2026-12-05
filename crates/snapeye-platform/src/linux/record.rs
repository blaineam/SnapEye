//! Screen recording: picks encoders, builds a GStreamer pipeline (see `pipeline.rs`) and runs it
//! as a `gst-launch-1.0` child. Stopping sends SIGINT, which makes gst-launch (with `-e`) finish
//! the MP4 properly.

use super::{
    pipeline::{self, AudioEncoder, AudioSource, CameraSource, Plan, VideoSource, WebcamPlan},
    portal::{Portal, ScreenCast},
    session::Session,
    which,
};
use crate::micfeed::MicFeed;
use crate::mp4info::{self, TrackKind};
use snapeye_core::{
    camera::{CameraChoice, CameraInfo},
    recording::{auto_bitrate_kbps, even, RecordOptions, Recording, RecordingSummary},
    CaptureTarget, Error, MonitorInfo, Rect, Result, WindowInfo,
};
use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

pub struct Env<'a> {
    pub session: Session,
    pub root: Option<Rect>,
    pub monitors: &'a [MonitorInfo],
    pub windows: &'a [WindowInfo],
}

const INSTALL_HINT: &str = "Recording needs GStreamer. Install it with your package manager: \
`apt install gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-ugly gstreamer1.0-libav`, \
`dnf install gstreamer1 gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugins-ugly-free` (plus RPM Fusion for H.264), \
or use the Flatpak, which bundles it.";

fn gst_has(element: &str) -> bool {
    Command::new("gst-inspect-1.0")
        .args(["--exists", element])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn gst_available() -> bool {
    which("gst-launch-1.0") && which("gst-inspect-1.0")
}

/// Cameras: the capture node of every V4L2 device.
pub fn list_cameras() -> Vec<CameraInfo> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/video4linux") else {
        return out;
    };
    let mut names: Vec<_> = dir.flatten().map(|e| e.file_name()).collect();
    names.sort();
    for n in names {
        let n = n.to_string_lossy().into_owned();
        if !n.starts_with("video") {
            continue;
        }
        let base = Path::new("/sys/class/video4linux").join(&n);
        // A webcam has several nodes (picture, metadata); index 0 is the picture.
        let index = std::fs::read_to_string(base.join("index")).unwrap_or_else(|_| "0".into());
        if index.trim() != "0" {
            continue;
        }
        let name = std::fs::read_to_string(base.join("name"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| n.clone());
        out.push(CameraInfo {
            id: format!("/dev/{n}"),
            name,
        });
    }
    out
}

/// Run a short pipeline with this encoder to prove it works on this machine (a VA-API plugin can
/// be installed without a usable GPU behind it).
pub(super) fn encoder_works(e: &pipeline::VideoEncoder) -> bool {
    let frag = pipeline::video_encoder_fragment(e, 2000, 30, false);
    let desc = format!(
        "videotestsrc num-buffers=8 ! videoconvert ! video/x-raw,format=I420,width=320,height=240,framerate=30/1 ! {frag} ! fakesink"
    );
    let Ok(mut child) = Command::new("gst-launch-1.0")
        .arg("-q")
        .args(desc.split_whitespace())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        match child.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return false,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

/// What PulseAudio (or PipeWire's compatible server) calls the default output and input.
fn pulse_defaults() -> Option<(String, String)> {
    let out = Command::new("pactl").arg("info").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let get = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .map(|v| v.trim().to_string())
            .unwrap_or_default()
    };
    Some((get("Default Sink:"), get("Default Source:")))
}

fn temp_file(tag: &str) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let mut dir = std::env::temp_dir();
    // gst-launch splits its description on spaces, so keep the working files away from them.
    if dir.to_string_lossy().contains(char::is_whitespace) {
        dir = PathBuf::from("/tmp");
    }
    dir.join(format!(
        "snapeye-{}-{}-{tag}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
}

fn clear_cloexec(fd: i32) {
    // SAFETY: fcntl on a descriptor we own; clearing close-on-exec so the child inherits it.
    unsafe {
        libc::fcntl(fd, libc::F_SETFD, 0);
    }
}

pub struct LinuxRecording {
    child: Child,
    started: Instant,
    fps: u32,
    plan_size: (u32, u32),
    temp: PathBuf,
    path: PathBuf,
    log: PathBuf,
    cam_temp: Option<PathBuf>,
    cam_path: Option<PathBuf>,
    mic_feed: Option<MicFeed>,
    encoder: String,
    audio_tracks: Vec<String>,
    warnings: Vec<String>,
    webcam: Option<String>,
    cast: Option<ScreenCast>,
    /// How long Stop waits for the recorder to finish before it is killed.
    stop_wait: Duration,
    /// Which program records (the helper's path, or gst-launch), for the log.
    recorder: String,
}

fn move_file(from: &Path, to: &Path) -> Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)
        .and_then(|_| std::fs::remove_file(from))
        .map_err(|e| Error::Backend(format!("could not save {}: {e}", to.display())))
}

/// The recorder: our own helper when it is installed (it finishes a recording even when the
/// screen source has gone quiet), else plain `gst-launch-1.0 -e`.
fn recorder_command() -> (Command, String, bool) {
    let name = "snapeye-gst-record";
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("SNAPEYE_GST_RECORD") {
        candidates.push(p.into());
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.to_path_buf()))
    {
        candidates.push(dir.join(name));
    }
    candidates.push(Path::new("/usr/libexec/snapeye").join(name));
    candidates.push(Path::new("/usr/lib/snapeye").join(name));
    candidates.push(Path::new("/app/libexec").join(name));
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join(name)));
    }
    match candidates.into_iter().find(|c| c.is_file()) {
        Some(helper) => (Command::new(&helper), helper.display().to_string(), true),
        None => {
            let mut c = Command::new("gst-launch-1.0");
            c.arg("-e");
            (c, "gst-launch-1.0 -e".to_string(), false)
        }
    }
}

impl Recording for LinuxRecording {
    fn stop(mut self: Box<Self>) -> Result<RecordingSummary> {
        // The cleaned microphone stops first and closes the recorder's input, so it reads a clean
        // end of stream instead of waiting on standard input.
        if let Some(feed) = self.mic_feed.take() {
            feed.stop();
        }
        let pid = self.child.id() as i32;
        // SAFETY: signalling our own child process.
        unsafe {
            libc::kill(pid, libc::SIGINT);
        }
        let waited = Instant::now();
        let mut forced = false;
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if waited.elapsed() < self.stop_wait => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    forced = true;
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break None;
                }
            }
        };
        if let Some(c) = &self.cast {
            c.close();
        }
        let log = std::fs::read_to_string(&self.log).unwrap_or_default();
        if let Some(keep) = std::env::var_os("SNAPEYE_RECORDER_LOG") {
            let _ = std::fs::write(keep, &log);
        }
        let _ = std::fs::remove_file(&self.log);
        let tail: String = log
            .lines()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        if forced {
            self.warnings.push(format!(
                "the recorder ({}) did not finish within {} s and was stopped by force; the last second may be missing. Its log ended:\n{tail}",
                self.recorder,
                self.stop_wait.as_secs()
            ));
        }
        let ok = std::fs::metadata(&self.temp).is_ok_and(|m| m.len() > 0);
        if !ok {
            return Err(Error::Backend(format!(
                "the recording produced no file ({}):\n{tail}",
                status.map_or("it did not stop".into(), |s| s.to_string())
            )));
        }
        let bytes = std::fs::read(&self.temp).unwrap_or_default();
        let tracks = mp4info::parse(&bytes);
        move_file(&self.temp, &self.path)?;
        if let (Some(from), Some(to)) = (&self.cam_temp, &self.cam_path) {
            if from.exists() {
                move_file(from, to)?;
            } else {
                self.warnings
                    .push("the separate camera file was not written".into());
            }
        }
        let video = tracks
            .as_ref()
            .and_then(|t| t.iter().find(|t| t.kind == TrackKind::Video));
        let Some(video) = video else {
            return Err(Error::Backend(format!(
                "the recording is not a playable video:\n{tail}"
            )));
        };
        Ok(RecordingSummary {
            path: self.path.clone(),
            width: if video.width > 0 {
                video.width
            } else {
                self.plan_size.0
            },
            height: if video.height > 0 {
                video.height
            } else {
                self.plan_size.1
            },
            fps: self.fps,
            duration: Duration::from_secs_f64(video.seconds),
            frames: video.samples,
            dropped: 0,
            encoder: self.encoder.clone(),
            audio_tracks: self.audio_tracks.clone(),
            audio_silence_ms: 0,
            warnings: self.warnings.clone(),
            webcam: self.webcam.clone(),
            webcam_file: self.cam_path.clone().filter(|p| p.exists()),
            webcam_frames_dropped: 0,
        })
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn frames_written(&self) -> u64 {
        (self.started.elapsed().as_secs_f64() * f64::from(self.fps)) as u64
    }
}

fn clip_even(r: Rect, bounds: Rect) -> Result<Rect> {
    let r = r
        .intersect(&bounds)
        .ok_or_else(|| Error::Backend("that area is outside the screen".into()))?;
    let (w, h) = (even(r.width), even(r.height));
    if w < 2 || h < 2 {
        return Err(Error::Backend("the area to record is too small".into()));
    }
    Ok(Rect::new(r.x, r.y, w, h))
}

pub fn start(
    env: &Env<'_>,
    target: &CaptureTarget,
    path: &Path,
    o: &RecordOptions,
) -> Result<Box<dyn Recording>> {
    o.validate()?;
    if !gst_available() {
        return Err(Error::Backend(INSTALL_HINT.into()));
    }
    let mut warnings = Vec::new();

    // Where the pictures come from.
    let mut cast: Option<ScreenCast> = None;
    let (source, width, height) = match env.session {
        Session::X11 => {
            let root = env
                .root
                .ok_or_else(|| Error::Backend("cannot reach the X server".into()))?;
            let (rect, xid) = match target {
                CaptureTarget::Screen { monitor: None } => (root, None),
                CaptureTarget::Screen { monitor: Some(i) } => (
                    env.monitors
                        .iter()
                        .find(|m| m.index == *i)
                        .map(|m| m.rect)
                        .ok_or_else(|| Error::Backend(format!("no display number {i}")))?,
                    None,
                ),
                CaptureTarget::Region { rect } => (*rect, None),
                CaptureTarget::VrEye { .. } => {
                    return Err(Error::Unsupported(
                        "VR capture is only available on Windows for now",
                    ))
                }
                CaptureTarget::Window { id } => (
                    env.windows
                        .iter()
                        .find(|w| w.id == *id)
                        .map(|w| w.rect)
                        .ok_or_else(|| Error::Backend("that window has gone away".into()))?,
                    Some(*id),
                ),
            };
            let crop = clip_even(rect, root)?;
            (
                VideoSource::X11 {
                    crop,
                    xid,
                    cursor: o.show_cursor,
                },
                crop.width,
                crop.height,
            )
        }
        Session::Wayland => {
            if !gst_has("pipewiresrc") {
                return Err(Error::Backend(format!(
                    "the GStreamer PipeWire plugin is missing (gstreamer1.0-pipewire). {INSTALL_HINT}"
                )));
            }
            let window = matches!(target, CaptureTarget::Window { .. });
            let c = Portal::connect()?.screencast(window, o.show_cursor)?;
            let (fw, fh) = c.size.ok_or_else(|| {
                Error::Backend("the desktop did not say how large the shared screen is".into())
            })?;
            let full = Rect::new(0, 0, fw, fh);
            let (crop, rect) = match target {
                CaptureTarget::Region { rect } => {
                    let r = clip_even(*rect, full)?;
                    (Some(r), r)
                }
                _ => {
                    let r = clip_even(full, full)?;
                    ((r.width != fw || r.height != fh).then_some(r), r)
                }
            };
            clear_cloexec(std::os::fd::AsRawFd::as_raw_fd(&c.fd));
            let src = VideoSource::PipeWire {
                fd: std::os::fd::AsRawFd::as_raw_fd(&c.fd),
                node: c.node,
                crop,
                full: (fw, fh),
            };
            cast = Some(c);
            (src, rect.width, rect.height)
        }
        Session::None => {
            return Err(Error::Backend(
                "there is no graphical session to record (no DISPLAY or WAYLAND_DISPLAY)".into(),
            ))
        }
    };

    // Encoder: the best one that really works here.
    let arm = cfg!(target_arch = "aarch64");
    let model = std::fs::read_to_string("/proc/device-tree/model").unwrap_or_default();
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let low_power = pipeline::is_low_power(model.trim_end_matches('\0'), cores, arm);
    let candidates = pipeline::video_candidates(&gst_has, o.hardware_encode, arm);
    let Some(video_encoder) = candidates.into_iter().find(|e| e.probe_ok()) else {
        return Err(Error::Backend(
            "no H.264 encoder was found. Install gstreamer1.0-plugins-ugly (x264) or the OpenH264 plugin".into(),
        ));
    };
    let (fps, fps_note) = pipeline::effective_fps(o.fps, video_encoder.hardware, low_power);
    warnings.extend(fps_note);
    let kbps = o
        .bitrate_kbps
        .unwrap_or_else(|| auto_bitrate_kbps(width, height, fps));

    // Audio.
    let mut audio = Vec::new();
    let mut labels = Vec::new();
    let mut clean_mic = false;
    let mut audio_encoder: Option<AudioEncoder> = None;
    if o.system_audio || o.microphone {
        let problem = if !gst_has("pulsesrc") {
            Some("the GStreamer PulseAudio plugin is missing (gstreamer1.0-pulseaudio)")
        } else if which("pactl") && pulse_defaults().is_none() {
            Some("no sound server (PipeWire or PulseAudio) is running")
        } else {
            None
        };
        audio_encoder = pipeline::audio_candidates(&gst_has).into_iter().next();
        match (problem, &audio_encoder) {
            (Some(_), _) | (None, None) if o.audio_optional => {
                warnings.push(format!(
                    "recording without sound: {}",
                    problem.unwrap_or("no AAC or Opus encoder is installed")
                ));
            }
            (Some(p), _) => return Err(Error::Backend(p.into())),
            (None, None) => {
                return Err(Error::Backend(
                    "no AAC or Opus encoder is installed (gstreamer1.0-libav)".into(),
                ))
            }
            (None, Some(_)) => {
                let defaults = pulse_defaults();
                if o.system_audio {
                    let dev = defaults
                        .as_ref()
                        .filter(|(sink, _)| !sink.is_empty())
                        .map_or("@DEFAULT_MONITOR@".to_string(), |(sink, _)| {
                            format!("{sink}.monitor")
                        });
                    audio.push(AudioSource {
                        device: Some(dev),
                        piped: false,
                    });
                    labels.push("system");
                }
                if o.microphone {
                    clean_mic = o.clean_microphone;
                    audio.push(AudioSource {
                        device: None,
                        piped: o.clean_microphone,
                    });
                    labels.push("microphone");
                }
            }
        }
    }
    if o.audio_offset_ms != 0 {
        warnings.push("the audio offset setting is not supported on Linux yet".into());
    }
    let audio_tracks: Vec<String> = if audio.len() > 1 && !o.separate_tracks {
        vec![labels.join(" + ")]
    } else {
        labels.iter().map(|s| s.to_string()).collect()
    };

    // Webcam.
    let mut cam_path = None;
    let mut cam_temp = None;
    let mut webcam_label = None;
    let webcam = match &o.webcam {
        None => None,
        Some(w) => {
            if !gst_has("compositor") {
                return Err(Error::Backend(
                    "the webcam overlay needs GStreamer 1.14 or newer (the compositor element)"
                        .into(),
                ));
            }
            let cameras = list_cameras();
            let (source, label) = match &w.camera {
                CameraChoice::TestPattern => {
                    (CameraSource::TestPattern, "test pattern".to_string())
                }
                CameraChoice::File(_) => {
                    return Err(Error::Backend(
                        "a video file as a camera is only available on Windows".into(),
                    ))
                }
                choice => {
                    let cam = match choice {
                        CameraChoice::Named(n) => cameras
                            .iter()
                            .find(|c| c.name.to_lowercase().contains(&n.to_lowercase())),
                        _ => cameras.first(),
                    }
                    .ok_or_else(|| Error::Backend("no webcam was found".into()))?;
                    (CameraSource::Device(cam.id.clone()), cam.name.clone())
                }
            };
            webcam_label = Some(label);
            if let Some(f) = &w.separate_file {
                cam_temp = Some(temp_file("cam.mp4"));
                cam_path = Some(f.clone());
            }
            Some(WebcamPlan {
                source,
                corner: w.corner,
                size_fraction: w.size_fraction,
                mirror: w.mirror,
                separate_file: cam_temp.clone(),
            })
        }
    };

    let temp = temp_file("out.mp4");
    let plan = Plan {
        source,
        width,
        height,
        fps,
        kbps,
        video_encoder: video_encoder.clone(),
        low_power,
        audio,
        separate_tracks: o.separate_tracks,
        audio_encoder,
        webcam,
        output: temp.clone(),
    };
    let (mut recorder, recorder_name, repeats) = recorder_command();
    let description = pipeline::build_with(&plan, repeats);
    if std::env::var_os("SNAPEYE_DEBUG_PIPELINE").is_some() {
        eprintln!("recording pipeline: {description}");
    }
    let log = temp_file("log");
    let log_file = std::fs::File::create(&log)
        .map_err(|e| Error::Backend(format!("cannot write {}: {e}", log.display())))?;
    let mut child = recorder
        .args(description.split_whitespace())
        .stdin(if clean_mic {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(log_file)
        .spawn()
        .map_err(|e| Error::Backend(format!("could not start gst-launch-1.0: {e}")))?;
    // The cleaned microphone: a capture process, the clean-up thread, and the recorder's input.
    let mic_feed = match (clean_mic, child.stdin.take()) {
        (true, Some(sink)) => {
            let src = plan.audio.iter().find(|a| a.piped);
            let mut capture = Command::new("gst-launch-1.0");
            if let Some(src) = src {
                capture.args(pipeline::capture_description(src).split_whitespace());
            }
            match MicFeed::start(capture, sink) {
                Ok(f) => Some(f),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Error::Backend(format!(
                        "could not start the microphone clean-up: {e}"
                    )));
                }
            }
        }
        _ => None,
    };

    // A bad pipeline fails within a moment; report why instead of recording nothing.
    std::thread::sleep(Duration::from_millis(700));
    if let Ok(Some(status)) = child.try_wait() {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        if let Some(c) = &cast {
            c.close();
        }
        return Err(Error::Backend(format!(
            "the recorder stopped at once ({status}):\n{}",
            text.lines()
                .rev()
                .take(8)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n")
        )));
    }

    Ok(Box::new(LinuxRecording {
        child,
        started: Instant::now(),
        fps,
        plan_size: (width, height),
        temp,
        path: path.to_path_buf(),
        log,
        cam_temp,
        cam_path,
        mic_feed,
        encoder: video_encoder.label.to_string(),
        audio_tracks,
        warnings,
        webcam: webcam_label,
        recorder: recorder_name,
        stop_wait: if cast.is_some() {
            // A portal stream sends nothing while the desktop is still, so it cannot be asked
            // to finish; the index kept up to date lets a short wait lose almost nothing.
            Duration::from_secs(3)
        } else {
            Duration::from_secs(30)
        },
        cast,
    }))
}
