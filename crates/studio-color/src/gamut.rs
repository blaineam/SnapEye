//! Working gamuts beyond sRGB/Rec.709: Display P3 and Rec.2020, plus the PQ and HLG curves.
//!
//! The matrices are computed from the published primaries and the D65 white point (not typed in),
//! then checked in tests against the matrices the standards and Apple/ITU documents print.
//! Conversions between gamuts share the D65 white, so no chromatic adaptation is needed.

use crate::space::Mat3;

/// A set of RGB primaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gamut {
    /// sRGB and Rec.709 primaries.
    Rec709,
    /// Display P3 (DCI-P3 primaries with the D65 white).
    DisplayP3,
    /// Rec.2020 / Rec.2100.
    Rec2020,
}

/// CIE xy chromaticities of red, green, blue.
fn primaries(g: Gamut) -> [[f64; 2]; 3] {
    match g {
        Gamut::Rec709 => [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]],
        Gamut::DisplayP3 => [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]],
        Gamut::Rec2020 => [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]],
    }
}

/// D65 white, CIE xy as the standards give it.
const WHITE: [f64; 2] = [0.3127, 0.3290];

type M = [[f64; 3]; 3];

fn inv(m: &M) -> M {
    let d = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let c = |a: usize, b: usize, c: usize, d_: usize| m[a][c] * m[b][d_] - m[a][d_] * m[b][c];
    [
        [c(1, 2, 1, 2) / d, -c(0, 2, 1, 2) / d, c(0, 1, 1, 2) / d],
        [-c(1, 2, 0, 2) / d, c(0, 2, 0, 2) / d, -c(0, 1, 0, 2) / d],
        [c(1, 2, 0, 1) / d, -c(0, 2, 0, 1) / d, c(0, 1, 0, 1) / d],
    ]
}

fn mul(a: &M, b: &M) -> M {
    let mut o = [[0.0; 3]; 3];
    for (i, row) in o.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}

fn rgb_to_xyz_f64(g: Gamut) -> M {
    let p = primaries(g);
    let col = |xy: [f64; 2]| [xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]];
    let (r, gr, b) = (col(p[0]), col(p[1]), col(p[2]));
    let w = col(WHITE);
    let prim: M = [
        [r[0], gr[0], b[0]],
        [r[1], gr[1], b[1]],
        [r[2], gr[2], b[2]],
    ];
    let pi = inv(&prim);
    let s: [f64; 3] = std::array::from_fn(|i| (0..3).map(|k| pi[i][k] * w[k]).sum());
    [
        [r[0] * s[0], gr[0] * s[1], b[0] * s[2]],
        [r[1] * s[0], gr[1] * s[1], b[1] * s[2]],
        [r[2] * s[0], gr[2] * s[1], b[2] * s[2]],
    ]
}

fn to_mat3(m: M) -> Mat3 {
    Mat3(std::array::from_fn(|i| {
        std::array::from_fn(|j| m[i][j] as f32)
    }))
}

/// Linear RGB of this gamut to CIE XYZ (D65).
pub fn to_xyz(g: Gamut) -> Mat3 {
    to_mat3(rgb_to_xyz_f64(g))
}

/// Linear RGB in gamut `from` to linear RGB in gamut `to`. Values outside `to` come out below 0 or
/// above 1; [`clip`] or a gamut-map step decides what to do with them.
pub fn convert(from: Gamut, to: Gamut) -> Mat3 {
    to_mat3(mul(&inv(&rgb_to_xyz_f64(to)), &rgb_to_xyz_f64(from)))
}

/// Clamp to 0..1 per channel (the plainest way to bring a converted colour back into range).
pub fn clip(p: [f32; 3]) -> [f32; 3] {
    p.map(|v| v.clamp(0.0, 1.0))
}

/// Pull an out-of-range colour in toward its own luminance until it fits, keeping hue and
/// brightness better than clipping each channel (so a saturated P3 red does not turn orange).
pub fn compress(p: [f32; 3], lum: [f32; 3]) -> [f32; 3] {
    let y = lum[0] * p[0] + lum[1] * p[1] + lum[2] * p[2];
    let y = y.clamp(0.0, 1.0);
    let mut t = 1.0f32;
    for v in p {
        if v > 1.0 {
            t = t.min((1.0 - y) / (v - y));
        } else if v < 0.0 {
            t = t.min(y / (y - v));
        }
    }
    p.map(|v| (y + (v - y) * t).clamp(0.0, 1.0))
}

/// Rec.2020 transfer (the Rec.709 curve with the 12-bit constants).
pub fn linear_to_rec2020(v: f32) -> f32 {
    let (a, b) = (1.099_296_8f32, 0.018_053_97f32);
    let v = v.clamp(0.0, 1.0);
    if v < b {
        4.5 * v
    } else {
        a * v.powf(0.45) - (a - 1.0)
    }
}

pub fn rec2020_to_linear(v: f32) -> f32 {
    let (a, b) = (1.099_296_8f32, 0.018_053_97f32);
    if v < 4.5 * b {
        v / 4.5
    } else {
        ((v + (a - 1.0)) / a).powf(1.0 / 0.45)
    }
}

const M1: f64 = 2610.0 / 16384.0;
const M2: f64 = 2523.0 / 4096.0 * 128.0;
const C1: f64 = 3424.0 / 4096.0;
const C2: f64 = 2413.0 / 4096.0 * 32.0;
const C3: f64 = 2392.0 / 4096.0 * 32.0;

/// SMPTE ST 2084 (PQ) inverse EOTF: display light as a fraction of 10 000 cd/m2 to the signal 0..1.
pub fn pq_encode(l: f32) -> f32 {
    let y = f64::from(l.clamp(0.0, 1.0)).powf(M1);
    (((C1 + C2 * y) / (1.0 + C3 * y)).powf(M2)) as f32
}

/// PQ signal 0..1 to display light as a fraction of 10 000 cd/m2.
pub fn pq_decode(e: f32) -> f32 {
    let p = f64::from(e.clamp(0.0, 1.0)).powf(1.0 / M2);
    let num = (p - C1).max(0.0);
    (num / (C2 - C3 * p)).powf(1.0 / M1) as f32
}

const HA: f64 = 0.178_832_77;
const HB: f64 = 0.284_668_92;
const HC: f64 = 0.559_910_73;

/// BT.2100 HLG OETF: scene light 0..1 to signal 0..1.
pub fn hlg_encode(e: f32) -> f32 {
    let e = f64::from(e.clamp(0.0, 1.0));
    (if e <= 1.0 / 12.0 {
        (3.0 * e).sqrt()
    } else {
        HA * (12.0 * e - HB).ln() + HC
    }) as f32
}

pub fn hlg_decode(s: f32) -> f32 {
    let s = f64::from(s.clamp(0.0, 1.0));
    (if s <= 0.5 {
        s * s / 3.0
    } else {
        (((s - HC) / HA).exp() + HB) / 12.0
    }) as f32
}
