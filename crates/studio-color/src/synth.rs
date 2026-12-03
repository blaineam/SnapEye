//! Synthetic cameras and scenes with KNOWN colour errors, for tests (and for the Studio self-test
//! sources). A [`Scene`] is rendered in linear light; a [`CameraModel`] turns it into the 8-bit
//! picture that camera would deliver, errors included.

use crate::chart::{Homography, CLASSIC_SRGB, COLS, ROWS};
use crate::space::{decode8, encode8, luma};

/// A camera's colour behaviour: the error to be removed by matching.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraModel {
    /// Per-channel white balance multipliers (a warm cast is r > 1, b < 1).
    pub wb: [f32; 3],
    /// Exposure offset in stops.
    pub stops: f32,
    /// Power applied to linear light (gamma difference).
    pub gamma: f32,
    /// Black level lift in linear light.
    pub black: f32,
    /// Saturation multiplier about luma.
    pub saturation: f32,
}

impl CameraModel {
    pub const PERFECT: CameraModel = CameraModel {
        wb: [1.0; 3],
        stops: 0.0,
        gamma: 1.0,
        black: 0.0,
        saturation: 1.0,
    };

    pub fn shoot(&self, lin: [f32; 3]) -> [u8; 3] {
        let g = 2f32.powf(self.stops);
        let mut p = [
            lin[0] * self.wb[0] * g,
            lin[1] * self.wb[1] * g,
            lin[2] * self.wb[2] * g,
        ];
        let l = luma(p);
        for v in &mut p {
            *v = l + (*v - l) * self.saturation;
        }
        for v in &mut p {
            *v = (v.max(0.0) + self.black).clamp(0.0, 1.0).powf(self.gamma);
        }
        [encode8(p[0]), encode8(p[1]), encode8(p[2])]
    }
}

/// A scene of flat-ish regions in linear light (so one scene can be shot by several cameras).
#[derive(Clone, Debug)]
pub struct Scene {
    pub width: u32,
    pub height: u32,
    pub linear: Vec<[f32; 3]>,
}

impl Scene {
    /// A varied indoor-ish scene: a graded wall, a grey card, a ramp, and blobs of every chart colour.
    pub fn studio(width: u32, height: u32) -> Scene {
        let mut linear = vec![[0.0f32; 3]; (width * height) as usize];
        let (w, h) = (width as f32, height as f32);
        for y in 0..height {
            for x in 0..width {
                let (u, v) = (x as f32 / w, y as f32 / h);
                // Wall: mild neutral gradient, mostly grey.
                let wall = 0.18 + 0.12 * u * (1.0 - v);
                let mut c = [wall; 3];
                // Floor ramp across the bottom fifth: 0 to 1 in linear steps.
                if v > 0.8 {
                    let r = u.powf(2.0);
                    c = [r; 3];
                }
                // Grey card.
                if (0.05..0.2).contains(&u) && (0.1..0.3).contains(&v) {
                    c = [0.18; 3];
                }
                // Colour blobs, a 6x2 band through the middle.
                if (0.25..0.95).contains(&u) && (0.25..0.55).contains(&v) {
                    let col = ((u - 0.25) / 0.7 * 6.0) as usize % 6;
                    let row = ((v - 0.25) / 0.3 * 2.0) as usize % 2;
                    let p = CLASSIC_SRGB[row * 6 + col];
                    c = [decode8(p[0]), decode8(p[1]), decode8(p[2])];
                }
                linear[(y * width + x) as usize] = c;
            }
        }
        Scene {
            width,
            height,
            linear,
        }
    }

    pub fn shoot(&self, cam: &CameraModel) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.linear.len() * 4);
        for p in &self.linear {
            let e = cam.shoot(*p);
            out.extend_from_slice(&[e[0], e[1], e[2], 255]);
        }
        out
    }
}

/// A picture of the 24-patch chart as a camera sees it, on a mid-grey wall, seen through the
/// projective map `skew` (image points of the chart's four outer corners, clockwise from the top
/// left), as RGBA8.
pub fn chart_picture(
    width: u32,
    height: u32,
    cam: &CameraModel,
    corners: [[f64; 2]; 4],
) -> Vec<u8> {
    // Chart plane: patches are 1x1 with a 0.25 gap; the frame adds 0.25 around.
    let (pw, ph) = (COLS as f64 * 1.25 + 0.25, ROWS as f64 * 1.25 + 0.25);
    let plane = [[0.0, 0.0], [pw, 0.0], [pw, ph], [0.0, ph]];
    let to_img = Homography::from_points(plane, corners).expect("a valid chart placement");
    let to_plane = to_img.inverse().expect("invertible");
    let wall = cam.shoot([0.2; 3]);
    let frame = cam.shoot([decode8(24); 3].map(|v| v));
    let mut out = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let q = to_plane.apply([f64::from(x) + 0.5, f64::from(y) + 0.5]);
            let mut c = wall;
            if (0.0..pw).contains(&q[0]) && (0.0..ph).contains(&q[1]) {
                c = frame;
                let (fx, fy) = (q[0] - 0.25, q[1] - 0.25);
                if fx >= 0.0 && fy >= 0.0 {
                    let (ci, ri) = ((fx / 1.25) as usize, (fy / 1.25) as usize);
                    if ci < COLS
                        && ri < ROWS
                        && fx - ci as f64 * 1.25 < 1.0
                        && fy - ri as f64 * 1.25 < 1.0
                    {
                        let p = CLASSIC_SRGB[ri * COLS + ci];
                        c = cam.shoot([decode8(p[0]), decode8(p[1]), decode8(p[2])]);
                    }
                }
            }
            let i = ((y * width + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    out
}
