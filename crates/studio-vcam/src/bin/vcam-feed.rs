//! Test/feeder tool: pushes the SnapEye test pattern (or nothing, to show the no-signal card) into a
//! virtual camera. Used by CI to prove a camera really appears and carries the right picture, and
//! handy by hand: `vcam-feed --v4l2 /dev/video10 --seconds 10`.
//!
//!   vcam-feed --ring FILE   create the shared ring file (Windows/macOS camera sources read it)
//!   vcam-feed --v4l2 DEV    feed a v4l2loopback device (Linux)
//!   vcam-feed --pipewire    feed a PipeWire video node (Linux)
//! Options: --seconds N (default 10), --width W --height H --fps F, --silent (no pictures: no-signal
//! card), --silent-after S (pictures for S seconds, then none).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use studio_vcam::card;
use studio_vcam::config::{VcamConfig, VcamFormat};
use studio_vcam::ring::{Ring, DEFAULT_SLOTS};
use studio_vcam::session::Session;

fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter()
        .position(|a| a == k)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let num = |k: &str, d: u32| arg(&args, k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let fmt = VcamFormat {
        width: num("--width", 1280),
        height: num("--height", 720),
        fps: num("--fps", 30),
    }
    .clamped();
    let seconds = num("--seconds", 10);
    let silent = args.iter().any(|a| a == "--silent");
    let silent_after = arg(&args, "--silent-after").and_then(|v| v.parse::<f64>().ok());

    let ring = if let Some(p) = arg(&args, "--ring") {
        Ring::create_file(&PathBuf::from(p), DEFAULT_SLOTS, VcamFormat::MAX, fmt)
            .expect("create ring file")
    } else {
        Ring::in_memory(DEFAULT_SLOTS, VcamFormat::MAX, fmt)
    };
    let t0 = Instant::now();
    let mut session = Session::start(
        ring.clone(),
        VcamConfig {
            format: fmt,
            ..Default::default()
        },
        t0,
    )
    .expect("start");

    #[cfg(target_os = "linux")]
    let _pump = {
        use studio_vcam::platform::linux::{PipewireSink, V4l2Sink};
        use studio_vcam::platform::Pump;
        if let Some(dev) = arg(&args, "--v4l2") {
            Some(Pump::start(
                ring.clone(),
                Box::new(V4l2Sink::open(std::path::Path::new(&dev)).expect("open v4l2 device")),
            ))
        } else if args.iter().any(|a| a == "--pipewire") {
            Some(Pump::start(
                ring.clone(),
                Box::new(PipewireSink::start("SnapEye Camera", fmt).expect("pipewire pipeline")),
            ))
        } else {
            None
        }
    };

    println!(
        "feeding {}x{}@{} for {seconds}s",
        fmt.width, fmt.height, fmt.fps
    );
    let mut n = 0u64;
    while t0.elapsed() < Duration::from_secs(u64::from(seconds)) {
        let now = Instant::now();
        let quiet = silent || silent_after.is_some_and(|s| t0.elapsed().as_secs_f64() > s);
        if quiet {
            session.tick(now).expect("tick");
        } else {
            session
                .send_bgra(&card::test_pattern(fmt, n), now)
                .expect("send");
            n += 1;
        }
        std::thread::sleep(Duration::from_micros(fmt.interval_us()));
    }
    session.stop();
    println!("done, {n} pictures");
}
