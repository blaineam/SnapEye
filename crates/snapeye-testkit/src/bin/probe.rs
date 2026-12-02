//! Checks a recorded MP4 by decoding it with Media Foundation.
//!
//!   probe FILE [--fps N] [--seconds S] [--size WxH] [--motion]
//!
//! Verifies the file opens, the picture is the expected size, the number of frames and their
//! timestamps match the frame rate and length, and (with --motion) that the white bar drawn by
//! `testgame --animate` moves steadily left to right through the video.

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
                IMFMediaType, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL,
                MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_RGB32, MFSTARTUP_FULL,
                MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
                MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
                MF_VERSION,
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
        let stride = (unsafe { cur.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.unwrap_or(w * 4) as i32)
            .unsigned_abs() as usize;
        println!("video: {w}x{h}, row pitch {stride}");
        if let Some((ew, eh)) = want_size {
            r.check(
                (w, h) == (ew, eh),
                format!("size is {ew}x{eh}"),
                format!("size is {w}x{h}, wanted {ew}x{eh}"),
            );
        }

        let (mut stamps, mut bars) = (Vec::<i64>::new(), Vec::<f64>::new());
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
            if motion {
                let (mut sum, mut n) = (0u64, 0u64);
                for y in (0..h as usize).step_by(8) {
                    let row =
                        &data[(y * stride).min(data.len())..((y + 1) * stride).min(data.len())];
                    for (x, px) in row.as_chunks::<4>().0.iter().take(w as usize).enumerate() {
                        if px[0] > 200 && px[1] > 200 && px[2] > 200 {
                            sum += x as u64;
                            n += 1;
                        }
                    }
                }
                bars.push(if n > 0 { sum as f64 / n as f64 } else { -1.0 });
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
                let travelled = seen[seen.len() - 1] - seen[0];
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
        if r.failed > 0 {
            println!("{} check(s) failed", r.failed);
            1
        } else {
            println!("all checks passed");
            0
        }
    }
}
