//! Matching one camera to a reference: solving the correction from the two pictures, and the
//! [`MatchSession`] that applies it gently (smoothing, a bounded rate, a dead band against noise)
//! and can be locked while the camera is on air.

use crate::cdl::{Cdl, Grade};
use crate::curve::{exposure_contrast, fit_sop, QUANTILES};
use crate::space::{decode8, linear_to_oklab, Mat3};
use crate::stats::Stats;
use crate::wb::{neutral_areas, WhiteBalance};
use crate::Picture;

/// How the target differs from the reference, in the terms a camera's own controls speak.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Analysis {
    /// Per-channel linear multiplier (green = 1) to apply to the target so its white matches the
    /// reference's (a warm target gets red below 1 and blue above 1).
    pub wb_ratio: [f32; 3],
    /// Reference median luma over target median luma, in stops.
    pub exposure_stops: f32,
    pub contrast_ratio: f32,
    pub target_wb: WhiteBalance,
    pub reference_wb: WhiteBalance,
}

pub fn analyse(reference: Picture<'_>, target: Picture<'_>, stride: u32) -> Analysis {
    let (rw, tw) = (
        neutral_areas(reference, stride),
        neutral_areas(target, stride),
    );
    let (rs, ts) = (Stats::of(reference, stride), Stats::of(target, stride));
    let (stops, contrast) = exposure_contrast(&ts, &rs);
    Analysis {
        wb_ratio: [tw.gains[0] / rw.gains[0], 1.0, tw.gains[2] / rw.gains[2]],
        exposure_stops: stops,
        contrast_ratio: contrast,
        target_wb: tw,
        reference_wb: rw,
    }
}

/// The correction parameters: a diagonal white-balance matrix, slope/offset/power per channel
/// and saturation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub wb: [f32; 3],
    pub slope: [f32; 3],
    pub offset: [f32; 3],
    pub power: [f32; 3],
    pub saturation: f32,
}

impl Params {
    pub const IDENTITY: Params = Params {
        wb: [1.0; 3],
        slope: [1.0; 3],
        offset: [0.0; 3],
        power: [1.0; 3],
        saturation: 1.0,
    };

    pub fn grade(&self) -> Grade {
        Grade {
            matrix: Mat3::diag(self.wb),
            cdl: Cdl {
                slope: self.slope,
                offset: self.offset,
                power: self.power,
                saturation: self.saturation,
            },
            lut: None,
        }
    }
}

fn mean_chroma_after(p: Picture<'_>, grade: &Grade, stride: u32) -> f32 {
    let stride = stride.max(1);
    let (mut sum, mut n) = (0.0f64, 0u64);
    let mut y = 0;
    while y < p.height {
        let mut x = 0;
        while x < p.width {
            let px = p.px(x, y);
            let lin = grade.apply_linear([decode8(px[0]), decode8(px[1]), decode8(px[2])]);
            if crate::space::luma(lin) > 0.01 {
                let ok = linear_to_oklab(lin);
                sum += f64::from(ok[1].hypot(ok[2]));
                n += 1;
            }
            x += stride;
        }
        y += stride;
    }
    (sum / n.max(1) as f64) as f32
}

fn subsample(p: Picture<'_>, stride: u32) -> (u32, u32, Vec<u8>) {
    let stride = stride.max(1);
    let (w, h) = (p.width.div_ceil(stride), p.height.div_ceil(stride));
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let q = p.px(x * stride, y * stride);
            out.extend_from_slice(&[q[0], q[1], q[2], 255]);
        }
    }
    (w, h, out)
}

/// Solve the full correction from the two pictures (the same scene, shot by two cameras).
///
/// Order matters: white balance from neutral areas first; then ONE slope/offset/power shared by
/// the three channels, fitted to the luma percentiles of the white-balanced target (luma is not
/// disturbed by a saturation difference, which per-channel percentiles would be); then saturation
/// from the mean chroma, measured after the rest has been applied.
pub fn solve_params(reference: Picture<'_>, target: Picture<'_>, stride: u32) -> Params {
    let a = analyse(reference, target, stride);
    let rs = Stats::of(reference, stride);
    let mut p = Params::IDENTITY;
    p.wb = a.wb_ratio;
    let (tw, th, mut tbuf) = subsample(target, stride);
    p.grade().apply_buffer(&mut tbuf);
    let ts = Stats::of(Picture::new(tw, th, &tbuf), 1);
    let xs: Vec<f32> = QUANTILES
        .iter()
        .map(|&q| crate::space::srgb_to_linear(ts.luma_percentile(q)))
        .collect();
    let ys: Vec<f32> = QUANTILES
        .iter()
        .map(|&q| crate::space::srgb_to_linear(rs.luma_percentile(q)))
        .collect();
    let s = fit_sop(&xs, &ys);
    p.slope = [s.slope; 3];
    p.offset = [s.offset; 3];
    p.power = [s.power; 3];
    let want = rs.mean_chroma.max(1e-4);
    for _ in 0..3 {
        let got = mean_chroma_after(target, &p.grade(), stride.max(2) * 2).max(1e-4);
        p.saturation = (p.saturation * want / got).clamp(0.4, 1.8);
    }
    p
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchState {
    /// No reference yet, or never updated.
    Idle,
    /// Following the reference.
    Tracking,
    /// Held: the grade will not change until unlocked.
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchConfig {
    /// Time constant of the smoothing, seconds.
    pub tau_s: f32,
    /// Largest change per second of a gain-like parameter (natural log).
    pub max_log_rate: f32,
    /// Largest change per second of an offset.
    pub max_offset_rate: f32,
    /// Changes smaller than this (log) are ignored, so noise does not make the picture breathe.
    pub dead_band_log: f32,
    pub dead_band_offset: f32,
    /// A jump of this many stops in the target's median between two updates is a cut or a
    /// camera move, not drift: the update is skipped.
    pub cut_stops: f32,
    /// Subsampling step when measuring pictures.
    pub stride: u32,
}

impl Default for MatchConfig {
    fn default() -> Self {
        MatchConfig {
            tau_s: 1.5,
            max_log_rate: 0.25,
            max_offset_rate: 0.02,
            dead_band_log: 0.004,
            dead_band_offset: 0.002,
            cut_stops: 1.0,
            stride: 2,
        }
    }
}

pub struct MatchSession {
    cfg: MatchConfig,
    state: MatchState,
    cur: Params,
    last_target_luma: Option<f32>,
}

fn ln_step(cur: f32, want: f32, dt: f32, cfg: &MatchConfig) -> f32 {
    let (c, w) = (cur.max(1e-3).ln(), want.max(1e-3).ln());
    let d = w - c;
    if d.abs() < cfg.dead_band_log {
        return cur;
    }
    let k = 1.0 - (-dt / cfg.tau_s.max(1e-3)).exp();
    let step = (d * k).clamp(-cfg.max_log_rate * dt, cfg.max_log_rate * dt);
    (c + step).exp()
}

fn lin_step(cur: f32, want: f32, dt: f32, cfg: &MatchConfig) -> f32 {
    let d = want - cur;
    if d.abs() < cfg.dead_band_offset {
        return cur;
    }
    let k = 1.0 - (-dt / cfg.tau_s.max(1e-3)).exp();
    cur + (d * k).clamp(-cfg.max_offset_rate * dt, cfg.max_offset_rate * dt)
}

impl MatchSession {
    pub fn new(cfg: MatchConfig) -> MatchSession {
        MatchSession {
            cfg,
            state: MatchState::Idle,
            cur: Params::IDENTITY,
            last_target_luma: None,
        }
    }

    pub fn state(&self) -> MatchState {
        self.state
    }

    pub fn params(&self) -> Params {
        self.cur
    }

    pub fn grade(&self) -> Grade {
        self.cur.grade()
    }

    pub fn lock(&mut self) {
        self.state = MatchState::Locked;
    }

    pub fn unlock(&mut self) {
        if self.state == MatchState::Locked {
            self.last_target_luma = None;
            self.state = MatchState::Tracking;
        }
    }

    /// Start again from no correction (and unlocked).
    pub fn reset(&mut self) {
        self.cur = Params::IDENTITY;
        self.state = MatchState::Idle;
        self.last_target_luma = None;
    }

    /// Take over a known grade (for instance a saved one), tracking from there.
    pub fn set_params(&mut self, p: Params) {
        self.cur = p;
        if self.state == MatchState::Idle {
            self.state = MatchState::Tracking;
        }
    }

    /// The largest the grade can change in a second, as a bound tests and the UI can state.
    pub fn max_log_change_per_second(&self) -> f32 {
        self.cfg.max_log_rate
    }

    /// One measurement: the reference and target pictures `dt` seconds after the previous one.
    /// Returns the grade now in force. Does nothing while locked.
    pub fn update(&mut self, reference: Picture<'_>, target: Picture<'_>, dt: f32) -> Grade {
        if self.state == MatchState::Locked {
            return self.cur.grade();
        }
        let ts = Stats::of(target, self.cfg.stride.max(2) * 2);
        let l = ts.luma_percentile(0.5);
        if let Some(prev) = self.last_target_luma {
            let stops = (crate::space::srgb_to_linear(l).max(1e-4)
                / crate::space::srgb_to_linear(prev).max(1e-4))
            .log2()
            .abs();
            if stops > self.cfg.cut_stops {
                self.last_target_luma = Some(l);
                return self.cur.grade();
            }
        }
        self.last_target_luma = Some(l);
        let want = solve_params(reference, target, self.cfg.stride);
        self.state = MatchState::Tracking;
        let c = &self.cfg;
        for k in 0..3 {
            self.cur.wb[k] = ln_step(self.cur.wb[k], want.wb[k], dt, c);
            self.cur.slope[k] = ln_step(self.cur.slope[k], want.slope[k], dt, c);
            self.cur.power[k] = ln_step(self.cur.power[k], want.power[k], dt, c);
            self.cur.offset[k] = lin_step(self.cur.offset[k], want.offset[k], dt, c);
        }
        self.cur.saturation = ln_step(self.cur.saturation, want.saturation, dt, c);
        self.cur.grade()
    }
}

/// Mean CIEDE2000 between two pictures of the same size (looking at every `stride`-th pixel).
/// Pictures of different sizes compare as `f32::INFINITY`.
pub fn mean_delta_e(a: Picture<'_>, b: Picture<'_>, stride: u32) -> f32 {
    if (a.width, a.height) != (b.width, b.height) {
        return f32::INFINITY;
    }
    let stride = stride.max(1);
    let (mut sum, mut n) = (0.0f64, 0u64);
    let mut y = 0;
    while y < a.height {
        let mut x = 0;
        while x < a.width {
            sum += f64::from(crate::space::delta_e_rgb8(a.px(x, y), b.px(x, y)));
            n += 1;
            x += stride;
        }
        y += stride;
    }
    (sum / n.max(1) as f64) as f32
}
