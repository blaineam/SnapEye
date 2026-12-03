//! Pixel work for the camera: mirror/flip, letterbox scaling and the pixel formats camera APIs want.

use crate::config::Mirror;

/// RGBA to BGRA (or back: the swap is its own inverse).
pub fn swap_rb(px: &mut [u8]) {
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
}

/// Mirror and/or flip a 4-byte-per-pixel picture in place.
pub fn mirror_flip(px: &mut [u8], w: usize, h: usize, m: Mirror) {
    assert_eq!(px.len(), w * h * 4);
    if m.horizontal {
        for row in px.chunks_exact_mut(w * 4) {
            for x in 0..w / 2 {
                for c in 0..4 {
                    row.swap(x * 4 + c, (w - 1 - x) * 4 + c);
                }
            }
        }
    }
    if m.vertical {
        for y in 0..h / 2 {
            let (a, b) = px.split_at_mut((h - 1 - y) * w * 4);
            a[y * w * 4..(y + 1) * w * 4].swap_with_slice(&mut b[..w * 4]);
        }
    }
}

/// Scale `src` (sw x sh) into a `dw x dh` picture keeping the aspect ratio, black bars around it
/// (bilinear). Returns a new buffer. Works for any 4-byte pixel order.
pub fn fit_letterbox(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    assert_eq!(src.len(), sw * sh * 4);
    let mut out = vec![0u8; dw * dh * 4];
    for p in out.as_chunks_mut::<4>().0 {
        p[3] = 255;
    }
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return out;
    }
    if sw == dw && sh == dh {
        out.copy_from_slice(src);
        return out;
    }
    let scale = (dw as f64 / sw as f64).min(dh as f64 / sh as f64);
    let tw = ((sw as f64 * scale).round() as usize).clamp(1, dw);
    let th = ((sh as f64 * scale).round() as usize).clamp(1, dh);
    let (ox, oy) = ((dw - tw) / 2, (dh - th) / 2);
    for y in 0..th {
        let fy = ((y as f64 + 0.5) * sh as f64 / th as f64 - 0.5).clamp(0.0, (sh - 1) as f64);
        let (y0, wy) = (fy.floor() as usize, fy.fract());
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..tw {
            let fx = ((x as f64 + 0.5) * sw as f64 / tw as f64 - 0.5).clamp(0.0, (sw - 1) as f64);
            let (x0, wx) = (fx.floor() as usize, fx.fract());
            let x1 = (x0 + 1).min(sw - 1);
            let o = ((oy + y) * dw + ox + x) * 4;
            for c in 0..4 {
                let g = |xx: usize, yy: usize| f64::from(src[(yy * sw + xx) * 4 + c]);
                let top = g(x0, y0) * (1.0 - wx) + g(x1, y0) * wx;
                let bot = g(x0, y1) * (1.0 - wx) + g(x1, y1) * wx;
                out[o + c] = (top * (1.0 - wy) + bot * wy).round() as u8;
            }
        }
    }
    out
}

fn yuv(b: u8, g: u8, r: u8) -> (u8, u8, u8) {
    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
    // BT.601 limited range, which every camera consumer assumes for SD/HD webcams.
    let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
    let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
    let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
    (
        y.clamp(0, 255) as u8,
        u.clamp(0, 255) as u8,
        v.clamp(0, 255) as u8,
    )
}

/// BGRA to YUY2 (YUYV 4:2:2), what v4l2loopback and most meeting apps accept. Width must be even.
pub fn bgra_to_yuy2(bgra: &[u8], w: usize, h: usize) -> Vec<u8> {
    assert!(w.is_multiple_of(2) && bgra.len() == w * h * 4);
    let mut out = Vec::with_capacity(w * h * 2);
    for pair in bgra.as_chunks::<8>().0 {
        let (y0, u0, v0) = yuv(pair[0], pair[1], pair[2]);
        let (y1, u1, v1) = yuv(pair[4], pair[5], pair[6]);
        out.extend_from_slice(&[
            y0,
            ((u16::from(u0) + u16::from(u1)) / 2) as u8,
            y1,
            ((u16::from(v0) + u16::from(v1)) / 2) as u8,
        ]);
    }
    out
}

/// BGRA to NV12 (planar Y then interleaved UV at half resolution). Width and height must be even.
pub fn bgra_to_nv12(bgra: &[u8], w: usize, h: usize) -> Vec<u8> {
    assert!(w.is_multiple_of(2) && h.is_multiple_of(2) && bgra.len() == w * h * 4);
    let mut out = vec![0u8; w * h * 3 / 2];
    let (yp, uv) = out.split_at_mut(w * h);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            yp[y * w + x] = yuv(bgra[i], bgra[i + 1], bgra[i + 2]).0;
        }
    }
    for cy in 0..h / 2 {
        for cx in 0..w / 2 {
            let (mut su, mut sv) = (0u32, 0u32);
            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let i = ((cy * 2 + dy) * w + cx * 2 + dx) * 4;
                let (_, u, v) = yuv(bgra[i], bgra[i + 1], bgra[i + 2]);
                su += u32::from(u);
                sv += u32::from(v);
            }
            uv[cy * w + cx * 2] = (su / 4) as u8;
            uv[cy * w + cx * 2 + 1] = (sv / 4) as u8;
        }
    }
    out
}

/// YUY2 back to BGRA, for readback tests of what a camera API returned.
pub fn yuy2_to_bgra(yuy2: &[u8], w: usize, h: usize) -> Vec<u8> {
    assert_eq!(yuy2.len(), w * h * 2);
    let mut out = Vec::with_capacity(w * h * 4);
    for q in yuy2.as_chunks::<4>().0 {
        for y in [q[0], q[2]] {
            out.extend_from_slice(&yuv_to_bgra(y, q[1], q[3]));
        }
    }
    out
}

pub fn yuv_to_bgra(y: u8, u: u8, v: u8) -> [u8; 4] {
    let c = i32::from(y) - 16;
    let (d, e) = (i32::from(u) - 128, i32::from(v) - 128);
    let r = (298 * c + 409 * e + 128) >> 8;
    let g = (298 * c - 100 * d - 208 * e + 128) >> 8;
    let b = (298 * c + 516 * d + 128) >> 8;
    [
        b.clamp(0, 255) as u8,
        g.clamp(0, 255) as u8,
        r.clamp(0, 255) as u8,
        255,
    ]
}

/// NV12 to BGRA, for readback tests.
pub fn nv12_to_bgra(nv: &[u8], w: usize, h: usize) -> Vec<u8> {
    assert_eq!(nv.len(), w * h * 3 / 2);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let i = h * w + (y / 2) * w + (x / 2) * 2;
            out.extend_from_slice(&yuv_to_bgra(nv[y * w + x], nv[i], nv[i + 1]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(n: usize) -> Vec<u8> {
        (0..n * 4).map(|i| (i % 251) as u8).collect()
    }

    #[test]
    fn mirror_twice_is_identity_and_moves_pixels() {
        let (w, h) = (6, 4);
        let orig = px(w * h);
        let mut a = orig.clone();
        mirror_flip(
            &mut a,
            w,
            h,
            Mirror {
                horizontal: true,
                vertical: false,
            },
        );
        assert_eq!(&a[0..4], &orig[(w - 1) * 4..w * 4]);
        mirror_flip(
            &mut a,
            w,
            h,
            Mirror {
                horizontal: true,
                vertical: false,
            },
        );
        assert_eq!(a, orig);
        mirror_flip(
            &mut a,
            w,
            h,
            Mirror {
                horizontal: false,
                vertical: true,
            },
        );
        assert_eq!(&a[0..4], &orig[(h - 1) * w * 4..(h - 1) * w * 4 + 4]);
        mirror_flip(
            &mut a,
            w,
            h,
            Mirror {
                horizontal: false,
                vertical: true,
            },
        );
        assert_eq!(a, orig);
    }

    #[test]
    fn letterbox_keeps_aspect_with_black_bars() {
        let src = vec![200u8; 4 * 2 * 4]; // 4x2
        let out = fit_letterbox(&src, 4, 2, 8, 8);
        assert_eq!(out.len(), 8 * 8 * 4);
        assert_eq!(&out[0..4], &[0, 0, 0, 255]); // top bar
        let mid = (4 * 8 + 4) * 4;
        assert_eq!(&out[mid..mid + 3], &[200, 200, 200]);
        assert_eq!(fit_letterbox(&src, 4, 2, 4, 2), src);
    }

    #[test]
    fn yuv_round_trip_is_close() {
        let (w, h) = (8, 8);
        let mut src = Vec::new();
        for i in 0..w * h {
            let c = [
                [255u8, 0, 0, 255],
                [0, 255, 0, 255],
                [0, 0, 255, 255],
                [128, 128, 128, 255],
            ][(i / 2) % 4];
            src.extend_from_slice(&c);
        }
        let back = yuy2_to_bgra(&bgra_to_yuy2(&src, w, h), w, h);
        let nv = nv12_to_bgra(&bgra_to_nv12(&src, w, h), w, h);
        // flat 2-pixel blocks survive 4:2:2 exactly enough; 4:2:0 over 2x2 blocks differ by rows
        for i in (0..src.len()).step_by(4) {
            for c in 0..3 {
                assert!(
                    src[i + c].abs_diff(back[i + c]) <= 6,
                    "yuy2 px {} c{c}",
                    i / 4
                );
            }
        }
        assert_eq!(nv.len(), src.len());
        // grey survives 4:2:0
        let grey = vec![128u8; 8 * 8 * 4];
        let g = nv12_to_bgra(&bgra_to_nv12(&grey, 8, 8), 8, 8);
        assert!(g.iter().step_by(4).all(|&b| b.abs_diff(128) <= 2));
    }
}
