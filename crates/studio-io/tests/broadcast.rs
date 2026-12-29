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
    // The program queue is bounded and drops pictures when the encoder is behind (by design: a
    // live show must not lag). On a loaded machine (seven encodes at once on a two-core runner)
    // a fixed number of pictures can therefore arrive short, so keep the program running, in
    // real time, until the destination has what the test asserts, and fail only if it never does.
    let enough = |server: &RtmpTestServer| {
        server
            .sessions()
            .first()
            .is_some_and(|s| s.video.len() > 80 && s.audio.len() > 50 && s.audio_format().is_some())
    };
    let t = Instant::now();
    let mut next = 100;
    while !enough(&server) {
        assert!(
            t.elapsed() < Duration::from_secs(60),
            "timed out: sent (video {:?}, audio {:?}, dropped {})",
            server.sessions().first().map(|s| s.video.len()),
            server.sessions().first().map(|s| s.audio.len()),
            b.status("yt").dropped
        );
        feed(&mut b, next, 10);
        next += 10;
    }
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

#[test]
fn destinations_with_matching_settings_share_one_encode_and_can_join_and_leave_while_live() {
    if !have_ffmpeg() {
        return;
    }
    use std::sync::atomic::{AtomicU32, Ordering};
    let dir = std::env::temp_dir().join(format!("studio-io-bc3-{}", std::process::id()));
    let (s1, s2, s3) = (
        RtmpTestServer::start().unwrap(),
        RtmpTestServer::start().unwrap(),
        RtmpTestServer::start().unwrap(),
    );
    let encodes = Arc::new(AtomicU32::new(0));
    let counter = encodes.clone();
    let store = Arc::new(MemoryStore::default());
    let mut b = Broadcaster::new(store, Some(dir.clone()))
        .with_encoder(Arc::new(move |s| {
            counter.fetch_add(1, Ordering::SeqCst);
            start_best(s, false).map(|(e, _)| e)
        }))
        .with_backoff(Backoff {
            base: Duration::from_millis(100),
            max: Duration::from_millis(300),
        });
    for (id, srv, w, h) in [
        ("a", &s1, 320, 180),
        ("b", &s2, 320, 180),
        ("c", &s3, 480, 270),
    ] {
        let mut spec = DestSpec::new(id, id, DestKind::Rtmp, &srv.url("live"));
        spec.width = w;
        spec.height = h;
        spec.video_kbps = 600;
        b.upsert(spec).unwrap();
        b.set_key(id, "k").unwrap();
    }
    b.start("a").unwrap();
    b.start("b").unwrap();
    assert_eq!(
        encodes.load(Ordering::SeqCst),
        1,
        "a and b share one encoder"
    );
    b.start("c").unwrap();
    assert_eq!(
        encodes.load(Ordering::SeqCst),
        2,
        "c has other settings: its own encoder"
    );
    feed(&mut b, 0, 90);
    wait("a, b and c live", 15, || {
        ["a", "b", "c"].iter().all(|i| b.status(i).phase == "live")
    });
    // one backup file per encode, not per destination
    assert_eq!(b.status("a").backup_path, b.status("b").backup_path);
    assert_ne!(b.status("a").backup_path, b.status("c").backup_path);
    // switch b off while live: a carries on
    b.stop("b");
    assert_eq!(b.status("b").phase, "idle");
    let before = s1.sessions()[0].video.len();
    feed(&mut b, 90, 45);
    assert!(s1.sessions()[0].video.len() > before, "a kept streaming");
    // and b back on: it joins the running encode (no new encoder) and receives from a keyframe
    b.start("b").unwrap();
    assert_eq!(encodes.load(Ordering::SeqCst), 2);
    let mut f = 135;
    let t = Instant::now();
    while s2.sessions().len() < 2 || s2.sessions()[1].video.len() < 20 {
        feed(&mut b, f, 15);
        f += 15;
        assert!(t.elapsed() < Duration::from_secs(30), "b never came back");
    }
    assert!(
        s2.sessions()[1].video[0].1,
        "b's second session starts on a keyframe"
    );
    assert_eq!(s2.sessions()[1].resolution(), Some((320, 180)));
    b.stop_all();
    assert!(!b.any_live());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_address_that_is_itself_a_credential_is_kept_like_a_key() {
    use studio_io::broadcast::{is_redacted, secret_address};
    let dir = std::env::temp_dir().join(format!("se-addr-{}", std::process::id()));
    let (mut b, store) = broadcaster(&dir);
    let whip = "https://customer-abc.cloudflarestream.com/SECRETTOKEN123/webRTC/publish";
    let srt = "srt://ingest.example.test:9000?streamid=publish/live/SECRETSTREAMID&passphrase=SECRETPASS1234";
    b.upsert(DestSpec::new("w", "Whip", DestKind::Whip, whip))
        .unwrap();
    b.upsert(DestSpec::new("s", "Srt", DestKind::Srt, srt))
        .unwrap();
    // only the scheme and host are in the spec (what the state and the destinations file show)
    assert_eq!(
        b.spec("w").unwrap().url,
        "https://customer-abc.cloudflarestream.com/\u{2026}"
    );
    assert_eq!(
        b.spec("s").unwrap().url,
        "srt://ingest.example.test:9000/\u{2026}"
    );
    let shown = serde_json::to_string(&b.specs()).unwrap();
    for secret in ["SECRETTOKEN123", "SECRETSTREAMID", "SECRETPASS1234"] {
        assert!(
            !shown.contains(secret),
            "{secret} must not be in what is saved or shown"
        );
    }
    // the whole address went to the credential store
    assert_eq!(store.get("stream-url/w").unwrap().as_deref(), Some(whip));
    assert_eq!(store.get("stream-url/s").unwrap().as_deref(), Some(srt));
    // saving the form again with what the state showed keeps the stored address
    let mut again = b.spec("w").unwrap().clone();
    again.name = "Renamed".into();
    b.upsert(again).unwrap();
    assert_eq!(store.get("stream-url/w").unwrap().as_deref(), Some(whip));
    assert!(is_redacted(&b.spec("w").unwrap().url));
    // a plain server address is not a credential, and replacing a secret one clears the stored copy
    b.upsert(DestSpec::new(
        "w",
        "Whip",
        DestKind::Whip,
        "https://whip.example.test/",
    ))
    .unwrap();
    assert_eq!(store.get("stream-url/w").unwrap(), None);
    assert_eq!(b.spec("w").unwrap().url, "https://whip.example.test/");
    // removing a destination removes its stored address
    b.remove("s");
    assert_eq!(store.get("stream-url/s").unwrap(), None);
    // the rule itself
    assert!(secret_address(DestKind::Rtmp, "rtmps://live.example.test:443/app").is_none());
    assert!(secret_address(DestKind::Rtmp, "rtmp://user:pw@host/app").is_some());
    assert!(secret_address(DestKind::Rtmp, "rtmp://host/app?token=abc").is_some());
    assert!(secret_address(DestKind::Srt, "example.test:9000").is_none());
    assert!(
        secret_address(DestKind::Srt, "example.test:9000?streamid=abc")
            .unwrap()
            .ends_with("example.test:9000/\u{2026}")
    );
    assert!(secret_address(DestKind::Whip, "https://whip.example.test").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_redacted_address_with_nothing_stored_asks_for_it_again() {
    let dir = std::env::temp_dir().join(format!("se-addr2-{}", std::process::id()));
    let (mut b, _store) = broadcaster(&dir);
    let err = b
        .upsert(DestSpec::new(
            "w",
            "Whip",
            DestKind::Whip,
            "https://host.example.test/\u{2026}",
        ))
        .unwrap_err();
    assert!(err.contains("Paste it again"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn choosing_destinations_starts_nothing_and_a_new_one_joins_the_choice() {
    let mut b = Broadcaster::new(Arc::new(MemoryStore::default()), None);
    let spec = |id: &str| DestSpec::new(id, id, DestKind::Rtmp, "rtmp://127.0.0.1:9/live");
    b.upsert(spec("a")).unwrap();
    b.upsert(spec("b")).unwrap();
    assert!(!b.selection_limited() && b.selected("a"));
    b.select(Some(vec!["b".into()]));
    assert!(b.selection_limited() && b.selected("b") && !b.selected("a"));
    assert!(!b.running("a") && !b.running("b") && !b.selection_pending());
    b.upsert(spec("c")).unwrap();
    assert!(
        b.selected("c"),
        "a destination just added is meant to be used"
    );
    // A show naming only destinations that are gone sends nowhere, not everywhere.
    b.select(Some(vec!["gone".into()]));
    let errors = b.start_all();
    assert!(errors[0].1.contains("None of the chosen"), "{errors:?}");
    assert!(!b.running("a") && !b.running("b") && !b.running("c"));
    b.select(None);
    assert!(!b.selection_limited());
}
