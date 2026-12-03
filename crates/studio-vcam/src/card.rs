//! The pictures SnapEye draws itself: the "no signal" card shown when nothing is feeding the camera,
//! and a known test pattern the CI reads back through each OS's camera API.

use crate::config::VcamFormat;
use font8x8::{UnicodeFonts, BASIC_FONTS};

fn put(buf: &mut [u8], w: usize, x: usize, y: usize, bgr: [u8; 3]) {
    let i = (y * w + x) * 4;
    buf[i..i + 4].copy_from_slice(&[bgr[0], bgr[1], bgr[2], 255]);
}

#[allow(clippy::too_many_arguments)]
fn text(
    buf: &mut [u8],
    w: usize,
    h: usize,
    s: &str,
    cx: usize,
    cy: usize,
    scale: usize,
    bgr: [u8; 3],
) {
    let tw = s.chars().count() * 8 * scale;
    let x0 = cx.saturating_sub(tw / 2);
    let y0 = cy.saturating_sub(4 * scale);
    for (ci, ch) in s.chars().enumerate() {
        let Some(g) = BASIC_FONTS.get(ch) else {
            continue;
        };
        for (row, bits) in g.iter().enumerate() {
            for col in 0..8 {
                if bits >> col & 1 == 1 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let (x, y) = (x0 + (ci * 8 + col) * scale + dx, y0 + row * scale + dy);
                            if x < w && y < h {
                                put(buf, w, x, y, bgr);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Dark card with a thin frame and the words NO SIGNAL (BGRA).
pub fn no_signal(fmt: VcamFormat, name: &str) -> Vec<u8> {
    let (w, h) = (fmt.width as usize, fmt.height as usize);
    let mut b = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let edge = x < 4 || y < 4 || x + 4 >= w || y + 4 >= h;
            put(
                &mut b,
                w,
                x,
                y,
                if edge { [120, 120, 120] } else { [34, 30, 28] },
            );
        }
    }
    let scale = (w / 160).max(1);
    text(
        &mut b,
        w,
        h,
        "NO SIGNAL",
        w / 2,
        h / 2,
        scale,
        [235, 235, 235],
    );
    text(
        &mut b,
        w,
        h,
        name,
        w / 2,
        h / 2 + 14 * scale,
        (scale / 2).max(1),
        [170, 170, 170],
    );
    b
}

/// The four quadrant colours of [`test_pattern`] as BGR: red, green, blue, white (top-left,
/// top-right, bottom-left, bottom-right).
pub const QUADRANTS: [[u8; 3]; 4] = [[0, 0, 255], [0, 255, 0], [255, 0, 0], [255, 255, 255]];

/// Four solid quadrants plus a frame-number strip along the top: `n % 256` is written as the strip's
/// grey level so a reader can tell frames apart and measure rate.
pub fn test_pattern(fmt: VcamFormat, n: u64) -> Vec<u8> {
    let (w, h) = (fmt.width as usize, fmt.height as usize);
    let mut b = vec![0u8; w * h * 4];
    let strip = (h / 12).max(2);
    for y in 0..h {
        for x in 0..w {
            let q = usize::from(x >= w / 2) + 2 * usize::from(y >= h / 2);
            let c = if y < strip {
                [(n % 256) as u8; 3]
            } else {
                QUADRANTS[q]
            };
            put(&mut b, w, x, y, c);
        }
    }
    b
}

/// Centre of each quadrant (below the strip) for sampling: `(x, y)` for quadrant `q`.
pub fn quadrant_centre(fmt: VcamFormat, q: usize) -> (usize, usize) {
    let (w, h) = (fmt.width as usize, fmt.height as usize);
    let strip = (h / 12).max(2);
    let x = if q.is_multiple_of(2) {
        w / 4
    } else {
        3 * w / 4
    };
    let y = if q < 2 {
        strip + (h / 2 - strip) / 2
    } else {
        3 * h / 4
    };
    (x, y)
}

/// Whether a picture is (recognisably) the no-signal card: the dark body colour dominates and the
/// middle holds bright text pixels. Used by readback tests, tolerant of YUV conversion.
pub fn looks_like_no_signal(bgra: &[u8], fmt: VcamFormat) -> bool {
    let (w, h) = (fmt.width as usize, fmt.height as usize);
    if bgra.len() != w * h * 4 {
        return false;
    }
    let dark = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] < 70 && p[1] < 70 && p[2] < 70)
        .count();
    let mut bright = 0;
    for y in h / 2 - h / 16..h / 2 + h / 16 {
        for x in w / 4..3 * w / 4 {
            let i = (y * w + x) * 4;
            if bgra[i] > 180 && bgra[i + 1] > 180 && bgra[i + 2] > 180 {
                bright += 1;
            }
        }
    }
    dark * 10 > w * h * 8 && bright > 20
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_signal_is_recognised_and_pattern_is_not() {
        let f = VcamFormat::DEFAULT;
        let c = no_signal(f, "SnapEye Camera");
        assert_eq!(c.len(), f.frame_bytes());
        assert!(looks_like_no_signal(&c, f));
        assert!(!looks_like_no_signal(&test_pattern(f, 0), f));
    }

    #[test]
    fn pattern_quadrants_and_counter() {
        let f = VcamFormat {
            width: 320,
            height: 180,
            fps: 30,
        };
        let p = test_pattern(f, 300);
        for (q, want) in QUADRANTS.iter().enumerate() {
            let (x, y) = quadrant_centre(f, q);
            let i = (y * 320 + x) * 4;
            assert_eq!(&p[i..i + 3], want);
        }
        assert_eq!(p[0], (300 % 256) as u8);
    }
}
