//! Builds the GStreamer pipeline (a `gst-launch-1.0` description) that records the screen. Pure
//! string work, so every combination is unit-tested on every OS; the real thing runs in CI.
//!
//! GStreamer runs as a separate process, so it stays dynamically linked at arm's length: SnapEye
//! (AGPL) links none of it, and the user's own plugins (VA-API, x264, openh264, v4l2) are used
//! as installed.

use snapeye_core::{camera::overlay_rect, settings::Corner, Rect};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoEncoder {
    pub element: &'static str,
    pub label: &'static str,
    pub hardware: bool,
}

impl VideoEncoder {
    /// True if a short test pipeline with this encoder runs here.
    pub fn probe_ok(&self) -> bool {
        super::record::encoder_works(self)
    }
}

/// Encoders to try, best first. A plugin being installed does not mean the device works, so the
/// caller probes each in turn (see `encoder_probe`).
pub fn video_candidates(
    has: &dyn Fn(&str) -> bool,
    hardware: bool,
    arm: bool,
) -> Vec<VideoEncoder> {
    let mut list: Vec<VideoEncoder> = Vec::new();
    let mut add = |element: &'static str, label: &'static str, hw: bool| {
        if has(element) {
            list.push(VideoEncoder {
                element,
                label,
                hardware: hw,
            });
        }
    };
    if hardware {
        add("vah264enc", "H.264 (VA-API)", true);
        add("vaapih264enc", "H.264 (VA-API, legacy)", true);
        if arm {
            add("v4l2h264enc", "H.264 (V4L2 hardware)", true);
        }
        add("nvh264enc", "H.264 (NVENC)", true);
    }
    add("x264enc", "H.264 (software, x264)", false);
    add("openh264enc", "H.264 (software, OpenH264)", false);
    list
}

/// The encoder element with its settings for `kbps` at `fps`.
pub fn video_encoder_fragment(e: &VideoEncoder, kbps: u32, fps: u32, low_power: bool) -> String {
    match e.element {
        "x264enc" => format!(
            "x264enc bitrate={kbps} speed-preset={} tune=zerolatency key-int-max={} bframes=0 ! video/x-h264,profile=main",
            if low_power { "ultrafast" } else { "veryfast" },
            fps * 2
        ),
        "openh264enc" => format!(
            "openh264enc bitrate={} usage-type=screen complexity=low rate-control=bitrate gop-size={}",
            u64::from(kbps) * 1000,
            fps * 2
        ),
        "vah264enc" | "vaapih264enc" => {
            format!("{} bitrate={kbps} key-int-max={}", e.element, fps * 2)
        }
        "v4l2h264enc" => format!(
            "v4l2h264enc extra-controls=\"controls,video_bitrate={}\"",
            u64::from(kbps) * 1000
        ),
        other => format!("{other} bitrate={kbps}"),
    }
}

/// Raspberry Pi 5 and similar have no hardware H.264 encoder and a CPU that cannot sustain 60 fps
/// of software encoding, so cap the frame rate and say so.
pub fn effective_fps(requested: u32, hardware: bool, low_power: bool) -> (u32, Option<String>) {
    if !hardware && low_power && requested > 30 {
        (
            30,
            Some(format!(
                "this computer has no hardware video encoder; recording at 30 fps instead of {requested}"
            )),
        )
    } else {
        (requested, None)
    }
}

pub fn is_low_power(device_model: &str, cores: usize, arm: bool) -> bool {
    device_model.contains("Raspberry Pi") || (arm && cores <= 4)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioEncoder {
    pub element: &'static str,
    pub label: &'static str,
}

/// AAC where some encoder exists (it plays everywhere); otherwise Opus, which MP4 also holds.
pub fn audio_candidates(has: &dyn Fn(&str) -> bool) -> Vec<AudioEncoder> {
    [
        ("avenc_aac", "AAC"),
        ("voaacenc", "AAC"),
        ("fdkaacenc", "AAC"),
        ("faac", "AAC"),
        ("opusenc", "Opus"),
    ]
    .into_iter()
    .filter(|(e, _)| has(e))
    .map(|(element, label)| AudioEncoder { element, label })
    .collect()
}

fn audio_encoder_fragment(e: &AudioEncoder) -> String {
    match e.element {
        "avenc_aac" => "avenc_aac bitrate=160000".into(),
        "voaacenc" | "fdkaacenc" | "faac" => format!("{} bitrate=160000", e.element),
        _ => "opusenc bitrate=128000".into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoSource {
    /// A rectangle of an X11 screen, or one window by id.
    X11 {
        crop: Rect,
        xid: Option<u64>,
        cursor: bool,
    },
    /// A PipeWire stream (from the ScreenCast portal) on an inherited file descriptor, with an
    /// optional crop of its picture.
    PipeWire {
        fd: i32,
        node: u32,
        crop: Option<Rect>,
        full: (u32, u32),
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSource {
    /// PulseAudio source name; `None` is the default input.
    pub device: Option<String>,
    /// The sound arrives as raw 48 kHz stereo `f32` on standard input (a clean-up runs in
    /// between), stamped when it arrives, instead of being captured by this pipeline.
    pub piped: bool,
}

#[derive(Debug, Clone)]
pub enum CameraSource {
    Device(String),
    TestPattern,
}

#[derive(Debug, Clone)]
pub struct WebcamPlan {
    pub source: CameraSource,
    pub corner: Corner,
    pub size_fraction: f32,
    pub mirror: bool,
    pub separate_file: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub source: VideoSource,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub kbps: u32,
    pub video_encoder: VideoEncoder,
    pub low_power: bool,
    pub audio: Vec<AudioSource>,
    pub separate_tracks: bool,
    pub audio_encoder: Option<AudioEncoder>,
    pub webcam: Option<WebcamPlan>,
    pub output: PathBuf,
}

/// Quote a value for the gst-launch parser.
fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn path_str(p: &Path) -> String {
    q(&p.to_string_lossy())
}

fn source_fragment(plan: &Plan, repeat: bool) -> String {
    match &plan.source {
        VideoSource::X11 { crop, xid, cursor } => {
            let sel = match xid {
                Some(id) => format!("xid={id}"),
                None => format!(
                    "startx={} starty={} endx={} endy={}",
                    crop.x,
                    crop.y,
                    crop.x + crop.width as i32 - 1,
                    crop.y + crop.height as i32 - 1
                ),
            };
            format!("ximagesrc {sel} use-damage=false show-pointer={cursor}")
        }
        VideoSource::PipeWire {
            fd,
            node,
            crop,
            full,
        } => {
            // A compositor only sends a frame when something changed, and the stream's frame rate
            // is variable (0/1), so a still desktop gives one frame and then silence, and nothing
            // downstream can invent the rest. `snapeye-gst-record` (`repeat`) takes the frames
            // from the appsink named `cap`, and feeds the appsrc named `feed` at the recording's
            // pace, repeating the last frame while the screen is quiet. Without it (plain
            // gst-launch) the source's own keepalive repeats the last frame every second.
            let tail = if repeat {
                " ! video/x-raw,format=I420 ! appsink name=cap sync=false async=false max-buffers=2 drop=true"
            } else {
                ""
            };
            let mut s = format!(
                "pipewiresrc name=pw fd={fd} path={node} do-timestamp=true{} ! queue",
                if repeat { "" } else { " keepalive-time=1000" }
            );
            if let Some(c) = crop {
                s += &format!(
                    " ! videocrop left={} top={} right={} bottom={}",
                    c.x,
                    c.y,
                    full.0 as i32 - c.x - c.width as i32,
                    full.1 as i32 - c.y - c.height as i32
                );
            }
            s += " ! videoconvert";
            s += tail;
            s
        }
    }
}

fn camera_source(c: &CameraSource) -> String {
    match c {
        CameraSource::Device(d) => format!("v4l2src device={} do-timestamp=true", q(d)),
        CameraSource::TestPattern => {
            "videotestsrc is-live=true pattern=smpte do-timestamp=true".into()
        }
    }
}

/// The raw sound format the capture process and the recorder's standard input agree on.
const PIPED_CAPS: &str = "audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved";

/// The separate capture process that feeds a piped microphone: raw sound on standard output.
pub fn capture_description(src: &AudioSource) -> String {
    let dev = src
        .device
        .as_ref()
        .map(|d| format!(" device={}", q(d)))
        .unwrap_or_default();
    format!("-q pulsesrc{dev} do-timestamp=true buffer-time=200000 latency-time=20000 ! audioconvert ! audioresample ! {PIPED_CAPS} ! fdsink fd=1")
}

fn pulse(src: &AudioSource) -> String {
    if src.piped {
        // The sound is counted, not stamped on arrival: the first buffer of a source that reads a
        // pipe can be stamped with the wrong time (a CI machine's file started 130-190 s in, with
        // one audio frame), and the counted timeline starts at zero like the video's.
        return format!("fdsrc fd=0 ! rawaudioparse use-sink-caps=false format=pcm pcm-format=f32le sample-rate=48000 num-channels=2 ! {PIPED_CAPS} ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2");
    }
    let dev = src
        .device
        .as_ref()
        .map(|d| format!(" device={}", q(d)))
        .unwrap_or_default();
    format!("pulsesrc{dev} do-timestamp=true provide-clock=false buffer-time=200000 latency-time=20000 ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2")
}

/// The whole `gst-launch-1.0` description, for the recorder helper.
#[cfg(test)]
pub fn build(plan: &Plan) -> String {
    build_with(plan, true)
}

/// Like [`build`]; `repeat` is true when the recorder is `snapeye-gst-record`, which repeats the
/// last screen frame while a portal source is quiet (plain gst-launch cannot).
pub fn build_with(plan: &Plan, repeat: bool) -> String {
    let (w, h, fps) = (plan.width, plan.height, plan.fps);
    let enc = video_encoder_fragment(&plan.video_encoder, plan.kbps, fps, plan.low_power);
    let caps = format!("video/x-raw,width={w},height={h},framerate={fps}/1,format=I420");
    let mut parts: Vec<String> = Vec::new();

    let repeating = repeat && matches!(plan.source, VideoSource::PipeWire { .. });
    let main = if repeating {
        parts.push(source_fragment(plan, true));
        format!(
            "appsrc name=feed is-live=true format=time do-timestamp=true block=false ! videoconvert ! videoscale ! videorate ! {caps}"
        )
    } else {
        format!(
            "{} ! videoconvert ! videoscale ! videorate ! {caps}",
            source_fragment(plan, false)
        )
    };
    match &plan.webcam {
        None => parts.push(format!(
            "{main} ! queue max-size-time=3000000000 max-size-buffers=0 max-size-bytes=0 ! {enc} ! h264parse ! queue ! mux."
        )),
        Some(cam) => {
            // The camera is assumed to be shown 16:9 (cropped to it if it is not).
            let o = overlay_rect(w, h, 16, 9, cam.corner, cam.size_fraction);
            parts.push(format!("{main} ! queue ! comp.sink_0"));
            parts.push(format!(
                "compositor name=comp sink_1::xpos={} sink_1::ypos={} sink_1::width={} sink_1::height={} ! videoconvert ! {caps} ! queue max-size-time=3000000000 max-size-buffers=0 max-size-bytes=0 ! {enc} ! h264parse ! queue ! mux.",
                o.x, o.y, o.width, o.height
            ));
            let flip = if cam.mirror {
                " ! videoflip video-direction=horiz"
            } else {
                ""
            };
            let overlay = format!(
                "queue ! videoconvert ! aspectratiocrop aspect-ratio=16/9 ! videoscale ! video/x-raw,width={},height={}{flip} ! queue ! comp.sink_1",
                o.width, o.height
            );
            let cam_src = format!(
                "{} ! videorate ! video/x-raw,framerate=30/1",
                camera_source(&cam.source)
            );
            match &cam.separate_file {
                None => parts.push(format!("{cam_src} ! {overlay}")),
                Some(file) => {
                    parts.push(format!("{cam_src} ! tee name=camtee ! {overlay}"));
                    parts.push(format!(
                        "camtee. ! queue max-size-time=3000000000 max-size-buffers=0 max-size-bytes=0 ! videoconvert ! video/x-raw,format=I420 ! {enc} ! h264parse ! queue ! mp4mux name=cammux ! filesink location={}",
                        path_str(file)
                    ));
                }
            }
        }
    }

    if let (false, Some(ae)) = (plan.audio.is_empty(), &plan.audio_encoder) {
        let aenc = audio_encoder_fragment(ae);
        if plan.audio.len() > 1 && !plan.separate_tracks {
            parts.push(format!(
                "audiomixer name=amix ! audioconvert ! audio/x-raw,rate=48000,channels=2 ! queue ! {aenc} ! queue ! mux."
            ));
            for a in &plan.audio {
                parts.push(format!("{} ! queue ! amix.", pulse(a)));
            }
        } else {
            for a in &plan.audio {
                parts.push(format!("{} ! queue ! {aenc} ! queue ! mux.", pulse(a)));
            }
        }
    }

    // A compositor only sends a frame when the desktop changes, and a PipeWire source can sit on
    // the end-of-stream request until it does. So the portal recording keeps its index (`moov`)
    // written and refreshed every second: a file that was cut short is still playable.
    let robust = if matches!(plan.source, VideoSource::PipeWire { .. }) {
        " reserved-max-duration=14400000000000 reserved-moov-update-period=250000000"
    } else {
        ""
    };
    parts.push(format!(
        "mp4mux name=mux{robust} ! filesink location={}",
        path_str(&plan.output)
    ));
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(element: &'static str, hardware: bool) -> VideoEncoder {
        VideoEncoder {
            element,
            label: "x",
            hardware,
        }
    }

    fn plan() -> Plan {
        Plan {
            source: VideoSource::X11 {
                crop: Rect::new(10, 20, 1280, 720),
                xid: None,
                cursor: true,
            },
            width: 1280,
            height: 720,
            fps: 30,
            kbps: 5000,
            video_encoder: enc("x264enc", false),
            low_power: false,
            audio: vec![],
            separate_tracks: false,
            audio_encoder: None,
            webcam: None,
            output: PathBuf::from("/tmp/out.mp4"),
        }
    }

    #[test]
    fn hardware_is_preferred_when_asked_and_present() {
        let has = |e: &str| ["vah264enc", "v4l2h264enc", "x264enc", "openh264enc"].contains(&e);
        let names = |hw, arm| {
            video_candidates(&has, hw, arm)
                .iter()
                .map(|e| e.element)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(true, false), ["vah264enc", "x264enc", "openh264enc"]);
        assert_eq!(
            names(true, true),
            ["vah264enc", "v4l2h264enc", "x264enc", "openh264enc"]
        );
        assert_eq!(names(false, true), ["x264enc", "openh264enc"]);
        assert!(video_candidates(&|_| false, true, false).is_empty());
    }

    #[test]
    fn low_power_machines_get_a_lower_frame_rate() {
        assert_eq!(effective_fps(60, false, true).0, 30);
        assert!(effective_fps(60, false, true).1.is_some());
        assert_eq!(effective_fps(60, true, true), (60, None));
        assert_eq!(effective_fps(60, false, false), (60, None));
        assert_eq!(effective_fps(24, false, true), (24, None));
        assert!(is_low_power("Raspberry Pi 5 Model B Rev 1.0", 4, true));
        assert!(!is_low_power("", 16, false));
        assert!(is_low_power("", 4, true));
    }

    #[test]
    fn audio_prefers_aac_then_opus() {
        let has = |e: &str| ["opusenc", "voaacenc"].contains(&e);
        let l = audio_candidates(&has);
        assert_eq!(l[0].element, "voaacenc");
        assert_eq!(l[1].element, "opusenc");
        assert!(audio_candidates(&|_| false).is_empty());
    }

    #[test]
    fn screen_only() {
        let s = build(&plan());
        assert!(s.starts_with(
            "ximagesrc startx=10 starty=20 endx=1289 endy=739 use-damage=false show-pointer=true ! videoconvert"
        ));
        assert!(s.contains("framerate=30/1,format=I420"));
        assert!(s.contains("x264enc bitrate=5000 speed-preset=veryfast"));
        assert!(s.ends_with("mp4mux name=mux ! filesink location=\"/tmp/out.mp4\""));
        assert!(!s.contains("pulsesrc") && !s.contains("compositor"));
    }

    #[test]
    fn window_uses_its_id() {
        let mut p = plan();
        p.source = VideoSource::X11 {
            crop: Rect::new(0, 0, 640, 480),
            xid: Some(4194305),
            cursor: false,
        };
        let s = build(&p);
        assert!(s.starts_with("ximagesrc xid=4194305 use-damage=false show-pointer=false"));
    }

    #[test]
    fn pipewire_crop_counts_from_the_edges() {
        let mut p = plan();
        p.source = VideoSource::PipeWire {
            fd: 7,
            node: 42,
            crop: Some(Rect::new(100, 50, 640, 480)),
            full: (1920, 1080),
        };
        let s = build(&p);
        assert!(s.starts_with("pipewiresrc name=pw fd=7 path=42 do-timestamp=true ! queue"));
        assert!(
            s.contains("videoconvert ! video/x-raw,format=I420 ! appsink name=cap")
                && s.contains("appsrc name=feed is-live=true format=time do-timestamp=true"),
            "the recorder helper repeats frames between the appsink and the appsrc"
        );
        let plain = build_with(&p, false);
        assert!(plain.starts_with(
            "pipewiresrc name=pw fd=7 path=42 do-timestamp=true keepalive-time=1000 ! queue"
        ));
        assert!(!plain.contains("appsink") && !plain.contains("appsrc"));
        assert!(
            s.contains("mp4mux name=mux reserved-max-duration=")
                && s.contains("reserved-moov-update-period=250000000"),
            "a cut-short portal recording must still have its index"
        );
        assert!(!build(&plan()).contains("reserved-max-duration"));
    }

    #[test]
    fn a_cleaned_microphone_is_read_from_standard_input() {
        let mut p = plan();
        let mic = AudioSource {
            device: Some("mic".into()),
            piped: true,
        };
        p.audio = vec![
            AudioSource {
                device: Some("sink.monitor".into()),
                piped: false,
            },
            mic.clone(),
        ];
        p.audio_encoder = Some(AudioEncoder {
            element: "avenc_aac",
            label: "AAC",
        });
        let s = build(&p);
        assert_eq!(s.matches("fdsrc fd=0 ! rawaudioparse").count(), 1);
        assert_eq!(
            s.matches("pulsesrc").count(),
            1,
            "only the system sound is captured here"
        );
        assert!(s.contains("layout=interleaved"));
        let cap = capture_description(&mic);
        assert!(cap.starts_with("-q pulsesrc device=\"mic\""));
        assert!(cap.ends_with("fdsink fd=1"));
    }

    #[test]
    fn two_audio_sources_mix_or_stay_apart() {
        let mut p = plan();
        p.audio = vec![
            AudioSource {
                device: Some("sink.monitor".into()),
                piped: false,
            },
            AudioSource {
                device: None,
                piped: false,
            },
        ];
        p.audio_encoder = Some(AudioEncoder {
            element: "avenc_aac",
            label: "AAC",
        });
        let mixed = build(&p);
        assert_eq!(mixed.matches("amix.").count(), 2);
        assert!(mixed.contains("device=\"sink.monitor\""));
        assert_eq!(mixed.matches("avenc_aac").count(), 1);
        p.separate_tracks = true;
        let apart = build(&p);
        assert!(!apart.contains("audiomixer"));
        assert_eq!(apart.matches("avenc_aac").count(), 2);
        assert_eq!(
            apart.matches("! mux.").count(),
            3,
            "video plus two audio tracks"
        );
    }

    #[test]
    fn webcam_overlay_and_separate_file() {
        let mut p = plan();
        p.webcam = Some(WebcamPlan {
            source: CameraSource::Device("/dev/video0".into()),
            corner: Corner::BottomRight,
            size_fraction: 0.25,
            mirror: true,
            separate_file: Some(PathBuf::from("/tmp/cam.mp4")),
        });
        let s = build(&p);
        // 25% of 1280 = 320 wide, 16:9 = 180 high, 26 px in from the corner (2% margin).
        assert!(
            s.contains("sink_1::xpos=934 sink_1::ypos=514 sink_1::width=320 sink_1::height=180")
        );
        assert!(s.contains("v4l2src device=\"/dev/video0\""));
        assert!(s.contains("videoflip video-direction=horiz"));
        assert!(s.contains("tee name=camtee"));
        assert!(s.contains("filesink location=\"/tmp/cam.mp4\""));
        p.webcam.as_mut().unwrap().separate_file = None;
        p.webcam.as_mut().unwrap().source = CameraSource::TestPattern;
        let s = build(&p);
        assert!(s.contains("videotestsrc is-live=true"));
        assert!(!s.contains("camtee"));
    }

    #[test]
    fn quoting_survives_odd_paths() {
        let mut p = plan();
        p.output = PathBuf::from("/tmp/he\"llo\\.mp4");
        assert!(build(&p).contains(r#"location="/tmp/he\"llo\\.mp4""#));
    }
}
