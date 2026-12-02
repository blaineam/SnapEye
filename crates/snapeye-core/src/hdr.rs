//! Turning HDR (scRGB, 16-bit float) captures into ordinary SDR pixels.
//!
//! On an HDR display Windows composes in linear scRGB where 1.0 is 80 nits and
//! values above it are brighter than SDR white. Desktop and window content is
//! drawn at the user's "SDR content brightness" (for example 240 nits, i.e.
//! 3.0 in scRGB). To make a normal screenshot that looks as it did on screen
//! we scale so SDR white is 1.0, roll highlights off smoothly rather than
//! clipping them, and encode as sRGB.

/// IEEE half-precision to f32 (the standard library's `f16` is not stable).
pub fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1F);
    let frac = f32::from(h & 0x3FF);
    match exp {
        0 => sign * frac * 2f32.powi(-24), // zero and subnormals
        31 => {
            if frac == 0.0 {
                sign * f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => sign * (1.0 + frac / 1024.0) * 2f32.powi(exp - 15),
    }
}

/// Fit linear RGB (1.0 = SDR white) into the displayable range. Anything at or
/// below SDR white is left exactly as it is, so ordinary desktop content comes
/// out identical to an SDR capture. Brighter highlights are scaled down as a
/// whole (all three channels by the same factor) so their colour doesn't shift
/// the way per-channel clipping would shift it.
pub fn tonemap_rgb(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    // NaN becomes 0; infinities are bounded so the division below stays finite.
    let clean = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0e4) };
    let (r, g, b) = (clean(r), clean(g), clean(b));
    let peak = r.max(g).max(b);
    if peak > 1.0 {
        (r / peak, g / peak, b / peak)
    } else {
        (r, g, b)
    }
}

pub fn linear_to_srgb8(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let s = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

/// Convert rows of `R16G16B16A16_FLOAT` scRGB into tightly packed BGRA8.
/// `row_pitch` is the source stride in bytes; `sdr_white_nits` is the display's
/// SDR content brightness.
pub fn scrgb_to_bgra8(
    src: &[u8],
    width: usize,
    height: usize,
    row_pitch: usize,
    sdr_white_nits: f32,
) -> Vec<u8> {
    let scale = 80.0 / sdr_white_nits.max(1.0);
    let mut out = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let row = &src[y * row_pitch..y * row_pitch + width * 8];
        for px in row.as_chunks::<8>().0 {
            let ch = |i: usize| half_to_f32(u16::from_le_bytes([px[i * 2], px[i * 2 + 1]])) * scale;
            let (r, g, b) = tonemap_rgb(ch(0), ch(1), ch(2));
            out.extend_from_slice(&[
                linear_to_srgb8(b),
                linear_to_srgb8(g),
                linear_to_srgb8(r),
                255,
            ]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn half(v: f32) -> [u8; 2] {
        // Test-only encoder for the few values used below.
        let bits: u16 = match v {
            0.0 => 0x0000,
            0.5 => 0x3800,
            1.0 => 0x3C00,
            1.5 => 0x3E00,
            2.0 => 0x4000,
            3.0 => 0x4200,
            12.0 => 0x4A00,
            -1.0 => 0xBC00,
            _ => panic!("add {v}"),
        };
        bits.to_le_bytes()
    }

    #[test]
    fn halves_decode() {
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x3C00), 1.0);
        assert_eq!(half_to_f32(0x4000), 2.0);
        assert_eq!(half_to_f32(0xBC00), -1.0);
        assert_eq!(half_to_f32(0x3800), 0.5);
        assert!(half_to_f32(0x7C00).is_infinite());
        assert!(half_to_f32(0x7E00).is_nan());
        assert!(half_to_f32(0x0001) > 0.0, "subnormal");
    }

    #[test]
    fn tonemap_leaves_sdr_alone_and_scales_highlights_by_one_factor() {
        assert_eq!(tonemap_rgb(0.2, 0.7, 1.0), (0.2, 0.7, 1.0));
        let (r, g, b) = tonemap_rgb(8.0, 4.0, 2.0);
        assert_eq!((r, g, b), (1.0, 0.5, 0.25), "ratios between channels kept");
        assert_eq!(tonemap_rgb(f32::NAN, -2.0, 0.5), (0.0, 0.0, 0.5));
        let (r, g, _) = tonemap_rgb(f32::INFINITY, 1.0, 0.0);
        assert!(r <= 1.0 && g <= 1.0 && r.is_finite());
    }

    #[test]
    fn srgb_encoding_anchors() {
        assert_eq!(linear_to_srgb8(0.0), 0);
        assert_eq!(linear_to_srgb8(1.0), 255);
        assert_eq!(linear_to_srgb8(0.5), 188);
        assert_eq!(linear_to_srgb8(2.0), 255, "clamped");
    }

    fn px(values: [f32; 3], white: f32) -> [u8; 4] {
        // One pixel, R G B A as halves.
        let mut src = Vec::new();
        for v in values {
            src.extend_from_slice(&half(v));
        }
        src.extend_from_slice(&half(1.0));
        let out = scrgb_to_bgra8(&src, 1, 1, 8, white);
        [out[0], out[1], out[2], out[3]]
    }

    #[test]
    fn sdr_white_stays_white_at_any_brightness_setting() {
        // 80 nits: 1.0 is SDR white. 240 nits: 3.0 is.
        assert_eq!(px([1.0, 1.0, 1.0], 80.0), [255, 255, 255, 255]);
        assert_eq!(px([3.0, 3.0, 3.0], 240.0), [255, 255, 255, 255]);
    }

    #[test]
    fn mid_grey_follows_the_brightness_setting() {
        // Half of SDR white is sRGB 188 however bright the display's SDR white is.
        assert_eq!(px([0.5, 0.5, 0.5], 80.0), [188, 188, 188, 255]);
        assert_eq!(px([1.5, 1.5, 1.5], 240.0), [188, 188, 188, 255]);
    }

    #[test]
    fn highlights_roll_off_instead_of_clipping_colour() {
        let hot = px([12.0, 3.0, 0.0], 80.0); // bright orange, far above SDR white
        assert_eq!(hot[2], 255, "red at full");
        assert_eq!(
            hot[1],
            linear_to_srgb8(0.25),
            "green keeps its ratio to red, so the hue is orange"
        );
        assert_eq!(hot[0], 0);
    }

    #[test]
    fn negative_wide_gamut_values_clamp_to_zero() {
        assert_eq!(px([-1.0, 0.5, 0.5], 80.0)[2], 0);
    }

    #[test]
    fn row_pitch_is_respected() {
        // Two 1-pixel rows with 8 bytes of padding after each.
        let mut src = Vec::new();
        for white in [1.0f32, 0.0] {
            for _ in 0..3 {
                src.extend_from_slice(&half(white));
            }
            src.extend_from_slice(&half(1.0));
            src.extend_from_slice(&[0xFF; 8]); // padding
        }
        let out = scrgb_to_bgra8(&src, 1, 2, 16, 80.0);
        assert_eq!(&out[0..4], &[255, 255, 255, 255]);
        assert_eq!(&out[4..8], &[0, 0, 0, 255]);
    }
}
