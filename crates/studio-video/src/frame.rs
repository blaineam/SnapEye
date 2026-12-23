//! A picture on the CPU, and the show clock it is stamped with.

use studio_core::time::Micros;

/// Top-down, tightly packed, straight-alpha RGBA8, stamped with the shared show clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub pts: Micros,
}

impl Frame {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>, pts: Micros) -> Self {
        assert_eq!(
            rgba.len(),
            width as usize * height as usize * 4,
            "a frame is width x height x 4 bytes"
        );
        Frame {
            width,
            height,
            rgba,
            pts,
        }
    }

    pub fn solid(width: u32, height: u32, px: [u8; 4], pts: Micros) -> Self {
        let rgba = px
            .iter()
            .copied()
            .cycle()
            .take(width as usize * height as usize * 4)
            .collect();
        Frame::new(width, height, rgba, pts)
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// The picture at another size: a box average when shrinking, bilinear when growing, alpha
    /// weighted so edges do not darken. For previews and outputs that ask for a smaller size.
    pub fn scaled(&self, w: u32, h: u32) -> Frame {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) == (self.width, self.height) {
            return self.clone();
        }
        let (sw, sh) = (self.width as usize, self.height as usize);
        let (fx, fy) = (sw as f32 / w as f32, sh as f32 / h as f32);
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        // The source span each output column (and row) covers: at least a 1x1 footprint, bilinear when enlarging. The same
        // for every row, so worked out once instead of once per output pixel.
        let span = |i: usize, f: f32, len: usize| -> (usize, usize) {
            let (c0, c1) = (i as f32 * f, (i as f32 + 1.0) * f);
            let (c, a) = ((c0 + c1) / 2.0 - 0.5, (c1 - c0).max(1.0));
            let (lo, hi) = (
                (c - a / 2.0 + 0.5).floor().max(0.0) as usize,
                ((c + a / 2.0 + 0.5).ceil() as usize).min(len),
            );
            let hi = hi.max(lo + 1).min(len);
            (lo.min(hi - 1), hi)
        };
        let cols: Vec<(usize, usize)> = (0..w as usize).map(|x| span(x, fx, sw)).collect();
        for y in 0..h as usize {
            let (ya, yb) = span(y, fy, sh);
            for &(xa, xb) in &cols {
                let (mut r, mut g, mut b, mut a, mut n) = (0f32, 0f32, 0f32, 0f32, 0f32);
                for yy in ya..yb {
                    for px in self.rgba[(yy * sw + xa) * 4..(yy * sw + xb) * 4]
                        .as_chunks::<4>()
                        .0
                    {
                        let al = f32::from(px[3]);
                        r += f32::from(px[0]) * al;
                        g += f32::from(px[1]) * al;
                        b += f32::from(px[2]) * al;
                        a += al;
                        n += 1.0;
                    }
                }
                if a > 0.0 {
                    out.extend_from_slice(&[
                        (r / a).round() as u8,
                        (g / a).round() as u8,
                        (b / a).round() as u8,
                        (a / n).round() as u8,
                    ]);
                } else {
                    out.extend_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
        Frame::new(w, h, out, self.pts)
    }

    /// A picture from top-down BGRA bytes (what AVFoundation, Core Video and Media Foundation
    /// hand over), `stride` bytes per row (at least `width * 4`; padding is dropped). Alpha is
    /// taken as opaque when `opaque` (BGRX formats leave it undefined).
    pub fn from_bgra(
        width: u32,
        height: u32,
        bgra: &[u8],
        stride: usize,
        opaque: bool,
        pts: Micros,
    ) -> Option<Frame> {
        let row = width as usize * 4;
        if stride < row || bgra.len() < stride * (height as usize).saturating_sub(1) + row {
            return None;
        }
        let mut rgba = Vec::with_capacity(row * height as usize);
        for y in 0..height as usize {
            for p in bgra[y * stride..y * stride + row].as_chunks::<4>().0 {
                rgba.extend_from_slice(&[p[2], p[1], p[0], if opaque { 255 } else { p[3] }]);
            }
        }
        Some(Frame::new(width, height, rgba, pts))
    }

    /// The same picture as BGRA (what Media Foundation and Direct3D want).
    pub fn to_bgra(&self) -> Vec<u8> {
        let mut v = self.rgba.clone();
        for p in v.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        v
    }

    /// Largest per-channel difference to another frame of the same size (255 if sizes differ).
    pub fn max_diff(&self, other: &Frame) -> u8 {
        if self.width != other.width || self.height != other.height {
            return 255;
        }
        self.rgba
            .iter()
            .zip(&other.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0)
    }

    /// Fraction of channels differing by more than `tol`.
    pub fn fraction_over(&self, other: &Frame, tol: u8) -> f64 {
        if self.width != other.width || self.height != other.height {
            return 1.0;
        }
        let n = self
            .rgba
            .iter()
            .zip(&other.rgba)
            .filter(|(a, b)| a.abs_diff(**b) > tol)
            .count();
        n as f64 / self.rgba.len().max(1) as f64
    }
}

#[cfg(test)]
mod scaled_tests {
    use super::*;

    /// The per-pixel version the faster `scaled` replaced: same arithmetic, same order, so the same bytes.
    fn reference(f: &Frame, w: u32, h: u32) -> Vec<u8> {
        let (sw, sh) = (f.width as usize, f.height as usize);
        let (fx, fy) = (sw as f32 / w as f32, sh as f32 / h as f32);
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h as usize {
            let (y0, y1) = (y as f32 * fy, (y as f32 + 1.0) * fy);
            for x in 0..w as usize {
                let (x0, x1) = (x as f32 * fx, (x as f32 + 1.0) * fx);
                // Sample the source area this pixel covers (at least a 1x1 footprint, bilinear
                // when enlarging).
                let (cx, cy) = ((x0 + x1) / 2.0 - 0.5, (y0 + y1) / 2.0 - 0.5);
                let (ax, ay) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
                let (xa, xb) = (
                    (cx - ax / 2.0 + 0.5).floor().max(0.0) as usize,
                    ((cx + ax / 2.0 + 0.5).ceil() as usize).min(sw),
                );
                let (ya, yb) = (
                    (cy - ay / 2.0 + 0.5).floor().max(0.0) as usize,
                    ((cy + ay / 2.0 + 0.5).ceil() as usize).min(sh),
                );
                let (xb, yb) = (xb.max(xa + 1).min(sw), yb.max(ya + 1).min(sh));
                let (xa, ya) = (xa.min(xb - 1), ya.min(yb - 1));
                let (mut r, mut g, mut b, mut a, mut n) = (0f32, 0f32, 0f32, 0f32, 0f32);
                for yy in ya..yb {
                    for xx in xa..xb {
                        let i = (yy * sw + xx) * 4;
                        let al = f32::from(f.rgba[i + 3]);
                        r += f32::from(f.rgba[i]) * al;
                        g += f32::from(f.rgba[i + 1]) * al;
                        b += f32::from(f.rgba[i + 2]) * al;
                        a += al;
                        n += 1.0;
                    }
                }
                if a > 0.0 {
                    out.extend_from_slice(&[
                        (r / a).round() as u8,
                        (g / a).round() as u8,
                        (b / a).round() as u8,
                        (a / n).round() as u8,
                    ]);
                } else {
                    out.extend_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
        out
    }

    #[test]
    fn scaled_is_byte_for_byte_what_the_per_pixel_version_made() {
        for (fw, fh, w, h) in [
            (1920, 1080, 640, 360),
            (1280, 720, 160, 90),
            (7, 5, 3, 2),
            (3, 2, 8, 6),
            (1, 1, 4, 4),
            (100, 3, 33, 17),
            (64, 36, 640, 360),
        ] {
            let px: Vec<u8> = (0..fw as usize * fh as usize * 4)
                .map(|i| if i % 11 == 3 { 0 } else { (i * 37 % 253) as u8 })
                .collect();
            let f = Frame::new(fw, fh, px, 0);
            assert_eq!(
                f.scaled(w, h).rgba,
                reference(&f, w, h),
                "{fw}x{fh} -> {w}x{h}"
            );
        }
    }
}
