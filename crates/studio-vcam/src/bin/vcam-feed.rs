//! Test/feeder tool: pushes the SnapEye test pattern (or nothing, to show the no-signal card) into a
//! virtual camera. Used by CI to prove a camera really appears and carries the right picture, and
//! handy by hand: `vcam-feed --v4l2 /dev/video10 --seconds 10`.
//!
//!   vcam-feed --ring FILE   create the shared ring file (Windows/macOS camera sources read it)
//!   vcam-feed --v4l2 DEV    feed a v4l2loopback device (Linux)
//!   vcam-feed --pipewire    feed a PipeWire video node (Linux)
//!   vcam-feed --windows-dll DLL   register the camera DLL, create the Media Foundation virtual
//!                                 camera and feed it (Windows 11 22H2+)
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

    #[cfg(windows)]
    let win_dll = arg(&args, "--windows-dll");
    #[cfg(windows)]
    let ring_override = win_dll.as_ref().map(|_| {
        let pd = std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
        studio_vcam::platform::windows_layout::ring_path(&pd, "camera")
    });
    #[cfg(not(windows))]
    let ring_override: Option<PathBuf> = None;
    let ring = if let Some(p) = ring_override.or_else(|| arg(&args, "--ring").map(PathBuf::from)) {
        #[cfg(windows)]
        if win_dll.is_some() {
            studio_vcam::platform::windows::prepare_ring_dir(&p).expect("prepare the ring folder");
        }
        Ring::create_file(&p, DEFAULT_SLOTS, VcamFormat::MAX, fmt).expect("create ring file")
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

    // `--auto`: the app's own Linux path (picks v4l2loopback or PipeWire itself).
    #[cfg(target_os = "linux")]
    let mut auto = if args.iter().any(|a| a == "--auto") {
        let cam = studio_vcam::platform::linux::LinuxCamera::start(VcamConfig {
            format: fmt,
            ..Default::default()
        })
        .expect("start the Linux camera");
        println!("camera via {}", cam.via);
        Some(cam)
    } else {
        None
    };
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

    #[cfg(windows)]
    let _win = win_dll.as_ref().map(|dll| {
        use studio_vcam::platform::windows::{register_source, Scope, VirtualCamera};
        let scope = if args.iter().any(|a| a == "--machine") {
            Scope::Machine
        } else {
            Scope::CurrentUser
        };
        register_source(std::path::Path::new(dll), scope).expect("register the camera DLL");
        println!("registered {dll} ({scope:?})");
        match VirtualCamera::start("SnapEye Camera") {
            Ok(c) => {
                println!("virtual camera started");
                c
            }
            Err(e) => {
                eprintln!("virtual camera could not start: {e}");
                let _ = studio_vcam::platform::windows::unregister_source(scope);
                std::process::exit(3);
            }
        }
    });

    println!(
        "feeding {}x{}@{} for {seconds}s",
        fmt.width, fmt.height, fmt.fps
    );
    let mut n = 0u64;
    while t0.elapsed() < Duration::from_secs(u64::from(seconds)) {
        let now = Instant::now();
        #[cfg(target_os = "linux")]
        if let Some(cam) = auto.as_mut() {
            let _ = cam.session().send_bgra(&card::test_pattern(fmt, n), now);
            n += 1;
            std::thread::sleep(Duration::from_micros(fmt.interval_us()));
            continue;
        }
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
    #[cfg(windows)]
    if let Some(cam) = _win {
        drop(cam);
        let scope = if args.iter().any(|a| a == "--machine") {
            studio_vcam::platform::windows::Scope::Machine
        } else {
            studio_vcam::platform::windows::Scope::CurrentUser
        };
        studio_vcam::platform::windows::unregister_source(scope).expect("unregister");
        if let Some(p) = ring_path_for_cleanup() {
            studio_vcam::platform::windows::remove_ring_dir(&p);
        }
    }
    println!("done, {n} pictures");
}

#[cfg(windows)]
fn ring_path_for_cleanup() -> Option<PathBuf> {
    let pd = std::env::var_os("ProgramData").map(PathBuf::from)?;
    Some(studio_vcam::platform::windows_layout::ring_path(
        &pd, "camera",
    ))
}
