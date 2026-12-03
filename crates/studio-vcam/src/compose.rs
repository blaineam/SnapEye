//! Quick mode: the screen with the webcam picture in a corner (the same layout the recorder uses),
//! made into one picture to send to the virtual camera.

use crate::transform::fit_letterbox;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Where and how the camera picture sits.
#[derive(Clone, Copy, Debug)]
pub struct Overlay {
    pub corner: Corner,
    /// Width as a fraction of the base width (0.05 to 0.5).
    pub fraction: f32,
    /// Flip left to right, like a mirror.
    pub mirror: bool,
}

/// Put `cam` (BGRA) over `base` (BGRA, changed in place), sizes given as (width, height), keeping
/// the camera's shape and a 2% margin.
pub fn overlay_corner(
    base: &mut [u8],
    base_size: (usize, usize),
    cam: &[u8],
    cam_size: (usize, usize),
    o: Overlay,
) {
    let ((bw, bh), (cw, ch)) = (base_size, cam_size);
    let (corner, fraction, mirror) = (o.corner, o.fraction, o.mirror);
    if bw == 0
        || bh == 0
        || cw == 0
        || ch == 0
        || base.len() < bw * bh * 4
        || cam.len() < cw * ch * 4
    {
        return;
    }
    let w = (((bw as f32 * fraction.clamp(0.05, 0.5)).round() as usize) & !1).clamp(2, bw);
    let h = ((w * ch / cw) & !1).clamp(2, bh);
    let m = (bw as f32 * 0.02).round() as usize;
    let (right, bottom) = (bw.saturating_sub(w + m), bh.saturating_sub(h + m));
    let (x0, y0) = match corner {
        Corner::TopLeft => (m, m),
        Corner::TopRight => (right, m),
        Corner::BottomLeft => (m, bottom),
        Corner::BottomRight => (right, bottom),
    };
    let small = fit_letterbox(&cam[..cw * ch * 4], cw, ch, w, h);
    for y in 0..h.min(bh - y0) {
        for x in 0..w.min(bw - x0) {
            let sx = if mirror { w - 1 - x } else { x };
            let (s, d) = ((y * w + sx) * 4, ((y0 + y) * bw + x0 + x) * 4);
            base[d..d + 4].copy_from_slice(&small[s..s + 4]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_lands_in_each_corner_and_mirrors() {
        let (bw, bh) = (200usize, 100usize);
        let cam = {
            // left half red, right half blue (BGRA)
            let mut c = vec![0u8; 40 * 30 * 4];
            for y in 0..30 {
                for x in 0..40 {
                    let i = (y * 40 + x) * 4;
                    c[i..i + 4].copy_from_slice(if x < 20 {
                        &[0, 0, 255, 255]
                    } else {
                        &[255, 0, 0, 255]
                    });
                }
            }
            c
        };
        for (corner, probe) in [
            (Corner::TopLeft, (10usize, 10usize)),
            (Corner::TopRight, (190, 10)),
            (Corner::BottomLeft, (10, 90)),
            (Corner::BottomRight, (190, 90)),
        ] {
            let mut base = vec![9u8; bw * bh * 4];
            overlay_corner(
                &mut base,
                (bw, bh),
                &cam,
                (40, 30),
                Overlay {
                    corner,
                    fraction: 0.25,
                    mirror: false,
                },
            );
            let i = (probe.1 * bw + probe.0) * 4;
            assert_ne!(base[i], 9, "{corner:?} not drawn at {probe:?}");
            // the middle of the picture is untouched
            assert_eq!(base[(50 * bw + 100) * 4], 9);
        }
        let mut plain = vec![0u8; bw * bh * 4];
        let mut mirrored = plain.clone();
        overlay_corner(
            &mut plain,
            (bw, bh),
            &cam,
            (40, 30),
            Overlay {
                corner: Corner::TopLeft,
                fraction: 0.25,
                mirror: false,
            },
        );
        overlay_corner(
            &mut mirrored,
            (bw, bh),
            &cam,
            (40, 30),
            Overlay {
                corner: Corner::TopLeft,
                fraction: 0.25,
                mirror: true,
            },
        );
        let left = (10 * bw + 8) * 4;
        assert_eq!(plain[left + 2], 255, "red on the left");
        assert_eq!(mirrored[left], 255, "blue on the left when mirrored");
    }

    #[test]
    fn degenerate_input_is_ignored() {
        let mut b = vec![1u8; 16];
        overlay_corner(
            &mut b,
            (2, 2),
            &[],
            (0, 0),
            Overlay {
                corner: Corner::TopLeft,
                fraction: 0.2,
                mirror: false,
            },
        );
        assert!(b.iter().all(|&v| v == 1));
    }
}
