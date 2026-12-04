//! Luma key: make black (or white) transparent, as slides on a black background need.
//! Works on gamma-encoded values, the way the picture is stored.

use serde::{Deserialize, Serialize};

/// Rec. 709 luma of an encoded colour in 0..=1.
pub fn luma709(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LumaKey {
    /// Luma at and below which a pixel is fully transparent.
    pub threshold: f32,
    /// Width of the soft edge above the threshold (0 is a hard key).
    pub softness: f32,
    /// Key out white instead of black.
    #[serde(default)]
    pub invert: bool,
}

impl Default for LumaKey {
    fn default() -> Self {
        LumaKey {
            threshold: 0.05,
            softness: 0.1,
            invert: false,
        }
    }
}

impl LumaKey {
    /// Opacity (0..=1) for a pixel of the given luma.
    pub fn alpha(&self, luma: f32) -> f32 {
        let l = if self.invert { 1.0 - luma } else { luma };
        let a = if self.softness <= 0.0 {
            if l > self.threshold {
                1.0
            } else {
                0.0
            }
        } else {
            let t = ((l - self.threshold) / self.softness).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        a.clamp(0.0, 1.0)
    }

    /// Apply the key to one straight-alpha RGBA8 pixel.
    pub fn key_rgba8(&self, px: [u8; 4]) -> [u8; 4] {
        let l = luma709(
            px[0] as f32 / 255.0,
            px[1] as f32 / 255.0,
            px[2] as f32 / 255.0,
        );
        let a = (px[3] as f32 * self.alpha(l)).round().clamp(0.0, 255.0) as u8;
        [px[0], px[1], px[2], a]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_goes_and_white_stays() {
        let k = LumaKey::default();
        assert_eq!(k.key_rgba8([0, 0, 0, 255])[3], 0);
        assert_eq!(k.key_rgba8([255, 255, 255, 255])[3], 255);
    }

    #[test]
    fn hard_key_is_a_step() {
        let k = LumaKey {
            threshold: 0.5,
            softness: 0.0,
            invert: false,
        };
        assert_eq!(k.alpha(0.5), 0.0);
        assert_eq!(k.alpha(0.51), 1.0);
    }

    #[test]
    fn soft_edge_is_monotone() {
        let k = LumaKey {
            threshold: 0.2,
            softness: 0.3,
            invert: false,
        };
        let mut last = -1.0;
        for i in 0..=100 {
            let a = k.alpha(i as f32 / 100.0);
            assert!(a >= last);
            last = a;
        }
        assert_eq!(k.alpha(0.2), 0.0);
        assert_eq!(k.alpha(0.5), 1.0);
    }

    #[test]
    fn invert_keys_white() {
        let k = LumaKey {
            invert: true,
            ..LumaKey::default()
        };
        assert_eq!(k.key_rgba8([255, 255, 255, 255])[3], 0);
        assert_eq!(k.key_rgba8([0, 0, 0, 255])[3], 255);
    }

    #[test]
    fn existing_transparency_is_kept() {
        let k = LumaKey::default();
        assert_eq!(k.key_rgba8([255, 255, 255, 100])[3], 100);
    }
}
