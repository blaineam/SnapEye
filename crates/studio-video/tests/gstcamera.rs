//! Cameras on Linux and macOS through GStreamer: parsing of what the platform reports, the command
//! line, and real frames from GStreamer's test source (and from a V4L2 device when CI supplies one).

use std::time::{Duration, Instant};

use studio_video::gstcamera::*;
use studio_video::sources::{CameraProvider, ShowClock, VideoSource};

/// Output of `gst-device-monitor-1.0 -f Video/Source` on a MacBook with a phone nearby (trimmed).
const MAC: &str = "Probing devices...

Monitoring devices, waiting for devices to be removed or new devices to be added...

Device found:

	name  : MacBook Pro Camera
	class : Video/Source
	caps  : video/x-raw(memory:GLMemory), width=1920, height=1080, format={ (string)UYVY, (string)YUY2 }, framerate=[ 15/1, 30/1 ], texture-target=rectangle
	        video/x-raw, width=1080, height=1920, format={ (string)UYVY, (string)YUY2, (string)NV12, (string)ARGB, (string)BGRA }, framerate=[ 15/1, 30/1 ]
	        video/x-raw, width=1920, height=1080, format={ (string)UYVY, (string)YUY2, (string)NV12, (string)ARGB, (string)BGRA }, framerate=[ 15/1, 30/1 ]
	        video/x-raw, width=1280, height=720, format={ (string)UYVY, (string)YUY2, (string)NV12, (string)ARGB, (string)BGRA }, framerate=[ 15/1, 30/1 ]
	        video/x-raw, width=640, height=480, format={ (string)UYVY, (string)YUY2, (string)NV12, (string)ARGB, (string)BGRA }, framerate=[ 15/1, 30/1 ]
	properties:
		device.api = avf
		avf.unique_id = 6C707041-05AC-0010-0008-000000000001
	gst-launch-1.0 avfvideosrc device-index=0 ! ...


Device found:

	name  : iPhone Camera
	class : Video/Source
	caps  : video/x-raw, width=1920, height={ (int)1080, (int)1440 }, format={ (string)UYVY, (string)YUY2 }, framerate=[ 1/1, 60/1 ]
	        video/x-raw, width=640, height=480, format={ (string)UYVY, (string)YUY2 }, framerate=[ 1/1, 60/1 ]
	properties:
		device.api = avf
	gst-launch-1.0 avfvideosrc device-index=1 ! ...
";

const LINUX: &str = "Device found:

	name  : Integrated Camera: Integrated C
	class : Video/Source
	caps  : video/x-raw, format=YUY2, width=1280, height=720, pixel-aspect-ratio=1/1, framerate=10/1
	        video/x-raw, format=YUY2, width=640, height=480, pixel-aspect-ratio=1/1, framerate={ (fraction)30/1, (fraction)15/1 }
	        image/jpeg, width=1280, height=720, framerate=30/1
	properties:
		device.path = /dev/video0
	gst-launch-1.0 v4l2src device=/dev/video0 ! ...

Device found:

	name  : Broken
	class : Video/Source
	caps  : video/x-raw, width=640, height=480
	gst-launch-1.0 someothersrc ! ...
";

#[test]
fn macos_device_monitor_output_becomes_cameras_with_sizes() {
    let c = parse_monitor(MAC);
    assert_eq!(c.len(), 2);
    assert_eq!(
        (c[0].id.as_str(), c[0].name.as_str()),
        ("avf:0", "MacBook Pro Camera")
    );
    assert_eq!(
        (c[1].id.as_str(), c[1].name.as_str()),
        ("avf:1", "iPhone Camera")
    );
    // Largest first, special-memory duplicates ignored, frame rate is the best on offer.
    assert_eq!(
        c[0].formats,
        vec![
            Format {
                width: 1920,
                height: 1080,
                max_fps: 30
            },
            Format {
                width: 1080,
                height: 1920,
                max_fps: 30
            },
            Format {
                width: 1280,
                height: 720,
                max_fps: 30
            },
            Format {
                width: 640,
                height: 480,
                max_fps: 30
            },
        ]
    );
    assert_eq!(
        c[1].formats[0],
        Format {
            width: 1920,
            height: 1080,
            max_fps: 60
        }
    );
}

#[test]
fn linux_device_monitor_output_uses_the_device_path_and_skips_what_it_cannot_open() {
    let c = parse_monitor(LINUX);
    assert_eq!(c.len(), 1, "the unknown source type is left out: {c:?}");
    assert_eq!(c[0].id, "/dev/video0");
    assert_eq!(c[0].name, "Integrated Camera: Integrated C");
    assert_eq!(
        c[0].formats,
        vec![
            Format {
                width: 1280,
                height: 720,
                max_fps: 10
            },
            Format {
                width: 640,
                height: 480,
                max_fps: 30
            },
        ]
    );
    assert!(parse_monitor("").is_empty());
    assert!(parse_monitor("Probing devices...\n").is_empty());
}

#[test]
fn sysfs_listing_keeps_only_picture_nodes_in_numeric_order() {
    let d = tempfile::tempdir().unwrap();
    for (n, name, idx) in [
        ("video10", "Loop Camera", "0"),
        ("video2", "Webcam", "0"),
        ("video3", "Webcam", "1"), // metadata node
        ("videoX", "odd", "0"),
    ] {
        let p = d.path().join(n);
        std::fs::create_dir(&p).unwrap();
        std::fs::write(p.join("name"), format!("{name}\n")).unwrap();
        std::fs::write(p.join("index"), format!("{idx}\n")).unwrap();
    }
    std::fs::create_dir(d.path().join("v4l-subdev0")).unwrap();
    let l = list_sysfs(d.path());
    let ids: Vec<_> = l.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["/dev/video2", "/dev/video10", "/dev/videoX"]);
    assert_eq!(l[0].name, "Webcam");
    assert!(list_sysfs(&d.path().join("nope")).is_empty());
}

#[test]
fn requests_parse_sizes_and_reject_nonsense() {
    let r = Request::parse("/dev/video0").unwrap();
    assert_eq!((r.width, r.height, r.fps), (1280, 720, 30));
    let r = Request::parse("avf:1#1920x1080@25").unwrap();
    assert_eq!(
        (r.device.as_str(), r.width, r.height, r.fps),
        ("avf:1", 1920, 1080, 25)
    );
    assert_eq!(Request::parse("test#640x360").unwrap().fps, 30);
    for bad in [
        "x#abc",
        "x#0x0",
        "x#640",
        "x#640x480@0",
        "x#99999x1",
        "x#640x480@xyz",
    ] {
        assert!(Request::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn command_lines_name_the_right_source_and_ask_for_rgba_at_the_size() {
    let line = |s: &str| capture_args(&Request::parse(s).unwrap()).map(|a| a.join(" "));
    let v4l = line("/dev/video4#640x480@15").unwrap();
    assert!(
        v4l.starts_with("-q v4l2src device=/dev/video4 ! videoconvert ! videoscale ! videorate"),
        "{v4l}"
    );
    assert!(
        v4l.contains("video/x-raw,format=RGBA,width=640,height=480,framerate=15/1"),
        "{v4l}"
    );
    assert!(v4l.ends_with("fdsink fd=1 sync=false"), "{v4l}");
    assert!(line("avf:2")
        .unwrap()
        .contains("avfvideosrc device-index=2 !"));
    assert!(line("test")
        .unwrap()
        .contains("videotestsrc is-live=true pattern=smpte"));
    assert!(line("test:red").unwrap().contains("pattern=red"));
    // Nothing else becomes a pipeline: no injection through the device name.
    for bad in [
        "test:red ! fakesink",
        "avf:x",
        "/dev/video0 ! filesink",
        "/dev/sda",
        "rtsp://x",
        "test:",
    ] {
        assert!(line(bad).is_err(), "{bad}");
    }
}

fn need_gst() -> bool {
    if available() {
        return true;
    }
    assert!(
        std::env::var("STUDIO_REQUIRE_GST").is_err(),
        "STUDIO_REQUIRE_GST is set but gst-launch-1.0 cannot run"
    );
    eprintln!("SKIPPED: GStreamer is not installed");
    false
}

fn first_frame(src: &mut Box<dyn VideoSource>) -> studio_video::Frame {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(f) = src.poll(0) {
            return f;
        }
        assert!(Instant::now() < end, "no frame");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_test_camera_is_listed_and_delivers_frames_of_the_requested_size_and_colour() {
    if !need_gst() {
        return;
    }
    let cams = GstCameras;
    assert!(cams.list().iter().any(|c| c.id == "test"));
    let clock = ShowClock::start();
    let mut src = cams.open("test:red#320x180@30", &clock).unwrap();
    assert_eq!(src.size(), Some((320, 180)));
    assert_eq!(src.describe(), "test:red");
    let f = first_frame(&mut src);
    assert_eq!((f.width, f.height), (320, 180));
    assert_eq!(f.rgba.len(), 320 * 180 * 4);
    for p in f.rgba.as_chunks::<4>().0.iter().step_by(997) {
        assert!(p[0] > 200 && p[1] < 60 && p[2] < 60 && p[3] == 255, "{p:?}");
    }
    // Frames keep coming, stamped in increasing show time.
    let second = first_frame(&mut src);
    assert!(second.pts >= f.pts);
    let mut blue = cams.open("test:blue#64x64", &clock).unwrap();
    let b = first_frame(&mut blue);
    assert!(b.rgba[2] > 200 && b.rgba[0] < 60);
}

#[test]
fn a_camera_that_is_not_there_says_so_and_dropping_a_camera_stops_its_process() {
    if !need_gst() {
        return;
    }
    let clock = ShowClock::start();
    let err = GstCameras
        .open("/dev/video99", &clock)
        .err()
        .expect("no such camera");
    assert!(err.to_string().contains("/dev/video99"), "{err}");
    let t = Instant::now();
    let cam = GstCamera::open(&Request::parse("test#160x90").unwrap(), &clock).unwrap();
    assert!(!cam.ended());
    drop(cam); // joins the reader thread; would hang if the process were not stopped
    assert!(t.elapsed() < Duration::from_secs(30));
}

/// CI's v4l2loopback job (scripts/ci/linux-v4l2.sh) sets this to the loopback device that GStreamer
/// feeds with a colour-bar test pattern.
#[test]
fn a_real_v4l2_device_through_the_same_provider() {
    let Ok(dev) = std::env::var("STUDIO_V4L2_DEVICE") else {
        eprintln!("SKIPPED: no STUDIO_V4L2_DEVICE");
        return;
    };
    let cams = GstCameras;
    assert!(cams.list().iter().any(|c| c.id == dev), "{:?}", cams.list());
    let clock = ShowClock::start();
    let mut src = cams.open(&format!("{dev}#640x360@30"), &clock).unwrap();
    let f = first_frame(&mut src);
    assert_eq!((f.width, f.height), (640, 360));
    // SMPTE bars: the left bar is light grey, the far right of the top is blue-ish, so the picture is not flat.
    let px = |x: usize, y: usize| &f.rgba[(y * 640 + x) * 4..(y * 640 + x) * 4 + 3];
    assert_ne!(px(20, 20), px(620, 20), "bars differ");
}

/// The real macOS camera, only when a person asks for it (opening it lights the camera and asks
/// for permission): `STUDIO_REAL_CAMERA=1 cargo test -p studio-video --test gstcamera`.
#[test]
fn a_real_camera_when_asked_for() {
    if std::env::var("STUDIO_REAL_CAMERA").is_err() || !available() {
        eprintln!("SKIPPED: set STUDIO_REAL_CAMERA=1 to open a real camera");
        return;
    }
    let cams = GstCameras;
    let list = cams.list();
    let real = list.iter().find(|c| c.id != "test").expect("a camera");
    let clock = ShowClock::start();
    let mut src = cams.open(&real.id, &clock).unwrap();
    let f = first_frame(&mut src);
    assert_eq!((f.width, f.height), (1280, 720));
}
