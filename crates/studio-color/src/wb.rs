//! White-balance estimation: grey world, white patch (max-RGB retinex) and neutral-area search.
//! Gains are linear-light per-channel multipliers normalised so green is 1.

use crate::space::{decode8, linear_to_oklab, luma, Mat3};
use crate::Picture;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WhiteBalance {
    pub gains: [f32; 3],
    /// Fraction of the picture the estimate rested on (1.0 for grey world and white patch).
    pub support: f32,
}

impl WhiteBalance {
    pub fn matrix(&self) -> Mat3 {
        Mat3::diag(self.gains)
    }

    /// Correlated colour temperature (McCamy) of the light that the gains correct away, and the
    /// tint as the log ratio of green to the mean of red and blue (positive is a green cast).
    pub fn illuminant_cct_tint(&self) -> (f32, f32) {
        let ill = [
            1.0 / self.gains[0],
            1.0 / self.gains[1],
            1.0 / self.gains[2],
        ];
        let xyz = crate::space::linear_to_xyz(ill);
        let s = (xyz[0] + xyz[1] + xyz[2]).max(1e-6);
        let (x, y) = (xyz[0] / s, xyz[1] / s);
        let n = (x - 0.3320) / (0.1858 - y);
        let cct = 449.0 * n * n * n + 3525.0 * n * n + 6823.3 * n + 5520.33;
        let tint = (ill[1] / (ill[0] * ill[2]).sqrt()).ln();
        (cct, tint)
    }
}

fn normalise(m: [f32; 3]) -> [f32; 3] {
    let g = m[1].max(1e-6);
    [
        (g / m[0].max(1e-6)).clamp(0.2, 5.0),
        1.0,
        (g / m[2].max(1e-6)).clamp(0.2, 5.0),
    ]
}

/// Grey world: assume the scene averages to grey.
pub fn grey_world(pic: Picture<'_>, stride: u32) -> WhiteBalance {
    let mut sum = [0.0f64; 3];
    let mut n = 0u64;
    for_pixels(pic, stride, |lin| {
        for k in 0..3 {
            sum[k] += f64::from(lin[k]);
        }
        n += 1;
    });
    let n = n.max(1) as f64;
    WhiteBalance {
        gains: normalise([
            (sum[0] / n) as f32,
            (sum[1] / n) as f32,
            (sum[2] / n) as f32,
        ]),
        support: 1.0,
    }
}

/// White patch (max-RGB retinex): the brightest few percent of each channel are taken to be white.
pub fn white_patch(pic: Picture<'_>, stride: u32, top: f32) -> WhiteBalance {
    let mut vals: [Vec<f32>; 3] = [vec![], vec![], vec![]];
    for_pixels(pic, stride, |lin| {
        for k in 0..3 {
            vals[k].push(lin[k]);
        }
    });
    let mut w = [0.0f32; 3];
    for k in 0..3 {
        vals[k].sort_by(|a, b| a.total_cmp(b));
        let n = vals[k].len();
        if n == 0 {
            return WhiteBalance {
                gains: [1.0; 3],
                support: 0.0,
            };
        }
        let from = ((n as f32 * (1.0 - top.clamp(0.001, 1.0))) as usize).min(n - 1);
        let tail = &vals[k][from..];
        w[k] = tail.iter().sum::<f32>() / tail.len() as f32;
    }
    WhiteBalance {
        gains: normalise(w),
        support: 1.0,
    }
}

/// Neutral-area search: start from grey world, then repeatedly average only the pixels that look
/// neutral after the current correction (low OKLab chroma, mid-range light) and re-estimate.
pub fn neutral_areas(pic: Picture<'_>, stride: u32) -> WhiteBalance {
    let mut gains = grey_world(pic, stride).gains;
    let mut support = 0.0;
    for _ in 0..6 {
        let mut sum = [0.0f64; 3];
        let (mut n, mut total) = (0u64, 0u64);
        for_pixels(pic, stride, |lin| {
            total += 1;
            let c = [lin[0] * gains[0], lin[1] * gains[1], lin[2] * gains[2]];
            let l = luma(c);
            if !(0.05..=0.85).contains(&l) {
                return;
            }
            let ok = linear_to_oklab(c);
            if ok[1].hypot(ok[2]) < 0.035 {
                for k in 0..3 {
                    sum[k] += f64::from(lin[k]);
                }
                n += 1;
            }
        });
        if n * 100 < total.max(1) {
            // Too little neutral content: keep the grey-world estimate.
            break;
        }
        support = n as f32 / total.max(1) as f32;
        let nn = n as f64;
        gains = normalise([
            (sum[0] / nn) as f32,
            (sum[1] / nn) as f32,
            (sum[2] / nn) as f32,
        ]);
    }
    WhiteBalance { gains, support }
}

fn for_pixels(pic: Picture<'_>, stride: u32, mut f: impl FnMut([f32; 3])) {
    let stride = stride.max(1);
    let mut y = 0;
    while y < pic.height {
        let mut x = 0;
        while x < pic.width {
            let p = pic.px(x, y);
            f([decode8(p[0]), decode8(p[1]), decode8(p[2])]);
            x += stride;
        }
        y += stride;
    }
}
