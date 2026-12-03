//! ASC CDL (slope, offset, power, saturation) and the [`Grade`] that Studio applies to a camera:
//! a 3x3 matrix in linear light, then CDL in linear light, then an optional 3D LUT on the encoded
//! result. The GPU colour stage in `studio-video` implements exactly this order.

use crate::lut::Lut3d;
use crate::space::{decode8, encode8, linear_to_srgb, luma, srgb_to_linear, Mat3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cdl {
    pub slope: [f32; 3],
    pub offset: [f32; 3],
    pub power: [f32; 3],
    pub saturation: f32,
}

impl Cdl {
    pub const IDENTITY: Cdl = Cdl {
        slope: [1.0; 3],
        offset: [0.0; 3],
        power: [1.0; 3],
        saturation: 1.0,
    };

    pub fn is_identity(&self) -> bool {
        *self == Cdl::IDENTITY
    }

    /// Apply to linear light. Values are clamped to 0..1 as the ASC definition says.
    pub fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let mut o = [0.0f32; 3];
        for k in 0..3 {
            let v = (p[k] * self.slope[k] + self.offset[k]).clamp(0.0, 1.0);
            o[k] = v.powf(self.power[k]);
        }
        let l = luma(o);
        for v in &mut o {
            *v = (l + (*v - l) * self.saturation).clamp(0.0, 1.0);
        }
        o
    }

    /// Parse the three values of an `.cdl`/`.ccc`-style `<SOPNode>` + `<SatNode>` given as plain
    /// numbers; kept simple: `slope r g b offset r g b power r g b sat s`.
    pub fn parse_text(s: &str) -> Option<Cdl> {
        let t: Vec<&str> = s.split_whitespace().collect();
        let num = |i: usize| t.get(i)?.parse::<f32>().ok();
        if t.len() != 14 || t[0] != "slope" || t[4] != "offset" || t[8] != "power" || t[12] != "sat"
        {
            return None;
        }
        Some(Cdl {
            slope: [num(1)?, num(2)?, num(3)?],
            offset: [num(5)?, num(6)?, num(7)?],
            power: [num(9)?, num(10)?, num(11)?],
            saturation: num(13)?,
        })
    }
}

/// The whole per-camera correction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grade {
    pub matrix: Mat3,
    pub cdl: Cdl,
    pub lut: Option<Lut3d>,
}

impl Default for Grade {
    fn default() -> Self {
        Grade::identity()
    }
}

impl Grade {
    pub fn identity() -> Grade {
        Grade {
            matrix: Mat3::IDENTITY,
            cdl: Cdl::IDENTITY,
            lut: None,
        }
    }

    pub fn is_identity(&self) -> bool {
        self.matrix == Mat3::IDENTITY && self.cdl.is_identity() && self.lut.is_none()
    }

    /// Linear light in, linear light out (the LUT, which works on encoded values, is included).
    pub fn apply_linear(&self, p: [f32; 3]) -> [f32; 3] {
        let m = self.matrix.apply(p);
        let c = self
            .cdl
            .apply([m[0].max(0.0), m[1].max(0.0), m[2].max(0.0)]);
        match &self.lut {
            None => c,
            Some(l) => {
                let e = [
                    linear_to_srgb(c[0]),
                    linear_to_srgb(c[1]),
                    linear_to_srgb(c[2]),
                ];
                let o = l.sample(e);
                [
                    srgb_to_linear(o[0]),
                    srgb_to_linear(o[1]),
                    srgb_to_linear(o[2]),
                ]
            }
        }
    }

    /// Encoded 8-bit in, encoded 8-bit out. The reference the GPU stage is tested against.
    pub fn apply_rgb8(&self, p: [u8; 3]) -> [u8; 3] {
        if self.is_identity() {
            return p;
        }
        let lin = [decode8(p[0]), decode8(p[1]), decode8(p[2])];
        let m = self.matrix.apply(lin);
        let c = self
            .cdl
            .apply([m[0].max(0.0), m[1].max(0.0), m[2].max(0.0)]);
        match &self.lut {
            None => [encode8(c[0]), encode8(c[1]), encode8(c[2])],
            Some(l) => {
                let e = [
                    linear_to_srgb(c[0]),
                    linear_to_srgb(c[1]),
                    linear_to_srgb(c[2]),
                ];
                let o = l.sample(e);
                [
                    (o[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                    (o[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                    (o[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                ]
            }
        }
    }

    /// Apply to an RGBA8 buffer in place (alpha untouched).
    pub fn apply_buffer(&self, rgba: &mut [u8]) {
        if self.is_identity() {
            return;
        }
        for px in rgba.as_chunks_mut::<4>().0 {
            let o = self.apply_rgb8([px[0], px[1], px[2]]);
            px[..3].copy_from_slice(&o);
        }
    }

    /// Bake matrix and CDL (and any LUT already present) into one 3D LUT of `size` points per
    /// side, working on encoded values like a `.cube` file does.
    pub fn bake_lut(&self, size: usize) -> Lut3d {
        Lut3d::from_fn(size, |e| {
            let lin = [
                srgb_to_linear(e[0]),
                srgb_to_linear(e[1]),
                srgb_to_linear(e[2]),
            ];
            let o = self.apply_linear(lin);
            [
                linear_to_srgb(o[0]),
                linear_to_srgb(o[1]),
                linear_to_srgb(o[2]),
            ]
        })
    }
}
