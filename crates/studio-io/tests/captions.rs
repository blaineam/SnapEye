//! Captions in the stream: cues go in as CEA-608 in the video, come out of the received stream,
//! and survive a dropped connection without being lost or doubled in the backup.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_captions::Cue;
use studio_io::caption::*;
use studio_io::flv::{video_payloads, FlvWriter};
use studio_io::rtmp::{RtmpPublisher, RtmpUrl, StreamInfo};
use studio_io::rtmp_server::RtmpTestServer;
use studio_io::stream::*;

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

fn cues() -> Vec<Cue> {
    let c = |id, s: u64, e: u64, t: &str| Cue {
        id,
        start_us: s * 1_000_000,
        end_us: e * 1_000_000,
        text: t.into(),
        provisional: false,
    };
    vec![
        c(1, 1, 3, "Good morning, everyone."),
        c(2, 3, 4, "Please open your Bibles"),
        c(3, 5, 8, "to the book of Romans,\nchapter eight."),
        c(4, 8, 9, "Let us pray."),
    ]
}

fn frame(i: u32) -> Packet {
    let key = i.is_multiple_of(30);
    let mut avcc = vec![0, 0, 0, 4, if key { 0x65 } else { 0x41 }];
    avcc.extend_from_slice(&[1, 2, 3]);
    Packet::Video {
        pts_ms: i * 1000 / 30,
        key,
        avcc,
    }
}

fn texts(pairs: impl IntoIterator<Item = [u8; 2]>) -> Vec<Shown> {
    let mut d = Cea608Decoder::default();
    pairs.into_iter().filter_map(|p| d.feed(p)).collect()
}

fn run(drop_after: Option<usize>) -> (RtmpTestServer, Vec<u8>) {
    let server = RtmpTestServer::start().unwrap();
    server.set_drop_after_video(drop_after);
    let url = RtmpUrl::new(&server.url("live2"), "k").unwrap();
    let backup = Shared::default();
    let enc = CaptionFeed::new(30.0);
    for c in cues() {
        assert!(enc.push_cue(c));
    }
    let mut s = Streamer::start_with_captions(
        Box::new(move || RtmpPublisher::connect(&url, Duration::from_secs(2))),
        StreamInfo {
            width: 1280,
            height: 720,
            fps: 30.0,
            video_kbps: 4500,
            sample_rate: 48000,
            channels: 2,
            audio_kbps: 128,
        },
        Backoff {
            base: Duration::from_millis(50),
            max: Duration::from_millis(100),
        },
        Box::new(FlvWriter::new(backup.clone()).unwrap()),
        1024,
        Some(enc),
    );
    s.push(Packet::VideoConfig {
        sps: SPS.to_vec(),
        pps: PPS.to_vec(),
    });
    s.push(Packet::AudioConfig {
        asc: vec![0x11, 0x90],
    });
    let t = Instant::now();
    while s.status().state != StreamState::Live {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut waited_for_reconnect = false;
    for i in 0..330 {
        s.push(frame(i));
        std::thread::sleep(Duration::from_millis(4));
        // Right after the cut, wait for the stream to come back so the outage is short and bounded.
        if drop_after.is_some() && !waited_for_reconnect && s.status().reconnects == 0 && i > 140 {
            let t = Instant::now();
            while s.status().reconnects == 0 && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
            waited_for_reconnect = true;
        }
    }
    let st = s.stop();
    if drop_after.is_some() {
        assert!(st.reconnects >= 1, "{st:?}");
    }
    let bytes = backup.0.lock().unwrap().clone();
    (server, bytes)
}

/// Each cue appears; the screen is cleared after it unless the next cue takes over at once.
fn expected() -> Vec<Shown> {
    let cues = cues();
    let mut v = vec![];
    for (i, c) in cues.iter().enumerate() {
        v.push(Shown::Text(c.text.clone()));
        if cues.get(i + 1).is_none_or(|n| n.start_us > c.end_us) {
            v.push(Shown::Cleared);
        }
    }
    v
}

fn wait_sessions(server: &RtmpTestServer, n: usize) {
    let t = Instant::now();
    while server.sessions().len() < n {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(200));
}

#[test]
fn the_received_stream_carries_every_caption_in_order() {
    let (server, backup) = run(None);
    wait_sessions(&server, 1);
    let got = &server.sessions()[0];
    let from_stream = texts(got.video_data.iter().flat_map(|au| extract_pairs(au)));
    assert_eq!(from_stream, expected());
    // The H.264 pictures are still there, one per frame, and the config is announced.
    assert_eq!(got.video.len(), 330);
    assert_eq!(got.resolution(), Some((1280, 720)));
    // And the backup has the same captions.
    assert_eq!(
        texts(
            video_payloads(&backup)
                .iter()
                .flat_map(|au| extract_pairs(au))
        ),
        expected()
    );
}

#[test]
fn a_dropped_connection_neither_loses_nor_repeats_captions() {
    // Cut the first session after 150 frames (5 s): in the middle of cue 3.
    let (server, backup) = run(Some(150));
    wait_sessions(&server, 2);
    // The backup is the whole truth: every cue once, in order.
    assert_eq!(
        texts(
            video_payloads(&backup)
                .iter()
                .flat_map(|au| extract_pairs(au))
        ),
        expected()
    );

    let sessions = server.sessions();
    let first = texts(
        sessions[0]
            .video_data
            .iter()
            .flat_map(|au| extract_pairs(au)),
    );
    assert_eq!(
        &first[..4],
        &expected()[..4],
        "cues 1 and 2 reached the first session"
    );
    let later = texts(
        sessions[1]
            .video_data
            .iter()
            .flat_map(|au| extract_pairs(au)),
    );
    // The caption on screen when the stream came back is shown again, whole, by the re-send.
    let cue3 = Shown::Text(cues()[2].text.clone());
    assert!(
        later.contains(&cue3),
        "cue 3 missing after reconnect: {later:?}"
    );
    assert!(
        later.contains(&Shown::Text(cues()[3].text.clone())),
        "cue 4 missing: {later:?}"
    );
    // Nothing is garbled: every caption a viewer could see is one of ours (or an empty screen),
    // and no caption repeats back to back.
    let known: Vec<Shown> = expected()
        .into_iter()
        .chain([Shown::Text(String::new())])
        .collect();
    for s in first.iter().chain(&later) {
        assert!(known.contains(s), "unexpected caption {s:?}");
    }
    for w in later.windows(2) {
        assert_ne!(w[0], w[1], "a caption repeated: {later:?}");
    }
}
