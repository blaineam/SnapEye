#![cfg(feature = "webrtc-stack")]
//! WebRTC over loopback: a "phone" sending to Studio's receiver, and Studio publishing over WHIP
//! to a small WHIP server built on the same stack. These prove our offer/answer handling,
//! H.264 packetising and the supervisor; they do not prove a real browser or WHIP service
//! interoperates (see the release gate).
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_io::avc;
use studio_io::flv::{summarize, FlvWriter};
use studio_io::phone_code;
use studio_io::rtcio::*;
use studio_io::rtmp::StreamInfo;
use studio_io::stream::*;

const SPS: [u8; 25] = [
    0x67, 0x42, 0xc0, 0x1f, 0xd9, 0x00, 0x50, 0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10,
    0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83, 0x24, 0x80,
];
const PPS: [u8; 5] = [0x68, 0xcb, 0x83, 0xcb, 0x20];

fn annexb_au(i: u32, key: bool) -> Vec<u8> {
    let mut v = vec![];
    if key {
        for ps in [&SPS[..], &PPS[..]] {
            v.extend_from_slice(&[0, 0, 0, 1]);
            v.extend_from_slice(ps);
        }
    }
    v.extend_from_slice(&[0, 0, 0, 1, if key { 0x65 } else { 0x41 }]);
    v.extend((0..3000u32).map(|k| (k as u8).wrapping_add(i as u8) | 1));
    v
}

#[test]
fn a_phone_answers_the_offer_and_its_video_and_audio_arrive() {
    let (studio, offer_code) = Receiver::offer("127.0.0.1:0").unwrap();
    assert!(phone_code::decode(&offer_code)
        .unwrap()
        .sdp
        .contains("m=video"));
    let (mut phone, answer_code) = PhoneSender::answer("127.0.0.1:0", &offer_code).unwrap();
    // The wrong code in the wrong place is explained, not a crash.
    assert!(studio
        .accept_answer(&offer_code)
        .unwrap_err()
        .to_string()
        .contains("computer's own code"));
    studio.accept_answer(&answer_code).unwrap();
    assert!(
        phone.wait_connected(Duration::from_secs(15)),
        "the peers never connected"
    );

    for i in 0..45u32 {
        phone
            .send_video(&annexb_au(i, i % 30 == 0), Duration::from_millis(33))
            .unwrap();
        if i % 2 == 0 {
            phone
                .send_audio(&[0xf8, 0xff, 0xfe, i as u8], Duration::from_millis(20))
                .unwrap();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let (mut video, mut audio) = (vec![], vec![]);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(10) && (video.len() < 40 || audio.is_empty()) {
        match studio.next(Duration::from_millis(200)) {
            Some(Incoming::Video { rtp_ts, annexb }) => video.push((rtp_ts, annexb)),
            Some(Incoming::Audio { opus, .. }) => audio.push(opus),
            _ => {}
        }
    }
    assert!(video.len() >= 40, "{} video frames arrived", video.len());
    let first = avc::split_annexb(&video[0].1);
    assert_eq!(first[0], SPS, "the first picture carries the SPS");
    assert_eq!(avc::sps_resolution(first[0]), Some((1280, 720)));
    assert!(
        video.windows(2).all(|w| w[1].0 != w[0].0),
        "one access unit per timestamp"
    );
    assert!(!audio.is_empty() && audio.iter().all(|a| a[..3] == [0xf8, 0xff, 0xfe]));
    phone.close();
    studio.close();
}

/// A WHIP endpoint: answers POSTed offers using the receiving peer, checks the bearer token,
/// remembers what arrived and whether the client deleted the resource.
struct Whip {
    port: u16,
    video: Arc<Mutex<Vec<Vec<u8>>>>,
    deleted: Arc<Mutex<bool>>,
    posts: Arc<Mutex<u32>>,
}

fn whip_server(token: &'static str) -> Whip {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let video: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let deleted = Arc::new(Mutex::new(false));
    let posts = Arc::new(Mutex::new(0));
    let (v2, d2, p2) = (video.clone(), deleted.clone(), posts.clone());
    std::thread::spawn(move || {
        let mut receivers: Vec<Receiver> = vec![];
        for s in l.incoming() {
            let mut s: TcpStream = s.unwrap();
            let mut buf = vec![0u8; 65536];
            let mut got = 0;
            let (head_end, len) = loop {
                let k = s.read(&mut buf[got..]).unwrap_or(0);
                if k == 0 {
                    break (0, 0);
                }
                got += k;
                let text = String::from_utf8_lossy(&buf[..got]).into_owned();
                if let Some(h) = text.find("\r\n\r\n") {
                    let len = text
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if got >= h + 4 + len {
                        break (h + 4, len);
                    }
                }
            };
            if head_end == 0 {
                continue;
            }
            let text = String::from_utf8_lossy(&buf[..head_end + len]).into_owned();
            let method = text.split_whitespace().next().unwrap().to_owned();
            let authorized = text.contains(&format!("Authorization: Bearer {token}"));
            if method == "DELETE" {
                *d2.lock().unwrap() = true;
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            }
            if !authorized {
                let _ = s.write_all(
                    b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            }
            *p2.lock().unwrap() += 1;
            let (r, answer) = Receiver::answer("127.0.0.1:0", &text[head_end..]).unwrap();
            let resp = format!("HTTP/1.1 201 Created\r\nContent-Type: application/sdp\r\nLocation: /whip/resource/1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
            let _ = s.write_all(resp.as_bytes());
            drop(s);
            // Collect what the client sends on a thread of its own.
            let v3 = v2.clone();
            receivers.push(r);
            let r = receivers.last().unwrap();
            let _ = r;
            let idx = receivers.len() - 1;
            let rx: &'static Receiver = Box::leak(Box::new(receivers.swap_remove(idx)));
            std::thread::spawn(move || loop {
                match rx.next(Duration::from_millis(200)) {
                    Some(Incoming::Video { annexb, .. }) => v3.lock().unwrap().push(annexb),
                    Some(Incoming::Closed) => break,
                    _ => {}
                }
            });
        }
    });
    Whip {
        port,
        video,
        deleted,
        posts,
    }
}

fn info() -> StreamInfo {
    StreamInfo {
        width: 1280,
        height: 720,
        fps: 30.0,
        video_kbps: 4000,
        sample_rate: 48000,
        channels: 2,
        audio_kbps: 128,
    }
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);
impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn whip_publishes_h264_with_the_token_and_deletes_the_resource_when_done() {
    let server = whip_server("s3cret");
    let url = format!("http://127.0.0.1:{}/whip/endpoint", server.port);
    let backup = Shared::default();
    let mut s = Streamer::start(
        Box::new(move || WhipPublisher::connect(&url, Some("s3cret"), "127.0.0.1:0")),
        info(),
        Backoff {
            base: Duration::from_millis(200),
            max: Duration::from_millis(500),
        },
        Box::new(FlvWriter::new(backup.clone()).unwrap()),
        512,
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
        assert!(t.elapsed() < Duration::from_secs(20), "{:?}", s.status());
        std::thread::sleep(Duration::from_millis(50));
    }
    for i in 0..60u32 {
        let key = i % 30 == 0;
        let (annexb, _) = (annexb_au(i, false), ());
        let mut avcc = vec![];
        for nal in avc::split_annexb(&annexb) {
            avcc.extend_from_slice(&(nal.len() as u32).to_be_bytes());
            avcc.extend_from_slice(nal);
        }
        if key {
            avcc[4] = 0x65;
        }
        s.push(Packet::Video {
            pts_ms: i * 1000 / 30,
            key,
            avcc,
        });
        s.push(Packet::Audio {
            pts_ms: i * 1000 / 30,
            aac: vec![1, 2, 3],
        });
        std::thread::sleep(Duration::from_millis(15));
    }
    std::thread::sleep(Duration::from_millis(500));
    s.stop();
    let t = Instant::now();
    while !*server.deleted.lock().unwrap() {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "the WHIP resource was never deleted"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let got = server.video.lock().unwrap().clone();
    assert!(
        got.len() >= 40,
        "{} frames reached the WHIP server",
        got.len()
    );
    let first = avc::split_annexb(&got[0]);
    assert_eq!(
        avc::sps_resolution(first[0]),
        Some((1280, 720)),
        "it starts on a keyframe with the SPS"
    );
    assert_eq!(*server.posts.lock().unwrap(), 1);
    // The backup still has every frame and the audio the WHIP side could not carry.
    let flv = summarize(&backup.0.lock().unwrap()).unwrap();
    assert_eq!((flv.video_frames, flv.audio_frames), (60, 60));
}

#[test]
fn a_wrong_token_is_refused_with_a_plain_message_and_not_retried() {
    let server = whip_server("right");
    let url = format!("http://127.0.0.1:{}/whip/endpoint", server.port);
    let mut s = Streamer::start(
        Box::new(move || WhipPublisher::connect(&url, Some("wrong"), "127.0.0.1:0")),
        info(),
        Backoff {
            base: Duration::from_millis(50),
            max: Duration::from_millis(100),
        },
        Box::new(FlvWriter::new(Shared::default()).unwrap()),
        64,
    );
    s.push(Packet::VideoConfig {
        sps: SPS.to_vec(),
        pps: PPS.to_vec(),
    });
    let t = Instant::now();
    loop {
        if let StreamState::Failed(m) = s.status().state {
            assert!(m.contains("stream key") || m.contains("refused"), "{m}");
            assert!(!m.contains("wrong"));
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", s.status());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(*server.posts.lock().unwrap(), 0);
    s.stop();
}
