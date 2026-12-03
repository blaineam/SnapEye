//! Checks a VR eye screenshot or recording against the fake headset's known picture.
//!
//!   vrprobe --png FILE --eye left|right [--max-error E]   exact unless told otherwise
//!   vrprobe --video FILE --eye left|right      decoded frames must match, allowing for H.264
//!
//! The picture is defined in `snapeye_testkit::vrpattern`: a base colour per eye, a green marker
//! in a different corner per eye, and a white square that moves. The moving square's position
//! tells which frame of the pattern a capture caught, so each capture is compared with the
//! expected picture at that position, and the *other* eye's picture must NOT match.

use snapeye_core::vr::Eye;
use snapeye_testkit::vrpattern as pat;

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter()
        .position(|x| x == name)
        .and_then(|i| a.get(i + 1).cloned())
}

/// Where the white square's left edge is in an RGB picture, if it is there at all.
fn find_square(rgb: &[u8], w: u32, h: u32) -> Option<u32> {
    let y = (h / 2) as usize;
    let row = &rgb[y * w as usize * 3..(y + 1) * w as usize * 3];
    let white = |x: usize| row[x * 3] > 200 && row[x * 3 + 1] > 200 && row[x * 3 + 2] > 200;
    let first = (0..w as usize).find(|&x| white(x))?;
    let count = (first..w as usize).take_while(|&x| white(x)).count();
    // Solid white of about the square's width; anything else is noise.
    ((count as i64 - i64::from(pat::SQUARE)).abs() <= 6).then_some(first as u32)
}

/// Mean absolute difference per channel between a picture and the expected one for `eye`
/// with the square at `x`.
fn error_against(rgb: &[u8], eye: Eye, square_x: u32) -> f64 {
    // The square sits at `frame * STEP` (mod the sweep), so `square_x / STEP` is a frame that
    // draws it there.
    let want = pat::expected_visible_rgb(eye, u64::from(square_x / pat::STEP));
    let total: u64 = rgb
        .iter()
        .zip(&want)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    total as f64 / want.len() as f64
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

/// Check one decoded picture. Returns the square position it found.
fn judge(
    rgb: &[u8],
    w: u32,
    h: u32,
    eye: Eye,
    max_error: f64,
    r: &mut Report,
    what: &str,
) -> Option<u32> {
    r.check(
        (w, h) == (pat::VISIBLE_W, pat::VISIBLE_H),
        format!("{what}: size is {w}x{h}, the headset's visible area with the hidden border cropped off"),
        format!(
            "{what}: size is {w}x{h}, wanted {}x{}",
            pat::VISIBLE_W,
            pat::VISIBLE_H
        ),
    );
    if (w, h) != (pat::VISIBLE_W, pat::VISIBLE_H) {
        return None;
    }
    let Some(x) = find_square(rgb, w, h) else {
        r.check(
            false,
            String::new(),
            format!("{what}: the moving white square isn't there"),
        );
        return None;
    };
    let other = match eye {
        Eye::Left => Eye::Right,
        Eye::Right => Eye::Left,
    };
    let (mine, theirs) = (error_against(rgb, eye, x), error_against(rgb, other, x));
    r.check(
        mine <= max_error,
        format!("{what}: matches the {eye} eye's picture (error {mine:.2}, square at {x})"),
        format!(
            "{what}: does not match the {eye} eye's picture (error {mine:.2} over {max_error})"
        ),
    );
    r.check(
        theirs > mine * 3.0 + 3.0,
        format!("{what}: is clearly not the {other} eye's picture (error {theirs:.1})"),
        format!("{what}: looks like the {other} eye too (error {theirs:.1} against {mine:.2}): the eyes are mixed up"),
    );
    Some(x)
}

fn png(path: &str, eye: Eye, r: &mut Report) {
    let img = match image::open(path) {
        Ok(i) => i.to_rgb8(),
        Err(e) => {
            r.check(false, String::new(), format!("{path} can't be read: {e}"));
            return;
        }
    };
    let (w, h) = img.dimensions();
    // A lossless PNG must match exactly, unless the test says the source's colour handling rounds.
    let max_error = arg("--max-error")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0);
    judge(img.as_raw(), w, h, eye, max_error, r, "screenshot");
}

#[cfg(not(windows))]
fn video(_: &str, _: Eye, _: &mut Report) {
    println!("FAIL  video checks only run on Windows");
}

#[cfg(windows)]
fn video(path: &str, eye: Eye, r: &mut Report) {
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
    // SAFETY: Media Foundation calls on this thread, with valid arguments; MFShutdown at the end.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
            r.check(
                false,
                String::new(),
                "Media Foundation did not start".into(),
            );
            return;
        }
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let mut attrs = None;
        let _ = MFCreateAttributes(&mut attrs, 1);
        if let Some(a) = &attrs {
            let _ = a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        }
        let Ok(reader) = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), attrs.as_ref()) else {
            r.check(
                false,
                String::new(),
                format!("{path} can't be opened as video"),
            );
            return;
        };
        let mt: IMFMediaType = MFCreateMediaType().expect("media type");
        let _ = mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        let _ = mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
        if reader.SetCurrentMediaType(FIRST_VIDEO, None, &mt).is_err() {
            r.check(false, String::new(), "no decodable video stream".into());
            return;
        }
        let cur = reader
            .GetCurrentMediaType(FIRST_VIDEO)
            .expect("current type");
        let packed = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let (w, h) = ((packed >> 32) as u32, packed as u32);
        let raw_stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(w * 4) as i32;
        let stride = raw_stride.unsigned_abs() as usize;
        let bottom_up = raw_stride < 0;
        let (mut xs, mut frames, mut bad) = (Vec::<u32>::new(), 0u32, 0u32);
        loop {
            let (mut flags, mut ts) = (0u32, 0i64);
            let mut sample = None;
            if reader
                .ReadSample(
                    FIRST_VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
                .is_err()
                || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0
            {
                break;
            }
            let Some(sample) = sample else { continue };
            let Ok(buf) = sample.ConvertToContiguousBuffer() else {
                continue;
            };
            let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
            if buf.Lock(&mut ptr, None, Some(&mut len)).is_err() {
                continue;
            }
            let data = std::slice::from_raw_parts(ptr, len as usize);
            // BGRX rows (maybe bottom-up) to tightly packed RGB.
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            for y in 0..h as usize {
                let by = if bottom_up { h as usize - 1 - y } else { y };
                let row = &data[(by * stride).min(data.len())..((by + 1) * stride).min(data.len())];
                for px in row.as_chunks::<4>().0.iter().take(w as usize) {
                    rgb.extend_from_slice(&[px[2], px[1], px[0]]);
                }
            }
            let _ = buf.Unlock();
            frames += 1;
            let mut local = Report { failed: 0 };
            let x = if (w, h) == (pat::VISIBLE_W, pat::VISIBLE_H) {
                // Silent per-frame judging; only the totals are reported.
                match find_square(&rgb, w, h) {
                    Some(x) => {
                        let mine = error_against(&rgb, eye, x);
                        let other = match eye {
                            Eye::Left => Eye::Right,
                            Eye::Right => Eye::Left,
                        };
                        if mine > 12.0 || error_against(&rgb, other, x) <= mine * 3.0 + 3.0 {
                            local.failed += 1;
                        }
                        Some(x)
                    }
                    None => {
                        local.failed += 1;
                        None
                    }
                }
            } else {
                local.failed += 1;
                None
            };
            bad += u32::from(local.failed > 0);
            if let Some(x) = x {
                xs.push(x);
            }
        }
        let _ = MFShutdown();
        println!("video: {w}x{h}, {frames} frames decoded");
        r.check(
            (w, h) == (pat::VISIBLE_W, pat::VISIBLE_H),
            format!("size is {w}x{h}, the visible area with the hidden border cropped off"),
            format!(
                "size is {w}x{h}, wanted {}x{}",
                pat::VISIBLE_W,
                pat::VISIBLE_H
            ),
        );
        r.check(
            frames >= 10,
            format!("{frames} frames"),
            format!("only {frames} frames"),
        );
        r.check(
            bad * 20 <= frames,
            format!(
                "{} of {frames} frames match the {eye} eye's picture and not the other eye's",
                frames - bad
            ),
            format!("{bad} of {frames} frames do not match the {eye} eye's picture"),
        );
        let distinct: std::collections::HashSet<u32> = xs.iter().cloned().collect();
        r.check(
            distinct.len() >= 8,
            format!(
                "the white square moves ({} different positions)",
                distinct.len()
            ),
            format!(
                "the picture is frozen or not moving ({} positions)",
                distinct.len()
            ),
        );
        // The pattern advances at the compositor's rate, so frames recorded in order never
        // run the square backwards except where it wraps round.
        let sweep = i64::from(pat::VISIBLE_W - pat::SQUARE);
        let mut forward = 0usize;
        for p in xs.windows(2) {
            let d = (i64::from(p[1]) - i64::from(p[0])).rem_euclid(sweep);
            forward += usize::from(d < sweep / 2);
        }
        r.check(
            forward + 1 >= xs.len().saturating_sub(xs.len() / 20 + 1),
            "frames are in order, the square only ever moves forward".into(),
            format!(
                "the square jumps about ({forward} of {} steps go forward)",
                xs.len().saturating_sub(1)
            ),
        );
    }
}

fn main() {
    let eye = match arg("--eye").as_deref() {
        Some("left") => Eye::Left,
        Some("right") => Eye::Right,
        _ => {
            eprintln!("usage: vrprobe (--png FILE | --video FILE) --eye left|right");
            std::process::exit(2);
        }
    };
    let mut r = Report { failed: 0 };
    if let Some(f) = arg("--png") {
        png(&f, eye, &mut r);
    } else if let Some(f) = arg("--video") {
        video(&f, eye, &mut r);
    } else {
        eprintln!("usage: vrprobe (--png FILE | --video FILE) --eye left|right");
        std::process::exit(2);
    }
    if r.failed > 0 {
        println!("{} check(s) failed", r.failed);
        std::process::exit(1);
    }
    println!("all checks passed");
}
