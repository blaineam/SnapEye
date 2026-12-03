//! Checks a recorded MP4 by decoding it with Media Foundation.
//!
//!   probe FILE [--fps N] [--seconds S] [--size WxH] [--motion]
//!             [--overlay X,Y,W,H] [--block-motion] [--length S]
//!             [--audio-streams N] [--tone HZ [--tone-stream K]] [--silent-stream K] [--sync]
//!
//! Verifies the file opens, the picture is the expected size, the number of frames and their
//! timestamps match the frame rate and length, and (with --motion) that the white bar drawn by
//! `testgame --animate` moves steadily left to right through the video. Audio options check
//! the number of audio tracks, that each runs as long as the video, that a given tone is present
//! in a track, that a track is silent, and (--sync, with `testgame --flash-at`) that the sound
//! begins when the screen flashes.

#[cfg(not(windows))]
fn main() {
    eprintln!("probe only works on Windows");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    std::process::exit(win::run());
}

#[cfg(windows)]
mod win {
    use windows::{
        core::PCWSTR,
        Win32::{
            Media::MediaFoundation::{
                IMFMediaType, MFAudioFormat_Float, MFCreateAttributes, MFCreateMediaType,
                MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video, MFShutdown,
                MFStartup, MFVideoFormat_RGB32, MFSTARTUP_FULL, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
                MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE,
                MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READERF_ENDOFSTREAM,
                MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_VERSION,
            },
            System::Com::{CoInitializeEx, COINIT_MULTITHREADED},
        },
    };

    const FIRST_VIDEO: u32 = 0xFFFF_FFFC;

    fn arg(name: &str) -> Option<String> {
        let a: Vec<String> = std::env::args().collect();
        a.iter()
            .position(|x| x == name)
            .and_then(|i| a.get(i + 1).cloned())
    }

    struct Report {
        failed: u32,
    }
    impl Report {
        fn check(&mut self, ok: bool, good: String, bad: String) {
            if ok {
                println!("ok    {good}");
            } else {
                println!("FAIL  {bad}");
                self.failed += 1;
            }
        }
    }

    pub fn run() -> i32 {
        let Some(file) = std::env::args().nth(1) else {
            eprintln!("usage: probe FILE [--fps N] [--seconds S] [--size WxH] [--motion]");
            return 2;
        };
        let want_fps: Option<f64> = arg("--fps").and_then(|s| s.parse().ok());
        let want_secs: Option<f64> = arg("--seconds").and_then(|s| s.parse().ok());
        let want_size = arg("--size").and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
        });
        let motion = std::env::args().any(|a| a == "--motion");
        let mut r = Report { failed: 0 };

        if !std::path::Path::new(&file).exists() {
            println!("FAIL  {file} does not exist");
            return 1;
        }
        println!(
            "file: {file} ({} bytes)",
            std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0)
        );

        // SAFETY: COM and Media Foundation calls on this thread; MFShutdown at the end.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
                println!("FAIL  Media Foundation did not start");
                return 1;
            }
            let code = probe(&file, want_fps, want_secs, want_size, motion, &mut r);
            let _ = MFShutdown();
            code
        }
    }

    unsafe fn probe(
        file: &str,
        want_fps: Option<f64>,
        want_secs: Option<f64>,
        want_size: Option<(u32, u32)>,
        motion: bool,
        r: &mut Report,
    ) -> i32 {
        let wide: Vec<u16> = file.encode_utf16().chain(Some(0)).collect();
        let mut attrs = None;
        let _ = unsafe { MFCreateAttributes(&mut attrs, 1) };
        if let Some(a) = &attrs {
            let _ = unsafe { a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) };
        }
        let reader =
            match unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), attrs.as_ref()) } {
                Ok(r) => r,
                Err(e) => {
                    println!("FAIL  the video could not be opened: {e}");
                    return 1;
                }
            };
        let mt: IMFMediaType = unsafe { MFCreateMediaType() }.expect("media type");
        let _ = unsafe { mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video) };
        let _ = unsafe { mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32) };
        if let Err(e) = unsafe { reader.SetCurrentMediaType(FIRST_VIDEO, None, &mt) } {
            println!("FAIL  no decodable video stream: {e}");
            return 1;
        }
        let cur = unsafe { reader.GetCurrentMediaType(FIRST_VIDEO) }.expect("current type");
        let packed = unsafe { cur.GetUINT64(&MF_MT_FRAME_SIZE) }.unwrap_or(0);
        let (w, h) = ((packed >> 32) as u32, packed as u32);
        let raw_stride = unsafe { cur.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.unwrap_or(w * 4) as i32;
        let stride = raw_stride.unsigned_abs() as usize;
        // A negative stride means the first row in memory is the bottom of the picture.
        let bottom_up = raw_stride < 0;
        println!("video: {w}x{h}, row pitch {stride}");
        if let Some((ew, eh)) = want_size {
            r.check(
                (w, h) == (ew, eh),
                format!("size is {ew}x{eh}"),
                format!("size is {w}x{h}, wanted {ew}x{eh}"),
            );
        }

        let (mut stamps, mut bars) = (Vec::<i64>::new(), Vec::<f64>::new());
        let mut means = Vec::<f64>::new();
        let mut bar_samples: Vec<[[u8; 3]; 7]> = Vec::new();
        let overlay: Option<(u32, u32, u32, u32)> = arg("--overlay").and_then(|s| {
            let v: Vec<u32> = s.split(',').filter_map(|p| p.trim().parse().ok()).collect();
            (v.len() == 4).then(|| (v[0], v[1], v[2], v[3]))
        });
        let block_motion = std::env::args().any(|a| a == "--block-motion");
        let mut distinct = std::collections::HashSet::<u64>::new();
        loop {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample = None;
            if unsafe {
                reader.ReadSample(
                    FIRST_VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
            }
            .is_err()
            {
                break;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let Ok(buf) = (unsafe { sample.ConvertToContiguousBuffer() }) else {
                continue;
            };
            let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
            if unsafe { buf.Lock(&mut ptr, None, Some(&mut len)) }.is_err() {
                continue;
            }
            let data = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            stamps.push(ts);
            // A cheap fingerprint of the picture, to tell moving video from a frozen one.
            let mut hash = 1469598103934665603u64;
            for px in data.iter().step_by(4099) {
                hash = (hash ^ u64::from(*px)).wrapping_mul(1099511628211);
            }
            distinct.insert(hash);
            let sampled: Vec<u8> = data.iter().step_by(4099).copied().collect();
            means.push(
                sampled.iter().map(|b| f64::from(*b)).sum::<f64>() / sampled.len().max(1) as f64,
            );
            // Row `y` of the picture, whichever way up the decoder stored it.
            let row_at = |y: usize| -> &[u8] {
                let by = if bottom_up { h as usize - 1 - y } else { y };
                &data[(by * stride).min(data.len())..((by + 1) * stride).min(data.len())]
            };
            if motion || block_motion {
                // The white bar (or, for the webcam file, the white block in its bottom rows):
                // where is its centre this frame?
                let (y0, y1) = if block_motion {
                    (h as usize * 3 / 4, h as usize * 19 / 20)
                } else {
                    (0, h as usize)
                };
                let (mut sum, mut n) = (0u64, 0u64);
                for y in (y0..y1).step_by(4) {
                    for (x, px) in row_at(y)
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .take(w as usize)
                        .enumerate()
                    {
                        if px[0] > 200 && px[1] > 200 && px[2] > 200 {
                            sum += x as u64;
                            n += 1;
                        }
                    }
                }
                bars.push(if n > 0 { sum as f64 / n as f64 } else { -1.0 });
            }
            if let Some((ox, oy, ow, oh)) = overlay {
                // The middle of each of the seven test-pattern bars, a third of the way down the overlay.
                let y = (oy + oh * 35 / 100) as usize;
                let mut got = [[0u8; 3]; 7];
                let row = row_at(y);
                for (i, g) in got.iter_mut().enumerate() {
                    let x = (ox + (ow * (2 * i as u32 + 1)) / 14) as usize;
                    if let Some(px) = row.get(x * 4..x * 4 + 4) {
                        *g = [px[2], px[1], px[0]];
                    }
                }
                bar_samples.push(got);
            }
            let _ = unsafe { buf.Unlock() };
        }

        let n = stamps.len();
        println!("decoded {n} frames");
        r.check(
            n >= 2,
            "the file holds video".into(),
            "no frames could be decoded".into(),
        );
        if n >= 2 {
            let span = (stamps[n - 1] - stamps[0]) as f64 / 1e7;
            let deltas: Vec<f64> = stamps
                .windows(2)
                .map(|p| (p[1] - p[0]) as f64 / 1e7)
                .collect();
            let mean = deltas.iter().sum::<f64>() / deltas.len() as f64;
            println!(
                "timestamps: first {:.3}s, last {:.3}s, mean step {:.2} ms",
                stamps[0] as f64 / 1e7,
                stamps[n - 1] as f64 / 1e7,
                mean * 1000.0
            );
            if let Some(fps) = want_fps {
                let step = 1.0 / fps;
                r.check(
                    (mean - step).abs() <= step * 0.08,
                    format!("frames are {:.1} ms apart ({fps} fps)", mean * 1000.0),
                    format!(
                        "frames are {:.2} ms apart, wanted {:.2}",
                        mean * 1000.0,
                        step * 1000.0
                    ),
                );
                let worst = deltas.iter().cloned().fold(0.0, f64::max);
                r.check(
                    worst <= step * 2.5,
                    format!("no gap longer than {:.0} ms", worst * 1000.0),
                    format!(
                        "a gap of {:.0} ms between frames (wanted at most {:.0})",
                        worst * 1000.0,
                        step * 2500.0
                    ),
                );
            }
            // For a replay buffer: at least this long, and not more than one stored piece longer.
            let min_len = arg("--min-length").and_then(|v| v.parse::<f64>().ok());
            let max_len = arg("--max-length").and_then(|v| v.parse::<f64>().ok());
            if min_len.is_some() || max_len.is_some() {
                let total = span + mean;
                let (lo, hi) = (min_len.unwrap_or(0.0), max_len.unwrap_or(f64::MAX));
                r.check(
                    total >= lo - mean && total <= hi + mean,
                    format!("length is {total:.2}s (allowed {lo} to {hi}s)"),
                    format!("length is {total:.2}s, allowed {lo} to {hi}s"),
                );
                r.check(
                    stamps[0] as f64 / 1e7 <= mean,
                    "the clip starts at zero".into(),
                    format!(
                        "the first picture is at {:.3}s, not zero",
                        stamps[0] as f64 / 1e7
                    ),
                );
            }
            if let Some(s) = arg("--length").and_then(|v| v.parse::<f64>().ok()) {
                // Exact length for trimmed clips: first to last picture plus one frame, within a frame.
                let total = span + mean;
                r.check(
                    (total - s).abs() <= mean + 0.001,
                    format!("length is {total:.3}s, within a frame of {s}s"),
                    format!(
                        "length is {total:.3}s, wanted {s}s within one frame ({:.3}s)",
                        mean
                    ),
                );
                r.check(
                    stamps[0] as f64 / 1e7 <= mean,
                    "the clip starts at zero".into(),
                    format!(
                        "the first picture is at {:.3}s, not zero",
                        stamps[0] as f64 / 1e7
                    ),
                );
            }
            if let Some(s) = want_secs {
                r.check(
                    (span - s).abs() <= s * 0.2 + 0.4,
                    format!("length is {span:.2}s (wanted about {s}s)"),
                    format!("length is {span:.2}s, wanted about {s}s"),
                );
                if let Some(fps) = want_fps {
                    let expect = fps * s;
                    r.check(
                        (n as f64) >= expect * 0.85 && (n as f64) <= expect * 1.2,
                        format!("{n} frames for {s}s at {fps} fps"),
                        format!("{n} frames for {s}s at {fps} fps (expected about {expect:.0})"),
                    );
                }
            }
        }
        if motion {
            let seen: Vec<f64> = bars.iter().cloned().filter(|b| *b >= 0.0).collect();
            r.check(
                seen.len() >= n.saturating_sub(n / 10).max(2),
                format!("the moving bar is visible in {} of {n} frames", seen.len()),
                format!("the bar was found in only {} of {n} frames", seen.len()),
            );
            if seen.len() >= 3 {
                let rising = seen.windows(2).filter(|p| p[1] >= p[0]).count();
                r.check(
                    rising as f64 >= (seen.len() - 1) as f64 * 0.95,
                    format!(
                        "the bar moves steadily left to right ({rising} of {} steps)",
                        seen.len() - 1
                    ),
                    format!(
                        "the bar does not move steadily ({rising} of {} steps rise)",
                        seen.len() - 1
                    ),
                );
                // The bar wraps round at the screen edge, so add up each step modulo the sweep length.
                let sweep = f64::from(w.saturating_sub(120)).max(1.0);
                let travelled: f64 = seen
                    .windows(2)
                    .map(|p| {
                        let d = p[1] - p[0];
                        if d < -sweep / 2.0 {
                            d + sweep
                        } else {
                            d
                        }
                    })
                    .sum();
                if let (Some(s), true) = (want_secs, true) {
                    let expect = 300.0 * s;
                    r.check(
                        (travelled - expect).abs() <= expect * 0.25 + 40.0,
                        format!("the bar travelled {travelled:.0} px in {s}s (about 300 px/s)"),
                        format!("the bar travelled {travelled:.0} px, expected about {expect:.0}"),
                    );
                }
            }
            r.check(
                distinct.len() > n / 2,
                format!(
                    "{} different pictures: the video is not frozen",
                    distinct.len()
                ),
                format!("only {} different pictures in {n} frames", distinct.len()),
            );
        }

        if overlay.is_some() {
            use snapeye_core::camera::pattern_bar;
            let mirrored = std::env::args().any(|a| a == "--overlay-mirrored");
            let frames = bar_samples.len().max(1) as f64;
            let mut worst = 0.0f64;
            for i in 0..7 {
                let want = pattern_bar(if mirrored { 6 - i } else { i });
                let mean: Vec<f64> = (0..3)
                    .map(|c| bar_samples.iter().map(|s| f64::from(s[i][c])).sum::<f64>() / frames)
                    .collect();
                let off = (0..3)
                    .map(|c| (mean[c] - f64::from(want[c])).abs())
                    .fold(0.0, f64::max);
                worst = worst.max(off);
                println!(
                    "    overlay bar {i}: got {:.0},{:.0},{:.0}, wanted {},{},{} (off by {off:.0})",
                    mean[0], mean[1], mean[2], want[0], want[1], want[2]
                );
            }
            r.check(worst <= 45.0, format!("the webcam overlay shows the test pattern's seven colour bars where expected (worst colour off by {worst:.0})"), format!("the webcam overlay's colours are wrong (worst off by {worst:.0}): wrong place, or not drawn"));
        }
        if block_motion {
            let seen: Vec<f64> = bars.iter().cloned().filter(|b| *b >= 0.0).collect();
            let sweep = f64::from(w) * 0.88;
            let travelled: f64 = seen
                .windows(2)
                .map(|p| {
                    let d = p[1] - p[0];
                    if d < -sweep / 2.0 {
                        d + sweep
                    } else {
                        d
                    }
                })
                .sum();
            let secs = if n >= 2 {
                (stamps[n - 1] - stamps[0]) as f64 / 1e7
            } else {
                0.0
            };
            // The test pattern's block moves 6 px per camera frame at 30 frames a second: 180 px/s.
            let expect = 180.0 * secs;
            r.check(
                seen.len() >= n.saturating_sub(n / 10).max(2),
                format!(
                    "the moving block is visible in {} of {n} frames",
                    seen.len()
                ),
                format!("the block was found in only {} of {n} frames", seen.len()),
            );
            r.check((travelled - expect).abs() <= expect * 0.25 + 40.0, format!("the block travelled {travelled:.0} px in {secs:.1}s (about 180 px/s): the camera file runs at the camera's own pace"), format!("the block travelled {travelled:.0} px in {secs:.1}s, expected about {expect:.0}"));
        }
        // ---- audio
        let want_streams: Option<usize> = arg("--audio-streams").and_then(|s| s.parse().ok());
        let tone: Option<f64> = arg("--tone").and_then(|s| s.parse().ok());
        let tone_stream: usize = arg("--tone-stream")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let silent_stream: Option<usize> = arg("--silent-stream").and_then(|s| s.parse().ok());
        let want_sync = std::env::args().any(|a| a == "--sync");
        // The tone that must NOT be in the tone track (another program's sound).
        let no_tone: Option<f64> = arg("--no-tone").and_then(|s| s.parse().ok());
        let mut audio_streams: Vec<u32> = Vec::new();
        for i in 0..16u32 {
            match unsafe { reader.GetNativeMediaType(i, 0) } {
                Ok(mt) => {
                    if unsafe { mt.GetGUID(&MF_MT_MAJOR_TYPE) }.ok() == Some(MFMediaType_Audio) {
                        audio_streams.push(i);
                    }
                }
                Err(_) => break,
            }
        }
        println!("audio tracks: {}", audio_streams.len());
        if let Some(n) = want_streams {
            r.check(
                audio_streams.len() == n,
                format!("{n} audio track(s)"),
                format!("{} audio track(s), wanted {n}", audio_streams.len()),
            );
        }
        let video_span = if n >= 2 {
            (stamps[n - 1] - stamps[0]) as f64 / 1e7
        } else {
            0.0
        };
        let mut onsets: Vec<Option<f64>> = Vec::new();
        for (k, &stream) in audio_streams.iter().enumerate() {
            let amt: IMFMediaType = unsafe { MFCreateMediaType() }.expect("media type");
            let _ = unsafe { amt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio) };
            let _ = unsafe { amt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float) };
            let _ = unsafe { amt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2) };
            let _ = unsafe { amt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000) };
            let _ = unsafe { amt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32) };
            let _ = unsafe { amt.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 8) };
            let _ = unsafe { amt.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 48_000 * 8) };
            // A fresh reader per track, selecting only that track: after one track has been read to
            // its end the shared reader can't be relied on to hand over the next.
            let Ok(areader) =
                (unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), attrs.as_ref()) })
            else {
                r.check(
                    false,
                    String::new(),
                    format!("could not reopen the file for audio track {k}"),
                );
                onsets.push(None);
                continue;
            };
            let _ = unsafe { areader.SetStreamSelection(0xFFFF_FFFE, false) };
            let _ = unsafe { areader.SetStreamSelection(stream, true) };
            if let Err(e) = unsafe { areader.SetCurrentMediaType(stream, None, &amt) } {
                r.check(
                    false,
                    String::new(),
                    format!("audio track {k} can't be decoded: {e}"),
                );
                onsets.push(None);
                continue;
            }
            let mut pcm: Vec<f32> = Vec::new();
            let mut first_ts: Option<i64> = None;
            loop {
                let (mut flags, mut ts) = (0u32, 0i64);
                let mut sample = None;
                if unsafe {
                    areader.ReadSample(
                        stream,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut ts),
                        Some(&mut sample),
                    )
                }
                .is_err()
                {
                    break;
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                let Ok(buf) = (unsafe { sample.ConvertToContiguousBuffer() }) else {
                    continue;
                };
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                if unsafe { buf.Lock(&mut ptr, None, Some(&mut len)) }.is_err() {
                    continue;
                }
                // Skip empty buffers (the reader can hand over a zero-length one).
                if ptr.is_null() || len < 8 {
                    let _ = unsafe { buf.Unlock() };
                    continue;
                }
                if first_ts.is_none() {
                    first_ts = Some(ts);
                }
                // Read as bytes: the buffer isn't guaranteed to be aligned for f32.
                let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
                // Interleaved stereo; the left channel is enough since the tone and the silence are
                // the same in both.
                pcm.extend(
                    bytes
                        .as_chunks::<8>()
                        .0
                        .iter()
                        .map(|f| f32::from_le_bytes([f[0], f[1], f[2], f[3]])),
                );
                let _ = unsafe { buf.Unlock() };
            }
            let offset = first_ts.unwrap_or(0) as f64 / 1e7;
            let secs = pcm.len() as f64 / 48_000.0;
            let rms = (pcm
                .iter()
                .map(|v| f64::from(*v) * f64::from(*v))
                .sum::<f64>()
                / pcm.len().max(1) as f64)
                .sqrt();
            // First 10 ms window that is clearly not silence.
            let win = 480usize;
            let onset = pcm
                .chunks(win)
                .position(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt() > 0.05)
                .map(|i| offset + (i * win) as f64 / 48_000.0);
            println!("audio track {k}: {secs:.2}s starting at {offset:.3}s, level {rms:.4}, sound begins at {}", onset.map_or("never".into(), |o| format!("{o:.3}s")));
            let want_len = want_secs
                .map(|s| s.min(video_span + 0.5))
                .unwrap_or(video_span);
            r.check((secs + offset - video_span).abs() <= 0.25, format!("audio track {k} runs as long as the video ({secs:.2}s vs {video_span:.2}s)"), format!("audio track {k} is {secs:.2}s long but the video is {video_span:.2}s (wanted about {want_len:.2}s)"));
            if silent_stream == Some(k) {
                r.check(
                    rms < 0.003,
                    format!("audio track {k} is silent, as expected"),
                    format!("audio track {k} has sound (level {rms:.4}) but should be silent"),
                );
            }
            if let (Some(f), true) = (tone, k == tone_stream) {
                match onset {
                    None => r.check(
                        false,
                        String::new(),
                        format!(
                            "audio track {k} never gets loud: the {f} Hz tone was not recorded"
                        ),
                    ),
                    Some(o) => {
                        let from = ((o - offset) * 48_000.0) as usize;
                        let w = 2.0 * std::f64::consts::PI * f / 48_000.0;
                        // The best half-second window over the first few seconds after the onset:
                        // a single dropout or start-up click on a busy machine must not decide it.
                        let mut share = 0.0f64;
                        for n in 0..8 {
                            let a = (from + n * 24_000).min(pcm.len());
                            let seg = &pcm[a..(a + 24_000).min(pcm.len())];
                            if seg.len() < 12_000 {
                                break;
                            }
                            let (mut re, mut im, mut e) = (0.0f64, 0.0f64, 0.0f64);
                            for (i, v) in seg.iter().enumerate() {
                                re += f64::from(*v) * (w * i as f64).cos();
                                im += f64::from(*v) * (w * i as f64).sin();
                                e += f64::from(*v) * f64::from(*v);
                            }
                            if e > 0.0 {
                                share =
                                    share.max((2.0 * (re * re + im * im) / seg.len() as f64) / e);
                            }
                        }
                        r.check(share > 0.8, format!("audio track {k} carries a clean {f} Hz tone ({:.0}% of its energy)", share * 100.0), format!("audio track {k} is not a clean {f} Hz tone (only {:.0}% of its energy there)", share * 100.0));
                    }
                }
            }
            if let (Some(f), true) = (no_tone, k == tone_stream) {
                // Energy at the unwanted frequency over the loud part, as a share of the whole.
                let w = 2.0 * std::f64::consts::PI * f / 48_000.0;
                let from = onset
                    .map_or(0, |o| ((o - offset) * 48_000.0) as usize)
                    .min(pcm.len());
                let seg = &pcm[from..(from + 48_000).min(pcm.len())];
                let (mut re, mut im, mut e) = (0.0f64, 0.0f64, 0.0f64);
                for (i, v) in seg.iter().enumerate() {
                    re += f64::from(*v) * (w * i as f64).cos();
                    im += f64::from(*v) * (w * i as f64).sin();
                    e += f64::from(*v) * f64::from(*v);
                }
                let share = if e > 0.0 {
                    (2.0 * (re * re + im * im) / seg.len() as f64) / e
                } else {
                    0.0
                };
                r.check(share < 0.02, format!("audio track {k} has none of the {f} Hz tone from the other program ({:.2}% of its energy)", share * 100.0), format!("audio track {k} contains the {f} Hz tone of another program ({:.0}% of its energy)", share * 100.0));
            }
            onsets.push(onset);
        }
        if want_sync {
            let flash = (1..means.len())
                .find(|&i| means[i] > 150.0 && means[i - 1] < 100.0)
                .map(|i| stamps[i] as f64 / 1e7);
            let heard = onsets.get(tone_stream).copied().flatten();
            match (flash, heard) {
                (Some(v), Some(a)) => {
                    let d = a - v;
                    r.check(d.abs() <= 0.15, format!("sound and picture are in sync (flash at {v:.3}s, sound at {a:.3}s, {:+.0} ms)", d * 1000.0), format!("sound and picture are {:+.0} ms apart (flash at {v:.3}s, sound at {a:.3}s); allowed 150 ms", d * 1000.0));
                }
                _ => r.check(
                    false,
                    String::new(),
                    format!("could not compare sync: flash {flash:?}, sound {heard:?}"),
                ),
            }
        }
        if r.failed > 0 {
            println!("{} check(s) failed", r.failed);
            1
        } else {
            println!("all checks passed");
            0
        }
    }
}
