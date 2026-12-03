//! The broadcaster end to end against the in-repo RTMP ingest: the program's pictures (1280x720)
//! and a tone become a 640x360 stream with sound and a local MP4 backup; a dropped connection
//! comes back by itself; a refused key is explained; the key never shows in a status. Uses the
//! test-only ffmpeg encoder (skips without ffmpeg; the Linux runner sets STUDIO_REQUIRE_FFPROBE).
use std::sync::Arc;
use std::time::{Duration, Instant};
use studio_io::broadcast::*;
use studio_io::encode::{find_ffmpeg, start_best};
use studio_io::rtmp_server::RtmpTestServer;
use studio_io::secrets::{MemoryStore, SecretStore};
use studio_io::stream::Backoff;
use studio_video::frame::Frame;

fn have_ffmpeg() -> bool {
    if find_ffmpeg().is_some() {
        return true;
    }
    assert!(
        std::env::var_os("STUDIO_REQUIRE_FFPROBE").is_none(),
        "ffmpeg is required here"
    );
    eprintln!("ffmpeg not installed; skipping");
    false
}

fn program(i: u64) -> Arc<Frame> {
    let bgra = snapeye_core::camera::test_pattern(i);
    Arc::new(Frame::from_bgra(1280, 720, &bgra, 1280 * 4, true, i * 33_333).unwrap())
}

fn wait(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(secs), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn broadcaster(dir: &std::path::Path) -> (Broadcaster, Arc<MemoryStore>) {
    let store = Arc::new(MemoryStore::default());
    let b = Broadcaster::new(store.clone(), Some(dir.to_path_buf()))
        .with_encoder(Arc::new(|s| start_best(s, false).map(|(e, _)| e)))
        .with_backoff(Backoff {
            base: Duration::from_millis(100),
            max: Duration::from_millis(300),
        });
    (b, store)
}

/// Feed `secs` of program at 30 fps with a tone, in real time.
fn feed(b: &mut Broadcaster, from: u64, frames: u64) {
    let mut phase = 0f64;
    for f in from..from + frames {
        b.push_frame(&program(f), (f * 1000 / 30) as u32);
        let tone: Vec<f32> = (0..1600)
            .map(|_| {
                let s = (phase * std::f64::consts::TAU).sin() as f32 * 0.5;
                phase = (phase + 440.0 / 48000.0).fract();
                s
            })
            .collect();
        b.push_audio(&tone, &tone);
        std::thread::sleep(Duration::from_millis(33));
    }
}

#[test]
fn the_program_goes_out_at_the_destinations_size_with_sound_and_a_backup() {
    if !have_ffmpeg() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("studio-io-bc-{}", std::process::id()));
    let server = RtmpTestServer::start().unwrap();
    let (mut b, _store) = broadcaster(&dir);
    let mut spec = DestSpec::new("yt", "YouTube", DestKind::Rtmp, &server.url("live2"));
    spec.width = 640;
    spec.height = 360;
    spec.video_kbps = 1500;
    b.upsert(spec).unwrap();
    assert!(
        b.start("yt").unwrap_err().contains("stream key"),
        "no key yet"
    );
    b.set_key("yt", "very-secret-key-123").unwrap();
    assert!(b.has_key("yt"));
    b.start("yt").unwrap();
    feed(&mut b, 0, 100);
    wait("live", 15, || b.any_live());
    let st = b.status("yt");
    assert_eq!(st.phase, "live");
    let json = serde_json::to_string(&st).unwrap() + &serde_json::to_string(&b.specs()).unwrap();
    assert!(
        !json.contains("very-secret-key-123"),
        "the key is nowhere in what the UI sees"
    );
    feed(&mut b, 100, 30);
    wait("sent", 15, || {
        server
            .sessions()
            .first()
            .is_some_and(|s| s.video.len() > 80)
    });
    let got = server.sessions()[0].clone();
    assert_eq!(got.key, "very-secret-key-123");
    assert_eq!(
        got.resolution(),
        Some((640, 360)),
        "scaled to the destination"
    );
    assert_eq!(got.audio_format(), Some((48000, 2)));
    assert!(got.audio.len() > 50);
    assert!(got.video[0].1, "starts on a keyframe");
    let st = b.status("yt");
    assert!(st.backup_path.is_some());
    b.stop("yt");
    assert_eq!(b.status("yt").phase, "idle");
    assert!(!b.any_live());
    // the backup is a real MP4 that was written while streaming
    let path = st.backup_path.unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert!(
        &bytes[4..8] == b"ftyp" && bytes.len() > 20_000,
        "{} bytes",
        bytes.len()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_dropped_connection_comes_back_and_a_refused_key_is_explained() {
    if !have_ffmpeg() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("studio-io-bc2-{}", std::process::id()));
    let server = RtmpTestServer::start().unwrap();
    let (mut b, _s) = broadcaster(&dir);
    b.set_backup(false);
    let mut spec = DestSpec::new("d", "Server", DestKind::Rtmp, &server.url("live"));
    spec.width = 320;
    spec.height = 180;
    spec.video_kbps = 600;
    b.upsert(spec).unwrap();
    b.set_key("d", "k-1").unwrap();
    server.set_drop_after_video(Some(30));
    b.start("d").unwrap();
    let mut f = 0;
    let mut saw_reconnect = false;
    let t = Instant::now();
    loop {
        feed(&mut b, f, 15);
        f += 15;
        let st = b.status("d");
        saw_reconnect |= st.phase == "reconnecting";
        if st.reconnects >= 1 && st.phase == "live" {
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(30),
            "never came back: {st:?}"
        );
    }
    assert!(saw_reconnect || b.status("d").reconnects >= 1);
    b.stop("d");

    // a refused key stops with a plain message and is not retried
    server.set_drop_after_video(None);
    server.set_reject_publish(true);
    b.start("d").unwrap();
    wait("error", 15, || {
        feed(&mut b, 0, 5);
        b.status("d").phase == "error"
    });
    let m = b.status("d").message;
    assert!(m.contains("stream key") && !m.contains("k-1"), "{m}");
    b.stop("d");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_settings_and_a_missing_encoder_are_explained() {
    let store: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
    let mut b = Broadcaster::new(store, None)
        .with_encoder(Arc::new(|_| Err("No video encoder here.".to_owned())));
    let mut s = DestSpec::new("x", "X", DestKind::Rtmp, "rtmp://127.0.0.1:1/live");
    s.width = 1281;
    assert!(b.upsert(s.clone()).unwrap_err().contains("even"));
    s.width = 1280;
    s.fps = 0;
    assert!(b.upsert(s.clone()).unwrap_err().contains("frame rate"));
    s.fps = 30;
    b.upsert(s).unwrap();
    b.set_key("x", "k").unwrap();
    assert_eq!(b.start("x").unwrap_err(), "No video encoder here.");
    assert_eq!(b.status("x").phase, "idle");
    assert!(b.start("nope").unwrap_err().contains("does not exist"));
}
