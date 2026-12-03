//! Cross-check of our transport stream against an independent reader, when ffprobe is installed
//! (it skips quietly otherwise; set STUDIO_REQUIRE_FFPROBE=1 to make a missing ffprobe a failure).
use std::process::Command;
use studio_io::ts::TsMuxer;

#[test]
fn ffprobe_reads_our_stream_as_h264_720p_and_aac_48k_stereo() {
    if Command::new("ffprobe").arg("-version").output().is_err() {
        assert!(
            std::env::var("STUDIO_REQUIRE_FFPROBE").is_err(),
            "ffprobe is required but missing"
        );
        eprintln!("ffprobe not installed; skipping");
        return;
    }
    // A real encoded clip (ffmpeg's x264) so the pictures are decodable, not just well-framed.
    let clip = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=1280x720:rate=30",
            "-frames:v",
            "30",
            "-pix_fmt",
            "yuv420p",
        ])
        .args([
            "-c:v",
            "libx264",
            "-profile:v",
            "baseline",
            "-x264opts",
            "aud=1:keyint=30",
            "-f",
            "h264",
            "-",
        ])
        .output();
    let Ok(clip) =
        clip.map(|o| o.stdout)
            .map_err(|_| ())
            .and_then(|b| if b.is_empty() { Err(()) } else { Ok(b) })
    else {
        assert!(
            std::env::var("STUDIO_REQUIRE_FFPROBE").is_err(),
            "ffmpeg with x264 is required"
        );
        eprintln!("ffmpeg/x264 not available; skipping");
        return;
    };
    let nals = studio_io::avc::split_annexb(&clip);
    let (sps, pps) = studio_io::avc::find_sps_pps(&clip).unwrap();
    assert_eq!(studio_io::avc::sps_resolution(&sps), Some((1280, 720)));
    // Group NAL units into access units at each delimiter.
    let mut aus: Vec<Vec<u8>> = vec![];
    for n in nals {
        if n[0] & 0x1f == 9 {
            aus.push(vec![]);
        }
        if let Some(au) = aus.last_mut() {
            au.extend_from_slice(&[0, 0, 0, 1]);
            au.extend_from_slice(n);
        }
    }
    assert_eq!(aus.len(), 30);
    let adts = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-ac",
            "2",
            "-c:a",
            "aac",
            "-f",
            "adts",
            "-",
        ])
        .output()
        .unwrap()
        .stdout;
    // Raw AAC frames: strip each 7-byte ADTS header (frame length is in bits 30..43).
    let mut frames: Vec<Vec<u8>> = vec![];
    let mut pos = 0;
    while pos + 7 <= adts.len() && adts[pos] == 0xff {
        let len = (((adts[pos + 3] & 3) as usize) << 11)
            | ((adts[pos + 4] as usize) << 3)
            | (adts[pos + 5] as usize >> 5);
        frames.push(adts[pos + 7..pos + len].to_vec());
        pos += len;
    }
    assert!(frames.len() > 30, "{} audio frames", frames.len());
    let mut m = TsMuxer::new(&sps, &pps, &[0x11, 0x90]).unwrap();
    let mut ts = vec![];
    for (i, au) in aus.iter().enumerate() {
        let (avcc, key) = studio_io::avc::annexb_to_avcc(au);
        let pts = (i as u32) * 1000 / 30;
        ts.extend(m.write_video(pts, key, &avcc));
        for k in 0..2 {
            let a = i * 2 + k;
            ts.extend(m.write_audio(a as u32 * 1024 * 1000 / 48000, &frames[a]));
        }
    }
    let path = std::env::temp_dir().join(format!("studio-io-{}.ts", std::process::id()));
    std::fs::write(&path, &ts).unwrap();
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,width,height,sample_rate,channels,codec_type",
            "-of",
            "json",
        ])
        .arg(&path)
        .output()
        .unwrap();
    if std::env::var_os("STUDIO_KEEP_TS").is_some() {
        let _ = std::fs::copy(&path, "/tmp/ours.ts");
    }
    let _ = std::fs::remove_file(&path);
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video")
        .expect("a video stream");
    assert_eq!(video["codec_name"], "h264");
    assert_eq!(
        (video["width"].as_u64(), video["height"].as_u64()),
        (Some(1280), Some(720))
    );
    let audio = streams
        .iter()
        .find(|s| s["codec_type"] == "audio")
        .expect("an audio stream");
    assert_eq!(audio["codec_name"], "aac");
    assert_eq!(
        (audio["sample_rate"].as_str(), audio["channels"].as_u64()),
        (Some("48000"), Some(2))
    );
}
