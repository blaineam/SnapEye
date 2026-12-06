mod support;

/// The fake runtime records to the file named by an environment variable, which is process
/// wide: the tests that read recordings take turns.
static RECORDING: std::sync::Mutex<()> = std::sync::Mutex::new(());
use std::path::Path;
use studio_io::ndi::*;

#[test]
fn missing_runtime_is_a_friendly_state_not_a_crash() {
    let e = NdiRuntime::load_from(Path::new("/definitely/not/here/libndi.so.6"))
        .err()
        .expect("must fail");
    assert!(e.is_missing());
    let msg = e.to_string();
    assert!(
        msg.contains("not installed") && msg.contains("ndi.video"),
        "{msg}"
    );
}

#[test]
fn a_library_without_the_entry_point_is_reported_as_unusable() {
    // The standard C library loads but is not an NDI runtime.
    let libc = if cfg!(target_os = "macos") {
        "/usr/lib/libSystem.B.dylib"
    } else if cfg!(windows) {
        "kernel32.dll"
    } else {
        "libc.so.6"
    };
    let e = NdiRuntime::load_from(Path::new(libc))
        .err()
        .expect("must fail");
    assert!(matches!(e, NdiError::RuntimeUnusable { .. }), "{e}");
}

#[test]
fn discovers_sources() {
    let rt = NdiRuntime::load_from(support::fake_ndi()).unwrap();
    assert_eq!(rt.version(), "fake-ndi 6.3");
    let s = rt.find_sources(100).unwrap();
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].name, "FAKE-PC (Pattern A)");
    assert_eq!(s[1].url, "127.0.0.1:5962");
}

#[test]
fn receives_video_and_audio_with_timestamps() {
    let rt = NdiRuntime::load_from(support::fake_ndi()).unwrap();
    let src = rt.find_sources(10).unwrap().remove(0);
    let mut rx = rt.receiver(&src, "Studio").unwrap();
    let (mut video, mut audio) = (vec![], vec![]);
    for _ in 0..6 {
        match rx.capture(10) {
            Received::Video(v) => video.push(v),
            Received::Audio(a) => audio.push(a),
            Received::Nothing => panic!("the fake always delivers"),
        }
    }
    assert_eq!((video.len(), audio.len()), (3, 3));
    let v = &video[1];
    assert_eq!((v.width, v.height, v.frame_rate), (64, 36, (30000, 1001)));
    assert_eq!(v.bgra.len(), 64 * 36 * 4);
    // Pattern: B=x, G=y, R=frame; BGRX alpha forced opaque; padding stripped.
    let px = |x: usize, y: usize| &v.bgra[(y * 64 + x) * 4..][..4];
    assert_eq!(px(5, 7), &[5, 7, 1, 255]);
    assert_eq!(px(63, 35), &[63, 35, 1, 255]);
    assert_eq!(v.timestamp, Some(333_667 + 7));
    assert!(video[0].timestamp < video[1].timestamp && video[1].timestamp < video[2].timestamp);
    let a = &audio[0];
    assert_eq!(
        (a.sample_rate, a.channels.len(), a.channels[0].len()),
        (48000, 2, 480)
    );
    assert!((a.channels[0][100] - 0.1).abs() < 1e-6);
    assert!(a.channels[1].iter().all(|s| *s == 0.5));
    assert_eq!(a.timestamp, Some(7));
}

#[test]
fn sends_the_program_and_the_runtime_records_it() {
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    let rec = std::env::temp_dir().join(format!("studio-io-rec-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&rec);
    std::env::set_var("FAKE_NDI_RECORD", &rec);
    let rt = NdiRuntime::load_from(support::fake_ndi()).unwrap();
    {
        let mut tx = rt.sender("SnapEye Studio Program").unwrap();
        assert_eq!(tx.connections(), 1);
        let frame: Vec<u8> = (0..4 * 4 * 2).map(|i| i as u8).collect();
        tx.send_video(4, 2, (30, 1), &frame, Some(1234)).unwrap();
        tx.send_audio(48000, &[vec![0.25; 8], vec![0.5; 8]], None)
            .unwrap();
        // Wrong size and mismatched channels are refused, not sent.
        assert!(tx.send_video(4, 2, (30, 1), &frame[..5], None).is_err());
        assert!(tx
            .send_audio(48000, &[vec![0.0; 3], vec![0.0; 4]], None)
            .is_err());
    }
    let text = std::fs::read_to_string(&rec).unwrap();
    let sum: u32 = (0..32u32).sum();
    assert!(text.contains("sender SnapEye Studio Program"), "{text}");
    assert!(
        text.contains(&format!("video 4 2 BGRA 30/1 tc=1234 sum={sum}")),
        "{text}"
    );
    assert!(text.contains("audio 48000 2 8 sum=6.000"), "{text}");
    assert_eq!(
        text.matches("video").count(),
        1,
        "bad frames were sent: {text}"
    );
    assert!(text.contains("sender-closed"));
}

#[test]
fn a_runtime_that_fails_to_start_is_reported() {
    // Run in a child process so the env var does not leak into the other tests.
    if std::env::var("STUDIO_IO_CHILD").is_ok() {
        let e = NdiRuntime::load_from(support::fake_ndi())
            .err()
            .expect("must fail");
        assert!(matches!(e, NdiError::InitFailed));
        return;
    }
    let st = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "a_runtime_that_fails_to_start_is_reported",
            "--exact",
            "--nocapture",
        ])
        .env("STUDIO_IO_CHILD", "1")
        .env("FAKE_NDI_FAIL_INIT", "1")
        .status()
        .unwrap();
    assert!(st.success());
}

#[test]
fn the_input_thread_finds_the_source_delivers_frames_and_stops_cleanly() {
    use std::sync::{Arc, Mutex};
    let rt = NdiRuntime::load_from(support::fake_ndi()).unwrap();
    let events: Arc<Mutex<Vec<&'static str>>> = Arc::default();
    let e2 = events.clone();
    let input = NdiInput::start(rt.clone(), "FAKE-PC (Pattern B)", move |ev| {
        e2.lock().unwrap().push(match ev {
            NdiEvent::Video(v) => {
                assert_eq!((v.width, v.height), (64, 36));
                "video"
            }
            NdiEvent::Audio(_) => "audio",
            NdiEvent::Connected => "connected",
            NdiEvent::Lost => "lost",
        });
    });
    let t = std::time::Instant::now();
    while events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| **e == "video")
        .count()
        < 3
    {
        assert!(
            t.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            events.lock().unwrap()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(input); // joins the thread
    let ev = events.lock().unwrap().clone();
    assert_eq!(ev[0], "connected");
    assert!(ev.contains(&"audio"));

    // A source that is not on the network is reported as lost, and the thread still stops.
    let lost: Arc<Mutex<u32>> = Arc::default();
    let l2 = lost.clone();
    let input = NdiInput::start(rt, "NOT-THERE (Nothing)", move |ev| {
        if matches!(ev, NdiEvent::Lost) {
            *l2.lock().unwrap() += 1;
        }
    });
    let t = std::time::Instant::now();
    while *lost.lock().unwrap() == 0 {
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(input);
}

#[test]
fn ndi_ptz_commands_reach_the_runtime_through_studio_cameras_control() {
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    use studio_camera::control::{CameraControl, Control};
    use studio_camera::ndi_ptz::NdiPtzCamera;
    let rec = std::env::temp_dir().join(format!("studio-io-ptz-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&rec);
    std::env::set_var("FAKE_NDI_RECORD", &rec);
    let rt = NdiRuntime::load_from(support::fake_ndi()).unwrap();
    let src = rt.find_sources(10).unwrap().remove(0);
    let rx = rt.receiver(&src, "Studio").unwrap();
    let mut cam = NdiPtzCamera::new(rx, "Pattern A");
    assert!(cam.capabilities().unwrap().ptz.pan_tilt);
    cam.ptz_velocity(0.5, -0.25, 0.1).unwrap();
    cam.ptz_stop().unwrap();
    cam.set(Control::Focus, 0.75).unwrap();
    cam.set_auto(Control::Exposure, true).unwrap();
    cam.preset_store(3).unwrap();
    cam.preset_recall(3).unwrap();
    let text = std::fs::read_to_string(&rec).unwrap();
    for want in [
        "ptz pan_tilt_speed 0.5 -0.25",
        "ptz zoom_speed 0.1",
        "ptz focus 0.75",
        "ptz exposure_auto",
        "ptz store_preset 3",
        "ptz recall_preset 3",
    ] {
        assert!(text.contains(want), "missing `{want}` in:\n{text}");
    }
    // The stop sends zero speeds.
    assert!(text.contains("ptz pan_tilt_speed 0 0"), "{text}");
    // A sender that refuses a command is an error in words, not silence.
    let e = cam.preset_recall(99).unwrap_err().to_string();
    assert!(e.contains("did not take the command"), "{e}");
}

#[test]
fn phones_and_tablets_have_no_ndi_at_all() {
    // The one rule every UI follows: NDI is simply not offered where the runtime cannot exist.
    let mobile = cfg!(any(
        target_os = "ios",
        target_os = "tvos",
        target_os = "visionos",
        target_os = "watchos",
        target_os = "android"
    ));
    assert_eq!(platform_supported(), !mobile);
    let e = NdiError::NotOnThisPlatform;
    assert!(e.is_not_on_this_platform() && !e.is_missing());
    // Never install instructions, never "this computer".
    let msg = e.to_string();
    assert!(
        !msg.contains("computer") && !msg.contains("ndi.video") && !msg.contains("install"),
        "{msg}"
    );
}
