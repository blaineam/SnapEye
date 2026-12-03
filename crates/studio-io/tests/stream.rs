use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_io::flv::{summarize, FlvWriter};
use studio_io::rtmp::{RtmpPublisher, RtmpUrl, StreamInfo};
use studio_io::rtmp_server::RtmpTestServer;
use studio_io::stream::*;

// A real 1280x720 SPS and a PPS, and a made-up IDR and P frame payload (the receiver does not decode).
const SPS: [u8; 25] = [
    0x67, 0x42, 0xc0, 0x1f, 0xd9, 0x00, 0x50, 0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10,
    0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83, 0x24, 0x80,
];
const PPS: [u8; 5] = [0x68, 0xcb, 0x83, 0xcb, 0x20];

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn info() -> StreamInfo {
    StreamInfo {
        width: 1280,
        height: 720,
        fps: 30.0,
        video_kbps: 4500,
        sample_rate: 48000,
        channels: 2,
        audio_kbps: 128,
    }
}

fn start(server: &RtmpTestServer, key: &str, backup: &Shared) -> Streamer {
    let url = RtmpUrl::new(&server.url("live2"), key).unwrap();
    let connector = move || RtmpPublisher::connect(&url, Duration::from_secs(2));
    Streamer::start(
        Box::new(connector),
        info(),
        Backoff {
            base: Duration::from_millis(50),
            max: Duration::from_millis(200),
        },
        Box::new(FlvWriter::new(backup.clone()).unwrap()),
        512,
    )
}

fn video(i: u32) -> Packet {
    let key = i.is_multiple_of(30);
    let mut avcc = vec![0, 0, 0, 6, if key { 0x65 } else { 0x41 }];
    avcc.extend_from_slice(&[i as u8; 5]);
    Packet::Video {
        pts_ms: i * 1000 / 30,
        key,
        avcc,
    }
}

fn audio(i: u32) -> Packet {
    Packet::Audio {
        pts_ms: i * 1024 * 1000 / 48000,
        aac: vec![0x21, i as u8, 0, 0],
    }
}

fn configs(s: &mut Streamer) {
    s.push(Packet::VideoConfig {
        sps: SPS.to_vec(),
        pps: PPS.to_vec(),
    });
    s.push(Packet::AudioConfig {
        asc: vec![0x11, 0x90],
    });
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_server_receives_h264_aac_at_the_right_size_rate_and_format() {
    let server = RtmpTestServer::start().unwrap();
    let backup = Shared::default();
    let mut s = start(&server, "secret-key-123", &backup);
    configs(&mut s);
    wait_for("live", || s.status().state == StreamState::Live);
    for i in 0..90 {
        s.push(video(i));
        if i.is_multiple_of(2) {
            s.push(audio(i / 2));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let st = s.stop();
    assert_eq!(st.state, StreamState::Stopped);
    // the server reads on its own thread: give it the time to take in what was sent
    wait_for("the server to read everything", || {
        server
            .sessions()
            .first()
            .is_some_and(|g| g.video.len() >= 90 && g.audio.len() >= 45)
    });
    let got = &server.sessions()[0];
    assert_eq!(got.app, "live2");
    assert_eq!(got.key, "secret-key-123");
    assert_eq!(got.resolution(), Some((1280, 720)));
    let fps = got.fps().unwrap();
    assert!((fps - 30.0).abs() < 1.0, "fps {fps}");
    assert_eq!(got.audio_format(), Some((48000, 2)));
    assert_eq!(got.video.len(), 90);
    assert_eq!(got.video.iter().filter(|v| v.1).count(), 3);
    assert_eq!(got.audio.len(), 45);
    let meta = got.metadata.as_ref().unwrap();
    assert_eq!(meta.get("videocodecid").and_then(|v| v.as_num()), Some(7.0));
    assert_eq!(
        meta.get("audiocodecid").and_then(|v| v.as_num()),
        Some(10.0)
    );
    assert_eq!(meta.get("width").and_then(|v| v.as_num()), Some(1280.0));
    wait_for("the server to see the clean end", || {
        server.sessions()[0].ended_cleanly
    });
}

#[test]
fn a_dropped_connection_reconnects_and_the_backup_stays_whole() {
    let server = RtmpTestServer::start().unwrap();
    let backup = Shared::default();
    let mut s = start(&server, "k", &backup);
    configs(&mut s);
    wait_for("live", || s.status().state == StreamState::Live);
    server.set_drop_after_video(Some(20));
    let mut sent = 0;
    // 150 frames over about 4.5 seconds of show time would be slow; pace by waiting for the drop.
    for i in 0..300 {
        s.push(video(i));
        s.push(audio(i));
        sent += 1;
        std::thread::sleep(Duration::from_millis(4));
    }
    wait_for("reconnect", || {
        let st = s.status();
        st.reconnects >= 1 && st.state == StreamState::Live
    });
    // Frames after the reconnect start at a keyframe (index 300 is one).
    for i in 300..360 {
        s.push(video(i));
        s.push(audio(i));
        sent += 1;
        std::thread::sleep(Duration::from_millis(2));
    }
    let st = s.stop();
    assert!(st.reconnects >= 1, "{st:?}");
    assert!(
        st.video_dropped > 0,
        "frames during the outage are dropped from the stream: {st:?}"
    );
    let sessions = server.sessions();
    assert!(sessions.len() >= 2, "{} sessions", sessions.len());
    for later in &sessions[1..] {
        // Re-announced: configuration present, and video resumed on a keyframe.
        assert_eq!(later.resolution(), Some((1280, 720)));
        assert_eq!(later.audio_format(), Some((48000, 2)));
        if let Some(first) = later.video.first() {
            assert!(
                first.1,
                "a resumed stream must start on a keyframe: {first:?}"
            );
        }
    }
    // The backup has every frame, once, in order, regardless of the outage.
    let flv = summarize(&backup.0.lock().unwrap()).unwrap();
    assert_eq!(flv.video_frames, sent);
    assert!(flv.has_video_config && flv.has_audio_config);
    assert!(
        flv.video_timestamps.windows(2).all(|w| w[1] > w[0]),
        "timestamps must keep counting"
    );
    assert_eq!(flv.audio_frames, sent);
}

#[test]
fn a_refused_key_stops_with_a_clear_message_and_the_backup_continues() {
    let server = RtmpTestServer::start().unwrap();
    server.set_reject_publish(true);
    let backup = Shared::default();
    let mut s = start(&server, "wrong", &backup);
    configs(&mut s);
    for i in 0..30 {
        s.push(video(i));
    }
    wait_for("failure", || {
        matches!(s.status().state, StreamState::Failed(_))
    });
    for i in 30..60 {
        s.push(video(i));
    }
    let StreamState::Failed(msg) = s.status().state else {
        unreachable!()
    };
    assert!(msg.contains("stream key"), "{msg}");
    assert!(
        !msg.contains("wrong"),
        "the key must not appear in messages"
    );
    s.stop();
    assert_eq!(
        summarize(&backup.0.lock().unwrap()).unwrap().video_frames,
        60
    );
}

#[test]
fn an_unreachable_server_keeps_retrying_with_backoff_and_never_blocks_the_show() {
    // Nothing listens on this port.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let url = RtmpUrl::new(&format!("rtmp://127.0.0.1:{port}/live"), "k").unwrap();
    let backup = Shared::default();
    let mut s = Streamer::start(
        Box::new(move || RtmpPublisher::connect(&url, Duration::from_millis(200))),
        info(),
        Backoff {
            base: Duration::from_millis(20),
            max: Duration::from_millis(60),
        },
        Box::new(FlvWriter::new(backup.clone()).unwrap()),
        16,
    );
    let t = Instant::now();
    configs(&mut s);
    for i in 0..500 {
        s.push(video(i));
    }
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "pushing must not wait for the network"
    );
    wait_for(
        "retries",
        || matches!(s.status().state, StreamState::Reconnecting { attempt, .. } if attempt >= 3),
    );
    s.stop();
    assert_eq!(
        summarize(&backup.0.lock().unwrap()).unwrap().video_frames,
        500
    );
}
