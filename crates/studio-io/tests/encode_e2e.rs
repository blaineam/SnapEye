//! Capture to RTMP, end to end: the test-pattern camera and a tone go through the software
//! encoder and the streaming supervisor to the local RTMP server, and what arrived is decoded
//! again and compared with what was sent. Skips when ffmpeg is not installed (the Linux CI
//! runner installs it and sets STUDIO_REQUIRE_FFPROBE=1).
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_io::encode::*;
use studio_io::flv::{summarize, FlvWriter};
use studio_io::rtmp::{RtmpPublisher, RtmpUrl, StreamInfo};
use studio_io::rtmp_server::RtmpTestServer;
use studio_io::stream::*;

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

#[test]
fn the_test_pattern_and_a_tone_reach_the_server_and_decode_back() {
    if find_ffmpeg().is_none() {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_FFPROBE").is_none(),
            "ffmpeg is required here"
        );
        eprintln!("ffmpeg not installed; skipping");
        return;
    }
    let settings = EncoderSettings {
        video_kbps: 3000,
        ..EncoderSettings::default()
    };
    let (mut enc, selection) = start_best(settings, true).unwrap();
    assert!(
        selection.label().contains("software"),
        "{}",
        selection.label()
    );

    let server = RtmpTestServer::start().unwrap();
    let url = RtmpUrl::new(&server.url("live2"), "e2e-key").unwrap();
    let backup = Shared::default();
    let mut streamer = Streamer::start(
        Box::new(move || RtmpPublisher::connect(&url, Duration::from_secs(3))),
        StreamInfo {
            width: 1280,
            height: 720,
            fps: 30.0,
            video_kbps: 3000,
            sample_rate: 48000,
            channels: 2,
            audio_kbps: 128,
        },
        Backoff {
            base: Duration::from_millis(100),
            max: Duration::from_millis(300),
        },
        Box::new(FlvWriter::new(backup.clone()).unwrap()),
        4096,
    );

    // Three seconds of program: the pattern at 30 fps and a 440 Hz tone at 48 kHz stereo.
    let frames = 90u64;
    let mut phase = 0f64;
    for f in 0..frames {
        let px = snapeye_core::camera::test_pattern(f);
        enc.push_video(&px, (f * 1000 / 30) as u32).unwrap();
        let tone: Vec<f32> = (0..1600)
            .flat_map(|_| {
                let s = (phase * std::f64::consts::TAU).sin() as f32 * 0.5;
                phase = (phase + 440.0 / 48000.0).fract();
                [s, s]
            })
            .collect();
        enc.push_audio(&tone).unwrap();
        for p in enc.poll() {
            streamer.push(p);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for p in enc.finish() {
        streamer.push(p);
    }
    let t = Instant::now();
    while server
        .sessions()
        .first()
        .is_none_or(|s| s.video.len() < frames as usize - 2)
    {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "the server got {:?} frames",
            server.sessions().first().map(|s| s.video.len())
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    streamer.stop();
    std::thread::sleep(Duration::from_millis(300));

    let got = server.sessions()[0].clone();
    assert_eq!(got.key, "e2e-key");
    assert_eq!(got.resolution(), Some((1280, 720)));
    let fps = got.fps().unwrap();
    assert!((fps - 30.0).abs() < 1.5, "fps {fps}");
    assert_eq!(got.audio_format(), Some((48000, 2)));
    assert!(got.video[0].1, "starts on a keyframe");
    assert!(got.audio.len() >= 100, "{} audio frames", got.audio.len());

    // The backup decodes too: the first picture has the test pattern's colour bars, and the
    // sound is a 440 Hz tone.
    let flv = backup.0.lock().unwrap().clone();
    let decode_here = find_ffmpeg().is_some();
    let s = summarize(&flv).unwrap();
    assert!(s.video_frames >= frames as usize - 2 && s.has_video_config && s.has_audio_config);
    if !decode_here {
        eprintln!("ffmpeg not installed: the decode-back checks are skipped");
        return;
    }
    let path = std::env::temp_dir().join(format!("studio-io-e2e-{}.flv", std::process::id()));
    std::fs::write(&path, &flv).unwrap();
    let raw = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .stderr(Stdio::null())
        .output()
        .unwrap()
        .stdout;
    assert_eq!(
        raw.len(),
        1280 * 720 * 3,
        "ffmpeg decoded the first picture"
    );
    let close = |x: usize, y: usize, want: [u8; 3]| {
        let i = (y * 1280 + x) * 3;
        let got = [raw[i], raw[i + 1], raw[i + 2]];
        got.iter()
            .zip(want)
            .all(|(g, w)| (i32::from(*g) - i32::from(w)).abs() < 40)
    };
    for bar in 0..7usize {
        let x = bar * 1280 / 7 + 80;
        let want = snapeye_core::camera::pattern_bar(bar);
        assert!(close(x, 200, want), "bar {bar} at x={x} is not {want:?}");
    }
    let pcm = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"])
        .stderr(Stdio::null())
        .output()
        .unwrap()
        .stdout;
    let samples: Vec<f32> = pcm
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    assert!(samples.len() > 48000, "{} samples", samples.len());
    let mid = &samples[24000..24000 + 48000];
    let crossings = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    assert!(
        (crossings as i32 - 440).abs() <= 6,
        "{crossings} cycles per second, wanted 440"
    );
    let _ = std::fs::remove_file(&path);
}
