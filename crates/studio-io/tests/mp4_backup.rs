//! The fragmented MP4 backup: its boxes are walked and counted without any tools (runs
//! everywhere), and real x264 and AAC from the software encoder are written, truncated, and
//! decoded back by ffmpeg (skips without ffmpeg; the Linux runner sets STUDIO_REQUIRE_FFPROBE).
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use studio_io::encode::*;
use studio_io::mp4::{recover, Mp4Writer};
use studio_io::stream::{Packet, Recorder};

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

const SPS: [u8; 25] = [
    0x67, 0x42, 0xc0, 0x1f, 0xd9, 0x00, 0x50, 0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10,
    0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83, 0x24, 0x80,
];

/// (kind, start, end) of the top-level boxes.
fn boxes(d: &[u8]) -> Vec<(String, usize, usize)> {
    let mut out = vec![];
    let mut at = 0;
    while at + 8 <= d.len() {
        let len = u32::from_be_bytes(d[at..at + 4].try_into().unwrap()) as usize;
        assert!(len >= 8 && at + len <= d.len(), "box at {at} overruns");
        out.push((
            String::from_utf8_lossy(&d[at + 4..at + 8]).into_owned(),
            at,
            at + len,
        ));
        at += len;
    }
    assert_eq!(at, d.len(), "no stray bytes");
    out
}

fn find<'a>(d: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let mut i = 0;
    while i + 8 <= d.len() {
        if &d[i + 4..i + 8] == kind {
            let len = u32::from_be_bytes(d[i..i + 4].try_into().unwrap()) as usize;
            return Some(&d[i + 8..i + len]);
        }
        i += 1;
    }
    None
}

#[test]
fn boxes_are_well_formed_and_every_sample_is_where_the_table_says() {
    let out = Shared::default();
    {
        let mut w = Mp4Writer::new(out.clone());
        w.write(&Packet::VideoConfig {
            sps: SPS.to_vec(),
            pps: vec![0x68, 0xcb, 0x83, 0xcb, 0x20],
        })
        .unwrap();
        w.write(&Packet::AudioConfig {
            asc: vec![0x11, 0x90],
        })
        .unwrap();
        // 3 groups of pictures of 5 frames at 25 fps, with sound between
        for f in 0..15u32 {
            w.write(&Packet::Video {
                pts_ms: f * 40,
                key: f % 5 == 0,
                avcc: vec![0, 0, 0, 5, (f % 251) as u8, 1, 2, 3, 4],
            })
            .unwrap();
            w.write(&Packet::Audio {
                pts_ms: f * 40,
                aac: vec![f as u8; 20],
            })
            .unwrap();
        }
    } // dropped: the last fragment is written
    let d = out.0.lock().unwrap().clone();
    let top = boxes(&d);
    let kinds: Vec<&str> = top.iter().map(|b| b.0.as_str()).collect();
    assert_eq!(&kinds[..2], ["ftyp", "moov"], "{kinds:?}");
    assert_eq!(kinds.iter().filter(|k| **k == "moof").count(), 3);
    assert_eq!(kinds.iter().filter(|k| **k == "mdat").count(), 3);
    let moov = &d[top[1].1 + 8..top[1].2];
    assert!(find(moov, b"avcC").is_some() && find(moov, b"esds").is_some());
    // the size in the picture entry is the SPS's: 1280 x 720
    let avc1 = find(moov, b"avc1").unwrap();
    assert_eq!(u16::from_be_bytes([avc1[24], avc1[25]]), 1280);
    assert_eq!(u16::from_be_bytes([avc1[26], avc1[27]]), 720);
    // in each fragment, the first picture starts the mdat and the offsets stay inside it
    let mut pictures = 0;
    let mut sounds = 0;
    for pair in top[2..].chunks(2) {
        let moof = &d[pair[0].1 + 8..pair[0].2];
        let mdat_len = pair[1].2 - pair[1].1 - 8;
        let trun_count: Vec<u32> = moof
            .windows(4)
            .enumerate()
            .filter(|(_, w)| *w == b"trun")
            .map(|(i, _)| u32::from_be_bytes(moof[i + 8..i + 12].try_into().unwrap()))
            .collect();
        assert_eq!(
            trun_count,
            [5, 5],
            "five pictures and five sounds per fragment"
        );
        pictures += trun_count[0];
        sounds += trun_count[1];
        // first data offset points at the first byte after the mdat header
        let i = moof.windows(4).position(|w| w == b"trun").unwrap();
        let off = u32::from_be_bytes(moof[i + 12..i + 16].try_into().unwrap()) as usize;
        assert_eq!(off, (pair[0].2 - pair[0].1) + 8);
        assert!(mdat_len >= 5 * 9 + 5 * 20);
    }
    assert_eq!((pictures, sounds), (15, 15));
}

#[test]
fn a_picture_that_is_not_a_keyframe_cannot_start_the_file() {
    let out = Shared::default();
    let mut w = Mp4Writer::new(out.clone());
    w.write(&Packet::VideoConfig {
        sps: SPS.to_vec(),
        pps: vec![0x68, 0xcb, 0x83, 0xcb, 0x20],
    })
    .unwrap();
    w.write(&Packet::Video {
        pts_ms: 0,
        key: false,
        avcc: vec![0, 0, 0, 2, 1, 1],
    })
    .unwrap();
    drop(w);
    let top = boxes(&out.0.lock().unwrap());
    assert!(
        top.iter().all(|b| b.0 != "moof"),
        "no fragment from a lone P picture"
    );
}

#[test]
fn real_x264_and_aac_decode_back_even_when_the_file_is_cut_short() {
    if find_ffmpeg().is_none() {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_FFPROBE").is_none(),
            "ffmpeg is required here"
        );
        eprintln!("ffmpeg not installed; skipping");
        return;
    }
    let (mut enc, _) = start_best(
        EncoderSettings {
            video_kbps: 3000,
            ..EncoderSettings::default()
        },
        false,
    )
    .unwrap();
    let out = Shared::default();
    let mut w = Mp4Writer::new(out.clone());
    let mut phase = 0f64;
    let frames = 120u64; // four seconds
    let mut keys = 0;
    let mut packets: Vec<Packet> = vec![];
    for f in 0..frames {
        enc.push_video(
            &snapeye_core::camera::test_pattern(f),
            (f * 1000 / 30) as u32,
        )
        .unwrap();
        let tone: Vec<f32> = (0..1600)
            .flat_map(|_| {
                let s = (phase * std::f64::consts::TAU).sin() as f32 * 0.5;
                phase = (phase + 440.0 / 48000.0).fract();
                [s, s]
            })
            .collect();
        enc.push_audio(&tone).unwrap();
        packets.extend(enc.poll());
    }
    packets.extend(enc.finish());
    // The encoder's AAC settings may only show up after its first sound has come out (slower on
    // some machines), so the settings are written first, as the streaming supervisor does.
    packets.sort_by_key(|p| !matches!(p, Packet::VideoConfig { .. } | Packet::AudioConfig { .. }));
    for p in &packets {
        keys += usize::from(matches!(p, Packet::Video { key: true, .. }));
        w.write(p).unwrap();
    }
    drop(w);
    assert!(keys >= 2, "{keys} keyframes");
    let mp4 = out.0.lock().unwrap().clone();
    let dir = std::env::temp_dir().join(format!("studio-io-mp4-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("backup.mp4");
    std::fs::write(&path, &mp4).unwrap();

    // ffprobe reads it as a normal MP4: H.264 1280x720 and AAC 48 kHz stereo, all the pictures.
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-show_entries",
            "stream=codec_name,width,height,sample_rate,channels,nb_read_frames",
            "-of",
            "default=nw=1",
        ])
        .arg(&path)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&probe.stdout).into_owned();
    assert!(
        text.contains("codec_name=h264") && text.contains("codec_name=aac"),
        "{text}"
    );
    assert!(
        text.contains("width=1280") && text.contains("height=720"),
        "{text}"
    );
    assert!(
        text.contains("sample_rate=48000") && text.contains("channels=2"),
        "{text}"
    );
    let n: usize = text
        .lines()
        .filter_map(|l| l.strip_prefix("nb_read_frames="))
        .filter_map(|v| v.parse().ok())
        .max()
        .unwrap();
    assert!(n >= frames as usize - 2, "{n} pictures decoded of {frames}");

    // pictures and sound: colour bars, and a 440 Hz tone
    let decode = |args: &[&str]| {
        Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&path)
            .args(args)
            .stderr(Stdio::null())
            .output()
            .unwrap()
            .stdout
    };
    let raw = decode(&["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    assert_eq!(raw.len(), 1280 * 720 * 3);
    for bar in 0..7usize {
        let x = bar * 1280 / 7 + 80;
        let want = snapeye_core::camera::pattern_bar(bar);
        let i = (200 * 1280 + x) * 3;
        assert!(
            (0..3).all(|c| (i32::from(raw[i + c]) - i32::from(want[c])).abs() < 40),
            "bar {bar}"
        );
    }
    let pcm = decode(&["-vn", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]);
    let samples: Vec<f32> = pcm
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    assert!(samples.len() > 96000, "{} samples", samples.len());
    let mid = &samples[24000..72000];
    let crossings = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    assert!((crossings as i32 - 440).abs() <= 6, "{crossings}");

    // a power cut: chop the file in the middle of the last fragment; everything before plays
    let cut = path.with_file_name("cut.mp4");
    let top = boxes(&mp4);
    let last_moof = top.iter().rev().find(|b| b.0 == "moof").unwrap().1;
    let mut f = std::fs::File::create(&cut).unwrap();
    let torn = &mp4[..last_moof + 100];
    assert_eq!(
        recover(torn),
        &mp4[..last_moof],
        "cut back to the last whole fragment"
    );
    f.write_all(recover(torn)).unwrap();
    drop(f);
    let r = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&cut)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    let kept = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-select_streams",
            "v",
            "-show_entries",
            "stream=nb_read_frames",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(&cut)
        .output()
        .unwrap();
    let kept: usize = String::from_utf8_lossy(&kept.stdout)
        .trim()
        .parse()
        .unwrap_or(0);
    assert!(
        kept >= 60 && kept < frames as usize,
        "{kept} pictures survive; {}",
        String::from_utf8_lossy(&r.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
