//! The RTSP client against a test camera: codecs, transports, authentication, and what never
//! reaches a log.
use std::time::{Duration, Instant};
use studio_io::rtp::AccessUnit;
use studio_io::rtsp::*;
use studio_io::rtsp_server::*;

const SPS: [u8; 25] = [
    0x67, 0x42, 0xc0, 0x1f, 0xd9, 0x00, 0x50, 0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10,
    0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83, 0x24, 0x80,
];
const PPS: [u8; 5] = [0x68, 0xcb, 0x83, 0xcb, 0x20];

/// Annex B pictures with a keyframe every 30 (IDR slices big enough to need fragmenting).
fn h264_pictures(n: usize) -> Vec<(Vec<u8>, bool)> {
    (0..n)
        .map(|i| {
            let key = i % 30 == 0;
            let mut au = vec![];
            if key {
                for ps in [&SPS[..], &PPS[..]] {
                    au.extend_from_slice(&[0, 0, 0, 1]);
                    au.extend_from_slice(ps);
                }
            }
            au.extend_from_slice(&[0, 0, 0, 1, if key { 0x65 } else { 0x41 }]);
            au.extend((0..if key { 4000 } else { 600 }).map(|k| (k as u8 ^ i as u8) | 1));
            (au, key)
        })
        .collect()
}

fn h264_server(
    auth: Option<ServerAuth>,
    refuse_tcp: bool,
    drop_after: Option<usize>,
) -> RtspTestServer {
    RtspTestServer::start(ServerConfig {
        source: Source::H264 {
            sps: SPS.to_vec(),
            pps: PPS.to_vec(),
            aus: h264_pictures(90),
        },
        fps: 30,
        auth,
        drop_after,
        refuse_tcp,
    })
    .unwrap()
}

fn collect(s: &RtspSession, n: usize, within: Duration) -> Vec<(u32, AccessUnit)> {
    let t = Instant::now();
    let mut v = vec![];
    while v.len() < n && t.elapsed() < within {
        if let Some(Event::Video { pts_ms, unit }) = s.next(Duration::from_millis(100)) {
            v.push((pts_ms, unit));
        }
    }
    v
}

fn cfg(url: &str, mode: TransportMode) -> RtspConfig {
    let mut c = RtspConfig::from_url(url).unwrap();
    c.transport = mode;
    c.timeout = Duration::from_secs(3);
    c
}

#[test]
fn h264_over_tcp_has_the_right_codec_size_rate_and_keyframes() {
    let server = h264_server(None, false, None);
    let s = RtspSession::connect(&cfg(&server.url("live"), TransportMode::Tcp)).unwrap();
    assert_eq!(s.tracks[0].codec, Codec::H264);
    assert_eq!(s.tracks[0].resolution, Some((1280, 720)));
    let pics = collect(&s, 60, Duration::from_secs(10));
    assert_eq!(pics.len(), 60);
    assert!(
        pics[0].1.key,
        "starts on a keyframe with the parameter sets in front"
    );
    let nals = studio_io::avc::split_annexb(&pics[0].1.data);
    assert_eq!((nals[0], nals[1]), (&SPS[..], &PPS[..]));
    assert_eq!(pics.iter().filter(|p| p.1.key).count(), 2);
    // Spacing is the camera's: 1000/30 ms, from RTP timestamps (not network arrival).
    let gaps: Vec<u32> = pics.windows(2).map(|w| w[1].0 - w[0].0).collect();
    assert!(gaps.iter().all(|g| (32..=34).contains(g)), "{gaps:?}");
    // The 4000-byte keyframes were fragmented and put back together.
    assert!(pics[0].1.data.len() > 4000);
    let st = s.stats();
    assert_eq!((st.lost, st.resolution), (0, Some((1280, 720))));
}

#[test]
fn udp_works_and_auto_falls_back_to_it_when_the_camera_refuses_tcp() {
    let server = h264_server(None, false, None);
    let s = RtspSession::connect(&cfg(&server.url("live"), TransportMode::Udp)).unwrap();
    assert!(
        collect(&s, 30, Duration::from_secs(10)).len() >= 25,
        "UDP on loopback may lose a packet but not most"
    );
    drop(s);
    let server = h264_server(None, true, None);
    let s = RtspSession::connect(&cfg(&server.url("live"), TransportMode::Auto)).unwrap();
    assert!(
        collect(&s, 30, Duration::from_secs(10)).len() >= 25,
        "fell back to UDP"
    );
    // Forcing TCP at a camera that refuses it is an error in words.
    let e = RtspSession::connect(&cfg(&server.url("live"), TransportMode::Tcp))
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("461"), "{e}");
}

#[test]
fn digest_and_basic_authentication_work_and_a_wrong_password_is_refused_in_words() {
    for digest in [true, false] {
        let server = h264_server(
            Some(ServerAuth {
                user: "admin".into(),
                pass: "hunter2-secret".into(),
                digest,
            }),
            false,
            None,
        );
        let mut c = cfg(&server.url("live"), TransportMode::Tcp);
        c.credentials = Some(Credentials::new("admin", "hunter2-secret"));
        let s = RtspSession::connect(&c).unwrap();
        assert!(
            collect(&s, 5, Duration::from_secs(5)).len() == 5,
            "digest={digest}"
        );
        drop(s);

        let mut bad = cfg(&server.url("live"), TransportMode::Tcp);
        bad.credentials = Some(Credentials::new("admin", "wrong-password-xyz"));
        let e = RtspSession::connect(&bad).err().unwrap();
        assert!(matches!(e, RtspError::Unauthorized));
        let msg = e.to_string();
        assert!(
            msg.contains("user name or password")
                && !msg.contains("wrong-password-xyz")
                && !msg.contains("hunter2"),
            "{msg}"
        );
        // No credentials at all is also "unauthorized", not a hang.
        assert!(matches!(
            RtspSession::connect(&cfg(&server.url("live"), TransportMode::Tcp))
                .err()
                .unwrap(),
            RtspError::Unauthorized
        ));
    }
}

#[test]
fn the_password_is_never_sent_in_clear_with_digest_and_never_in_debug_output() {
    let server = h264_server(
        Some(ServerAuth {
            user: "admin".into(),
            pass: "hunter2-secret".into(),
            digest: true,
        }),
        false,
        None,
    );
    let mut c = cfg(&server.url("live"), TransportMode::Tcp);
    c.credentials = Some(Credentials::new("admin", "hunter2-secret"));
    let dbg = format!("{c:?}");
    assert!(!dbg.contains("hunter2"), "{dbg}");
    let s = RtspSession::connect(&c).unwrap();
    collect(&s, 3, Duration::from_secs(5));
    drop(s);
    let seen = server.seen_requests.lock().unwrap().join("\n");
    assert!(seen.contains("digest username"), "{seen}");
    assert!(
        !seen.contains("hunter2"),
        "the password crossed the wire in clear"
    );
}

#[test]
fn a_camera_that_hangs_up_is_reported_as_ended() {
    let server = h264_server(None, false, Some(20));
    let s = RtspSession::connect(&cfg(&server.url("live"), TransportMode::Tcp)).unwrap();
    let t = Instant::now();
    let mut why = None;
    while why.is_none() && t.elapsed() < Duration::from_secs(10) {
        if let Some(Event::Ended(w)) = s.next(Duration::from_millis(100)) {
            why = Some(w);
        }
    }
    assert!(
        why.unwrap().contains("camera"),
        "a sentence a person can read"
    );
}

mod supervised {
    use super::*;
    use std::sync::{Arc, Mutex};
    use studio_io::camera_source::*;
    use studio_io::stream::Backoff;

    fn backoff() -> Backoff {
        Backoff {
            base: Duration::from_millis(100),
            max: Duration::from_millis(300),
        }
    }

    #[test]
    fn a_dropped_camera_is_reconnected_and_the_timeline_keeps_counting() {
        let server = h264_server(None, false, Some(25));
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let pts: Arc<Mutex<Vec<u64>>> = Arc::default();
        let (l2, p2) = (log.clone(), pts.clone());
        let src = CameraSource::start(
            cfg(&server.url("live"), TransportMode::Tcp),
            backoff(),
            move |e| match e {
                CameraEvent::State(s) => l2.lock().unwrap().push(format!("{s:?}")),
                CameraEvent::Picture { pts_ms, .. } => p2.lock().unwrap().push(pts_ms),
                _ => {}
            },
        );
        let t = Instant::now();
        // The server hangs up once; wait for pictures from the second connection too.
        while pts.lock().unwrap().len() < 60 {
            assert!(
                t.elapsed() < Duration::from_secs(15),
                "{:?} {:?}",
                log.lock().unwrap(),
                pts.lock().unwrap().len()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            server
                .connections
                .load(std::sync::atomic::Ordering::Relaxed)
                >= 2
        );
        let states = log.lock().unwrap().clone();
        assert!(
            states.iter().any(|s| s.contains("Reconnecting")),
            "{states:?}"
        );
        assert_eq!(states.last().map(String::as_str), Some("Live"));
        let p = pts.lock().unwrap().clone();
        assert!(
            p.windows(2).all(|w| w[1] > w[0]),
            "time never goes backwards across a reconnect: {p:?}"
        );
        let h = src.health(30.0);
        assert!(h.fps > 0.0 || h.level != Level::Good || h.kbps >= 0.0);
        drop(src);
    }

    #[test]
    fn wrong_credentials_stop_with_a_message_and_are_not_retried() {
        let server = h264_server(
            Some(ServerAuth {
                user: "admin".into(),
                pass: "right-pw-123".into(),
                digest: true,
            }),
            false,
            None,
        );
        let mut c = cfg(&server.url("live"), TransportMode::Tcp);
        c.credentials = Some(Credentials::new("admin", "wrong-pw-456"));
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let l2 = log.clone();
        let src = CameraSource::start(c, backoff(), move |e| {
            if let CameraEvent::State(s) = e {
                l2.lock().unwrap().push(format!("{s:?}"));
            }
        });
        let t = Instant::now();
        while !matches!(src.state(), CameraState::Failed(_)) {
            assert!(t.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(600));
        let CameraState::Failed(msg) = src.state() else {
            unreachable!()
        };
        assert!(msg.contains("user name or password"), "{msg}");
        let all = log.lock().unwrap().join("\n");
        assert!(
            !all.contains("wrong-pw-456") && !all.contains("right-pw-123"),
            "{all}"
        );
        assert_eq!(
            server
                .connections
                .load(std::sync::atomic::Ordering::Relaxed),
            1,
            "one attempt, no hammering"
        );
    }
}
