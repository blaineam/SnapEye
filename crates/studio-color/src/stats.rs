//! Histograms, percentiles and means of a picture: what a feed "looks like" to the matcher.

use crate::space::{decode8, linear_to_oklab, luma, srgb_to_linear};
use crate::Picture;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub count: u64,
    /// Per channel (R, G, B) histogram of encoded values.
    pub hist: [Vec<u32>; 3],
    /// Histogram of encoded luma (Rec.709 weights on linear light, re-encoded).
    pub luma_hist: Vec<u32>,
    /// Mean linear light per channel.
    pub mean_lin: [f32; 3],
    /// Mean OKLab chroma (colourfulness) over pixels that are not near black.
    pub mean_chroma: f32,
}

impl Stats {
    /// Statistics of the whole picture, looking at every `stride`-th pixel in each direction.
    pub fn of(pic: Picture<'_>, stride: u32) -> Stats {
        Self::of_region(pic, [0, 0, pic.width, pic.height], stride)
    }

    /// Statistics of the box `[x, y, w, h]`.
    pub fn of_region(pic: Picture<'_>, r: [u32; 4], stride: u32) -> Stats {
        let stride = stride.max(1);
        let mut hist = [vec![0u32; 256], vec![0u32; 256], vec![0u32; 256]];
        let mut luma_hist = vec![0u32; 256];
        let mut sum = [0.0f64; 3];
        let (mut csum, mut cn, mut n) = (0.0f64, 0u64, 0u64);
        let (x1, y1) = ((r[0] + r[2]).min(pic.width), (r[1] + r[3]).min(pic.height));
        let mut y = r[1];
        while y < y1 {
            let mut x = r[0];
            while x < x1 {
                let p = pic.px(x, y);
                let lin = [decode8(p[0]), decode8(p[1]), decode8(p[2])];
                for k in 0..3 {
                    hist[k][p[k] as usize] += 1;
                    sum[k] += f64::from(lin[k]);
                }
                let l = luma(lin);
                let le = (crate::space::linear_to_srgb(l) * 255.0 + 0.5) as usize;
                luma_hist[le.min(255)] += 1;
                if l > 0.01 {
                    let ok = linear_to_oklab(lin);
                    csum += f64::from(ok[1].hypot(ok[2]));
                    cn += 1;
                }
                n += 1;
                x += stride;
            }
            y += stride;
        }
        let nn = n.max(1) as f64;
        Stats {
            count: n,
            hist,
            luma_hist,
            mean_lin: [
                (sum[0] / nn) as f32,
                (sum[1] / nn) as f32,
                (sum[2] / nn) as f32,
            ],
            mean_chroma: (csum / cn.max(1) as f64) as f32,
        }
    }

    /// The encoded value (0..1) below which `p` (0..1) of the channel's pixels fall.
    pub fn percentile(&self, channel: usize, p: f32) -> f32 {
        percentile_of(&self.hist[channel], p)
    }

    pub fn luma_percentile(&self, p: f32) -> f32 {
        percentile_of(&self.luma_hist, p)
    }

    /// As `percentile`, in linear light.
    pub fn percentile_linear(&self, channel: usize, p: f32) -> f32 {
        srgb_to_linear(self.percentile(channel, p))
    }

    pub fn mean_luma(&self) -> f32 {
        luma(self.mean_lin)
    }
}

/// Interpolated percentile of a 256-bin histogram, as 0..1.
pub fn percentile_of(hist: &[u32], p: f32) -> f32 {
    let total: u64 = hist.iter().map(|&c| u64::from(c)).sum();
    if total == 0 {
        return 0.0;
    }
    let target = f64::from(p.clamp(0.0, 1.0)) * total as f64;
    let mut acc = 0.0f64;
    for (i, &c) in hist.iter().enumerate() {
        let c = f64::from(c);
        if acc + c >= target && c > 0.0 {
            let frac = ((target - acc) / c).clamp(0.0, 1.0);
            return ((i as f64 + frac - 0.5).clamp(0.0, 255.0) / 255.0) as f32;
        }
        acc += c;
    }
    1.0
}
