//! Per-channel tone matching: histogram (distribution) matching into a monotone curve, and a
//! compact slope/offset/power fit from percentiles, plus exposure and contrast matching.

use crate::lut::Lut3d;
use crate::space::{linear_to_srgb, srgb_to_linear};
use crate::stats::Stats;

pub const QUANTILES: [f32; 7] = [0.02, 0.1, 0.25, 0.5, 0.75, 0.9, 0.98];

/// A monotone map from encoded value (index / 255) to encoded value.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve(pub Vec<f32>);

impl Curve {
    pub fn identity() -> Curve {
        Curve((0..256).map(|i| i as f32 / 255.0).collect())
    }

    pub fn eval(&self, v: f32) -> f32 {
        let x = v.clamp(0.0, 1.0) * 255.0;
        let i = (x.floor() as usize).min(254);
        let f = x - i as f32;
        self.0[i] * (1.0 - f) + self.0[i + 1] * f
    }
}

/// Classic histogram matching: the curve that makes `src`'s distribution look like `reference`'s,
/// smoothed with a box of `smooth` bins either side and forced monotone.
pub fn match_histograms(src: &[u32], reference: &[u32], smooth: usize) -> Curve {
    let cdf = |h: &[u32]| {
        let total: f64 = h.iter().map(|&c| f64::from(c)).sum::<f64>().max(1.0);
        let mut acc = 0.0;
        h.iter()
            .map(|&c| {
                acc += f64::from(c);
                acc / total
            })
            .collect::<Vec<f64>>()
    };
    let (cs, cr) = (cdf(src), cdf(reference));
    let mut out = vec![0.0f32; 256];
    let mut j = 0usize;
    for i in 0..256 {
        while j < 255 && cr[j] < cs[i] {
            j += 1;
        }
        out[i] = j as f32 / 255.0;
    }
    // Smooth, then pin the ends and force monotone.
    let mut sm = out.clone();
    for (i, s) in sm.iter_mut().enumerate() {
        let (a, b) = (i.saturating_sub(smooth), (i + smooth).min(255));
        *s = out[a..=b].iter().sum::<f32>() / (b - a + 1) as f32;
    }
    let mut last = 0.0f32;
    for s in &mut sm {
        *s = s.max(last);
        last = *s;
    }
    Curve(sm)
}

impl Lut3d {
    /// A LUT that applies one curve per channel.
    pub fn from_curves(size: usize, c: [&Curve; 3]) -> Lut3d {
        Lut3d::from_fn(size, |p| {
            [c[0].eval(p[0]), c[1].eval(p[1]), c[2].eval(p[2])]
        })
    }
}

/// Fitted slope, offset, power for one channel (linear light).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sop {
    pub slope: f32,
    pub offset: f32,
    pub power: f32,
}

/// Fit `out = (slope * in + offset) ^ power` through paired linear-light samples `src[i] -> dst[i]`.
/// For each power the slope and offset are an exact linear least squares on `dst^(1/power)`; the
/// power is the best of a fine search.
pub fn fit_sop(src: &[f32], dst: &[f32]) -> Sop {
    let fit_for = |p: f32| -> (Sop, f32) {
        let n = src.len() as f32;
        let y: Vec<f32> = dst.iter().map(|d| d.max(0.0).powf(1.0 / p)).collect();
        let (sx, sy) = (src.iter().sum::<f32>(), y.iter().sum::<f32>());
        let sxx: f32 = src.iter().map(|x| x * x).sum();
        let sxy: f32 = src.iter().zip(&y).map(|(x, y)| x * y).sum();
        let den = n * sxx - sx * sx;
        let slope = if den.abs() < 1e-9 {
            1.0
        } else {
            ((n * sxy - sx * sy) / den).clamp(0.1, 8.0)
        };
        let offset = ((sy - slope * sx) / n).clamp(-0.5, 0.5);
        let err: f32 = src
            .iter()
            .zip(dst)
            .map(|(x, d)| {
                let m = (slope * x + offset).clamp(0.0, 1.0).powf(p);
                (m - d) * (m - d)
            })
            .sum();
        (
            Sop {
                slope,
                offset,
                power: p,
            },
            err,
        )
    };
    let mut best = fit_for(1.0);
    let mut p = 0.5f32;
    while p <= 2.0 {
        let c = fit_for(p);
        if c.1 < best.1 {
            best = c;
        }
        p += 0.05;
    }
    let centre = best.0.power;
    let mut p = (centre - 0.05).max(0.4);
    while p <= centre + 0.05 {
        let c = fit_for(p);
        if c.1 < best.1 {
            best = c;
        }
        p += 0.005;
    }
    best.0
}

/// Fit one channel's slope/offset/power so `src` stats match `reference` stats, using percentiles.
pub fn fit_channel(src: &Stats, reference: &Stats, channel: usize) -> Sop {
    let xs: Vec<f32> = QUANTILES
        .iter()
        .map(|&q| src.percentile_linear(channel, q))
        .collect();
    let ys: Vec<f32> = QUANTILES
        .iter()
        .map(|&q| reference.percentile_linear(channel, q))
        .collect();
    fit_sop(&xs, &ys)
}

/// Exposure and contrast difference between two feeds from their luma percentiles: how many
/// stops brighter the reference's median is, and the ratio of its p5..p95 span (in encoded
/// luma) to ours.
pub fn exposure_contrast(src: &Stats, reference: &Stats) -> (f32, f32) {
    let m = |s: &Stats| srgb_to_linear(s.luma_percentile(0.5)).max(1e-4);
    let stops = (m(reference) / m(src)).log2();
    let span = |s: &Stats| (s.luma_percentile(0.95) - s.luma_percentile(0.05)).max(1e-3);
    (stops, span(reference) / span(src))
}

/// Encoded value after applying a gain of `stops` in linear light.
pub fn apply_stops(encoded: f32, stops: f32) -> f32 {
    linear_to_srgb(srgb_to_linear(encoded) * 2f32.powf(stops))
}
