#![cfg(feature = "srt")]
//! SRT output against a real SRT listener (srt-tokio in listen mode), decoding the received
//! transport stream.
use futures::{SinkExt, StreamExt};
use srt_tokio::SrtSocket;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_io::avc;
use studio_io::flv::{summarize, FlvWriter};
use studio_io::rtmp::StreamInfo;
use studio_io::srt::SrtPublisher;
use studio_io::stream::*;
use studio_io::ts::demux;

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

fn free_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Accepts connections one after another; each yields the bytes received. `cut_first_after`
/// hangs up on the first connection once it has that many bytes.
fn listener(port: u16, cut_first_after: Option<usize>) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let sessions: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let s2 = sessions.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            for n in 0..4 {
                let mut tries = 0;
                let mut sock = loop {
                    match SrtSocket::builder()
                        .latency(Duration::from_millis(120))
                        .listen_on(port)
                        .await
                    {
                        Ok(s) => break s,
                        Err(_) if tries < 30 => {
                            tries += 1;
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                        Err(_) => return,
                    }
                };
                s2.lock().unwrap().push(vec![]);
                while let Ok(Some(Ok((_, b)))) =
                    tokio::time::timeout(Duration::from_secs(3), sock.next()).await
                {
                    let mut g = s2.lock().unwrap();
                    let cur = g.last_mut().unwrap();
                    cur.extend_from_slice(&b);
                    if n == 0 && cut_first_after.is_some_and(|c| cur.len() >= c) {
                        break;
                    }
                }
                let _ = sock.close().await;
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        });
    });
    sessions
}

fn video(i: u32) -> Packet {
    let key = i.is_multiple_of(30);
    let mut avcc = vec![0, 0, 3, 0xe8, if key { 0x65 } else { 0x41 }];
    avcc.extend(std::iter::repeat_n(i as u8, 999));
    Packet::Video {
        pts_ms: i * 1000 / 30,
        key,
        avcc,
    }
}

fn start(port: u16, backup: &Shared) -> Streamer {
    let addr = format!("127.0.0.1:{port}");
    Streamer::start(
        Box::new(move || {
            SrtPublisher::connect(
                &addr,
                Some("show-key"),
                Duration::from_millis(120),
                Duration::from_secs(3),
            )
        }),
        StreamInfo {
            width: 1280,
            height: 720,
            fps: 30.0,
            video_kbps: 4000,
            sample_rate: 48000,
            channels: 2,
            audio_kbps: 128,
        },
        Backoff {
            base: Duration::from_millis(100),
            max: Duration::from_millis(300),
        },
        Box::new(FlvWriter::new(backup.clone()).unwrap()),
        2048,
    )
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_program_arrives_as_a_transport_stream_with_the_right_codec_size_rate_and_audio() {
    let port = free_port();
    let sessions = listener(port, None);
    let backup = Shared::default();
    let mut s = start(port, &backup);
    s.push(Packet::VideoConfig {
        sps: SPS.to_vec(),
        pps: PPS.to_vec(),
    });
    s.push(Packet::AudioConfig {
        asc: vec![0x11, 0x90],
    });
    wait_for("live", || s.status().state == StreamState::Live);
    for i in 0..90 {
        s.push(video(i));
        if i % 2 == 0 {
            s.push(Packet::Audio {
                pts_ms: i * 1000 / 30,
                aac: vec![0x21, i as u8, 7, 7],
            });
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    // Everything must be at the receiver before the stream is stopped: SRT holds data for its
    // latency, and what is still in flight when the sender closes is lost.
    wait_for("data", || {
        sessions.lock().unwrap().first().is_some_and(|b| {
            let d = demux(&b[..b.len() - b.len() % 188]);
            d.video.len() >= 90 && d.audio.len() >= 45
        })
    });
    s.stop();
    std::thread::sleep(Duration::from_millis(200));
    let got = sessions.lock().unwrap()[0].clone();
    assert_eq!(got.len() % 188, 0);
    let d = demux(&got);
    assert!(d.has_pat && d.has_pmt);
    assert_eq!(
        (d.sync_errors, d.continuity_errors),
        (0, 0),
        "no packet lost on a clean link"
    );
    assert_eq!(d.video.len(), 90);
    let nals = avc::split_annexb(&d.video[0].1);
    assert_eq!(avc::sps_resolution(nals[1]), Some((1280, 720)));
    let ticks: Vec<u64> = d.video.windows(2).map(|w| w[1].0 - w[0].0).collect();
    let mut sorted = ticks.clone();
    sorted.sort_unstable();
    let fps = 90_000.0 / sorted[sorted.len() / 2] as f64;
    assert!((fps - 30.0).abs() < 1.5, "fps {fps}");
    assert_eq!(d.audio.len(), 45);
    assert_eq!(&d.audio[0].1[..2], [0xff, 0xf1], "ADTS AAC");
    assert_eq!(
        summarize(&backup.0.lock().unwrap()).unwrap().video_frames,
        90
    );
}

#[test]
fn a_hung_up_receiver_is_reconnected_and_the_backup_keeps_every_frame() {
    let port = free_port();
    let sessions = listener(port, Some(60_000));
    let backup = Shared::default();
    let mut s = start(port, &backup);
    s.push(Packet::VideoConfig {
        sps: SPS.to_vec(),
        pps: PPS.to_vec(),
    });
    s.push(Packet::AudioConfig {
        asc: vec![0x11, 0x90],
    });
    wait_for("live", || s.status().state == StreamState::Live);
    let mut i = 0;
    wait_for("reconnect", || {
        s.push(video(i));
        i += 1;
        std::thread::sleep(Duration::from_millis(4));
        s.status().reconnects >= 1 && i % 30 == 0
    });
    for _ in 0..60 {
        s.push(video(i));
        i += 1;
        std::thread::sleep(Duration::from_millis(4));
    }
    let st = s.stop();
    assert!(st.reconnects >= 1, "{st:?}");
    std::thread::sleep(Duration::from_millis(800));
    let got = sessions.lock().unwrap().clone();
    assert!(got.len() >= 2, "{} sessions", got.len());
    // The second connection starts on a keyframe, with the tables, and is clean.
    let d = demux(&got[1]);
    assert!(d.has_pat && d.has_pmt && !d.video.is_empty());
    assert!(
        avc::split_annexb(&d.video[0].1)
            .iter()
            .any(|n| n[0] & 0x1f == 7),
        "resumes on a keyframe with SPS"
    );
    assert_eq!(
        summarize(&backup.0.lock().unwrap()).unwrap().video_frames,
        i as usize
    );
}
