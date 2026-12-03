//! A phone as a Studio source, end to end over a real WebRTC link on loopback: real x264 pictures
//! (colour bars) and real Opus (a 440 Hz tone) from ffmpeg are sent by a stand-in phone; the
//! source is added to a recording sink, pictures and sound arrive decoded, the link drops and the
//! source is shown as lost and then removed, and a reconnect brings it back. Skips without ffmpeg
//! (the Linux runner installs it and sets STUDIO_REQUIRE_FFPROBE=1).
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_io::encode::find_ffmpeg;
use studio_io::phone_source::*;
use studio_io::rtcio::PhoneSender;

#[derive(Default)]
struct Log {
    adds: Vec<(String, String)>,
    removes: Vec<String>,
    frames: Vec<(u32, u32, Vec<u8>)>,
    audio: Vec<f32>,
    states: Vec<SourceState>,
}
#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Log>>);
impl SourceSink for Sink {
    fn source_add(&self, id: &str, name: &str) -> Result<(), String> {
        self.0.lock().unwrap().adds.push((id.into(), name.into()));
        Ok(())
    }
    fn source_remove(&self, id: &str) {
        self.0.lock().unwrap().removes.push(id.into());
    }
    fn frame(&self, _: &str, w: u32, h: u32, bgra: &[u8]) {
        let mut l = self.0.lock().unwrap();
        if l.frames.len() < 400 {
            l.frames.push((w, h, bgra.to_vec()));
        }
    }
    fn audio(&self, _: &str, s: &[f32]) {
        self.0.lock().unwrap().audio.extend_from_slice(s);
    }
    fn state(&self, _: &str, s: &SourceState) {
        self.0.lock().unwrap().states.push(s.clone());
    }
}

fn wait(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(secs), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Access units (split at the access-unit delimiters x264 writes) of 3 s of colour bars.
fn video_units() -> Vec<Vec<u8>> {
    let out = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "smptebars=size=640x360:rate=30",
            "-t",
            "3",
            "-c:v",
            "libx264",
            "-bf",
            "0",
            "-g",
            "30",
            "-pix_fmt",
            "yuv420p",
            "-x264-params",
            "aud=1:repeat-headers=1",
            "-f",
            "h264",
            "-",
        ])
        .output()
        .unwrap()
        .stdout;
    let mut starts = vec![];
    let mut i = 0;
    while i + 5 < out.len() {
        if out[i..i + 4] == [0, 0, 0, 1] && out[i + 4] & 0x1f == 9 {
            starts.push(i);
            i += 4;
        } else {
            i += 1;
        }
    }
    starts.push(out.len());
    starts
        .windows(2)
        .map(|w| out[w[0]..w[1]].to_vec())
        .collect()
}

/// Opus packets of a 440 Hz tone, read back out of an Ogg file.
fn opus_packets() -> Vec<Vec<u8>> {
    let ogg = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000",
            "-t",
            "3",
            "-ac",
            "2",
            "-c:a",
            "libopus",
            "-b:a",
            "64k",
            "-frame_duration",
            "20",
            "-f",
            "ogg",
            "-",
        ])
        .output()
        .unwrap()
        .stdout;
    let (mut packets, mut cur, mut at) = (vec![], vec![], 0);
    while at + 27 <= ogg.len() {
        let n = ogg[at + 26] as usize;
        let segs = &ogg[at + 27..at + 27 + n];
        let mut p = at + 27 + n;
        for &s in segs {
            cur.extend_from_slice(&ogg[p..p + s as usize]);
            p += s as usize;
            if s < 255 {
                packets.push(std::mem::take(&mut cur));
            }
        }
        at = p;
    }
    packets.into_iter().skip(2).collect() // the two header packets
}

fn send(phone: &mut PhoneSender, video: &[Vec<u8>], audio: &[Vec<u8>], from: usize, count: usize) {
    for i in from..from + count {
        phone
            .send_video(&video[i % video.len()], Duration::from_millis(33))
            .unwrap();
        for k in 0..2 {
            if let Some(a) = audio.get((i * 3 / 2 + k) % audio.len().max(1)) {
                let _ = phone.send_audio(a, Duration::from_millis(20));
            }
        }
        std::thread::sleep(Duration::from_millis(33));
    }
}

#[test]
fn a_phone_becomes_a_source_with_picture_and_sound_and_comes_back_after_a_drop() {
    if find_ffmpeg().is_none() {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_FFPROBE").is_none(),
            "ffmpeg is required here"
        );
        eprintln!("ffmpeg not installed; skipping");
        return;
    }
    if !studio_video::h264live::H264Decoder::available() {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_DECODER").is_none(),
            "an H.264 decoder is required here"
        );
        eprintln!("no system H.264 decoder; skipping");
        return;
    }
    let (video, audio) = (video_units(), opus_packets());
    assert!(
        video.len() >= 80 && audio.len() >= 100,
        "{} {}",
        video.len(),
        audio.len()
    );

    let sink = Sink::default();
    let opts = Options {
        udp: "127.0.0.1:0".into(),
        lost_after: Duration::from_millis(1200),
        remove_after: Some(Duration::from_millis(2000)),
    };
    let (src, offer) =
        PhoneSource::start(Arc::new(sink.clone()), "ann", "Ann's phone", opts).unwrap();
    assert_eq!(
        sink.0.lock().unwrap().adds,
        [("ann".into(), "Ann's phone".into())]
    );
    assert_eq!(src.state(), SourceState::Waiting);

    let (mut phone, answer) = PhoneSender::answer("127.0.0.1:0", &offer).unwrap();
    src.accept_answer(&answer).unwrap();
    assert!(phone.wait_connected(Duration::from_secs(15)));
    send(&mut phone, &video, &audio, 0, 60);
    wait("pictures", 15, || src.counts().0 >= 20);
    assert_eq!(src.state(), SourceState::Live);
    {
        let l = sink.0.lock().unwrap();
        let (w, h, px) = &l.frames[l.frames.len() / 2];
        assert_eq!((*w, *h), (640, 360));
        // SMPTE bars: the left bar is light grey, the top row has seven bars of different colours
        let at = |x: usize, y: usize| {
            let i = (y * 640 + x) * 4;
            [px[i + 2], px[i + 1], px[i]]
        };
        let (a, b) = (at(45, 100), at(590, 100));
        assert!(a.iter().all(|&c| c > 150), "left bar is light: {a:?}");
        assert!(b[2] > 120 && b[0] < 90, "right bar is blue: {b:?}");
    }
    wait("sound", 10, || sink.0.lock().unwrap().audio.len() > 48_000);
    {
        let l = sink.0.lock().unwrap();
        let mid: Vec<f32> = l
            .audio
            .iter()
            .step_by(2)
            .copied()
            .skip(10_000)
            .take(24_000)
            .collect();
        let peak = mid.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.05, "the meter would move: peak {peak}");
        let cycles = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!(
            (cycles as i32 - 220).abs() <= 12,
            "{cycles} cycles in half a second, wanted 220"
        );
    }

    // The phone goes away: lost, then removed from the show.
    phone.close();
    wait("lost", 15, || {
        sink.0.lock().unwrap().states.contains(&SourceState::Lost)
    });
    wait("removed", 15, || sink.0.lock().unwrap().removes == ["ann"]);
    assert_eq!(src.state(), SourceState::Removed);

    // Reconnect: a new offer, the source is added again and goes live with new pictures.
    let before = src.counts().0;
    let offer2 = src.reconnect().unwrap();
    assert_eq!(sink.0.lock().unwrap().adds.len(), 2, "added back");
    let (mut phone2, answer2) = PhoneSender::answer("127.0.0.1:0", &offer2).unwrap();
    src.accept_answer(&answer2).unwrap();
    assert!(phone2.wait_connected(Duration::from_secs(15)));
    send(&mut phone2, &video, &audio, 0, 45);
    wait("pictures again", 15, || src.counts().0 >= before + 15);
    assert_eq!(src.state(), SourceState::Live);
    phone2.close();
    src.stop();
    assert_eq!(src.state(), SourceState::Removed);
}
