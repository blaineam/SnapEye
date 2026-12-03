//! Real encoded video (ffmpeg's x264, x265 and MJPEG encoders) served by the test camera and
//! received by the client: what arrives must decode to the very same pictures as what was sent.
//! Skips without ffmpeg (set STUDIO_REQUIRE_FFPROBE=1 to make that a failure).
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use studio_io::avc::split_annexb;
use studio_io::rtsp::*;
use studio_io::rtsp_server::*;

fn ffmpeg(args: &[&str]) -> Option<Vec<u8>> {
    let o = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=30",
            "-frames:v",
            "45",
            "-pix_fmt",
            "yuv420p",
        ])
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (o.status.success() && !o.stdout.is_empty()).then_some(o.stdout)
}

fn skip(what: &str) -> bool {
    eprintln!("{what} not available; skipping");
    assert!(
        std::env::var_os("STUDIO_REQUIRE_FFPROBE").is_none(),
        "{what} is required here"
    );
    true
}

/// Decode the first picture of an Annex B stream to raw RGB.
fn decode_first(fmt: &str, stream: &[u8]) -> Vec<u8> {
    let mut c = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            fmt,
            "-i",
            "-",
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = c.stdin.take().unwrap();
    let data = stream.to_vec();
    let w = std::thread::spawn(move || {
        let _ = stdin.write_all(&data);
    });
    let out = c.wait_with_output().unwrap().stdout;
    let _ = w.join();
    out
}

fn split_by_nal_type(
    stream: &[u8],
    is_aud: impl Fn(&[u8]) -> bool,
    is_key: impl Fn(&[u8]) -> bool,
) -> Vec<(Vec<u8>, bool)> {
    let mut aus: Vec<(Vec<u8>, bool)> = vec![];
    for n in split_annexb(stream) {
        if is_aud(n) {
            aus.push((vec![], false));
        }
        if let Some(a) = aus.last_mut() {
            a.0.extend_from_slice(&[0, 0, 0, 1]);
            a.0.extend_from_slice(n);
            a.1 |= is_key(n);
        }
    }
    aus
}

fn receive(
    server: &RtspTestServer,
    mode: TransportMode,
    n: usize,
) -> (RtspSession, Vec<(u32, studio_io::rtp::AccessUnit)>) {
    let mut c = RtspConfig::from_url(&server.url("cam")).unwrap();
    c.transport = mode;
    let s = RtspSession::connect(&c).unwrap();
    let t = Instant::now();
    let mut v = vec![];
    while v.len() < n && t.elapsed() < Duration::from_secs(15) {
        if let Some(Event::Video { pts_ms, unit }) = s.next(Duration::from_millis(100)) {
            v.push((pts_ms, unit));
        }
    }
    (s, v)
}

#[test]
fn h264_from_x264_arrives_intact() {
    let Some(clip) = ffmpeg(&[
        "-c:v",
        "libx264",
        "-profile:v",
        "baseline",
        "-x264opts",
        "aud=1:keyint=15",
        "-f",
        "h264",
        "-",
    ]) else {
        assert!(skip("ffmpeg with x264"));
        return;
    };
    let aus = split_by_nal_type(&clip, |n| n[0] & 0x1f == 9, |n| n[0] & 0x1f == 5);
    assert_eq!(aus.len(), 45);
    let (sps, pps) = studio_io::avc::find_sps_pps(&clip).unwrap();
    let server = RtspTestServer::start(ServerConfig {
        source: Source::H264 {
            sps,
            pps,
            aus: aus.clone(),
        },
        fps: 30,
        auth: None,
        drop_after: None,
        refuse_tcp: false,
    })
    .unwrap();
    let (s, got) = receive(&server, TransportMode::Tcp, 45);
    assert_eq!(got.len(), 45);
    assert_eq!(s.tracks[0].resolution, Some((320, 240)));
    assert_eq!(
        got.iter().filter(|g| g.1.key).count(),
        3,
        "keyframes at 0, 15, 30"
    );
    let sent_first: Vec<u8> = aus.iter().take(15).flat_map(|a| a.0.clone()).collect();
    let got_first: Vec<u8> = got.iter().take(15).flat_map(|g| g.1.data.clone()).collect();
    let (a, b) = (
        decode_first("h264", &sent_first),
        decode_first("h264", &got_first),
    );
    assert_eq!(a.len(), 320 * 240 * 3);
    assert_eq!(a, b, "the received picture decodes to exactly the sent one");
}

#[test]
fn h265_from_x265_arrives_intact() {
    let Some(clip) = ffmpeg(&[
        "-c:v",
        "libx265",
        "-x265-params",
        "aud=1:keyint=15:log-level=error",
        "-f",
        "hevc",
        "-",
    ]) else {
        assert!(skip("ffmpeg with x265"));
        return;
    };
    let ty = |n: &[u8]| (n[0] >> 1) & 0x3f;
    let aus = split_by_nal_type(&clip, |n| ty(n) == 35, |n| (16..=21).contains(&ty(n)));
    assert_eq!(aus.len(), 45);
    let all = split_annexb(&clip);
    let find = |t: u8| all.iter().find(|n| ty(n) == t).unwrap().to_vec();
    let server = RtspTestServer::start(ServerConfig {
        source: Source::H265 {
            vps: find(32),
            sps: find(33),
            pps: find(34),
            aus: aus.clone(),
        },
        fps: 30,
        auth: None,
        drop_after: None,
        refuse_tcp: false,
    })
    .unwrap();
    let (s, got) = receive(&server, TransportMode::Tcp, 45);
    assert_eq!(got.len(), 45);
    assert_eq!(s.tracks[0].codec, Codec::H265);
    assert_eq!(
        s.tracks[0].resolution,
        Some((320, 240)),
        "from the SDP's SPS"
    );
    let sent: Vec<u8> = aus.iter().take(15).flat_map(|a| a.0.clone()).collect();
    let recv: Vec<u8> = got.iter().take(15).flat_map(|g| g.1.data.clone()).collect();
    let (a, b) = (decode_first("hevc", &sent), decode_first("hevc", &recv));
    assert_eq!(a.len(), 320 * 240 * 3);
    assert_eq!(a, b);
}

#[test]
fn mjpeg_arrives_as_jpegs_that_decode_to_the_same_pictures() {
    let Some(clip) = ffmpeg(&[
        "-c:v",
        "mjpeg",
        "-huffman",
        "default",
        "-pix_fmt",
        "yuvj420p",
        "-f",
        "image2pipe",
        "-",
    ]) else {
        assert!(skip("ffmpeg with mjpeg"));
        return;
    };
    // Split the concatenated JPEGs at start-of-image markers.
    let starts: Vec<usize> = (0..clip.len() - 2)
        .filter(|&i| clip[i] == 0xff && clip[i + 1] == 0xd8 && clip[i + 2] == 0xff)
        .collect();
    let frames: Vec<Vec<u8>> = starts
        .iter()
        .enumerate()
        .map(|(k, &s)| clip[s..starts.get(k + 1).copied().unwrap_or(clip.len())].to_vec())
        .collect();
    assert_eq!(frames.len(), 45);
    let server = RtspTestServer::start(ServerConfig {
        source: Source::Mjpeg {
            frames: frames.clone(),
        },
        fps: 30,
        auth: None,
        drop_after: None,
        refuse_tcp: false,
    })
    .unwrap();
    let (s, got) = receive(&server, TransportMode::Tcp, 45);
    assert_eq!(got.len(), 45);
    assert_eq!(s.tracks[0].codec, Codec::Mjpeg);
    assert_eq!(s.stats().resolution, Some((320, 240)));
    let dec = |j: &[u8]| {
        image::load_from_memory_with_format(j, image::ImageFormat::Jpeg)
            .unwrap()
            .to_rgb8()
    };
    for k in [0usize, 20, 44] {
        assert_eq!(dec(&frames[k]), dec(&got[k].1.data), "picture {k}");
    }
}
