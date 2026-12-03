//! Checks frames read back from a camera: `vcam-verify FILE.bgra WIDTH HEIGHT (pattern|nosignal)
//! [--min-frames N] [--distinct-counters N]`. FILE is raw BGRA frames back to back (what
//! `ffmpeg -f rawvideo -pix_fmt bgra` writes). Exit status 0 means every checked frame passed.

use studio_vcam::card;
use studio_vcam::config::VcamFormat;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 {
        eprintln!(
            "usage: vcam-verify FILE W H pattern|nosignal [--min-frames N] [--distinct-counters N]"
        );
        std::process::exit(2);
    }
    let data = std::fs::read(&a[1]).expect("read file");
    let (w, h): (u32, u32) = (a[2].parse().expect("w"), a[3].parse().expect("h"));
    let fmt = VcamFormat {
        width: w,
        height: h,
        fps: 30,
    };
    let want_pattern = a[4] == "pattern";
    let opt = |k: &str| {
        a.iter()
            .position(|x| x == k)
            .and_then(|i| a.get(i + 1))
            .and_then(|v| v.parse::<usize>().ok())
    };
    let fb = fmt.frame_bytes();
    let frames: Vec<&[u8]> = data.chunks_exact(fb).collect();
    println!("{} frames of {w}x{h}", frames.len());
    if frames.len() < opt("--min-frames").unwrap_or(1) {
        eprintln!("too few frames");
        std::process::exit(1);
    }
    let mut counters = std::collections::BTreeSet::new();
    for (n, f) in frames.iter().enumerate() {
        if want_pattern {
            for (q, want) in card::QUADRANTS.iter().enumerate() {
                let (x, y) = card::quadrant_centre(fmt, q);
                let i = (y * w as usize + x) * 4;
                // Camera paths go through YUV and back: allow a generous tolerance.
                if (0..3).any(|c| f[i + c].abs_diff(want[c]) > 40) {
                    eprintln!(
                        "frame {n}: quadrant {q} is {:?}, want {:?}",
                        &f[i..i + 3],
                        want
                    );
                    std::process::exit(1);
                }
            }
            // the frame counter strip is grey: bucket its level to see frames advance
            counters.insert(f[(w as usize + w as usize / 2) * 4] / 16);
        } else if !card::looks_like_no_signal(f, fmt) {
            eprintln!("frame {n} is not the no-signal card");
            std::process::exit(1);
        }
    }
    if let Some(min) = opt("--distinct-counters") {
        if counters.len() < min {
            eprintln!(
                "only {} distinct counter levels, want {min} (frames not advancing?)",
                counters.len()
            );
            std::process::exit(1);
        }
    }
    println!("ok");
}
