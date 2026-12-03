//! A true-peak limiter: 4x oversampled peak detection (48-tap polyphase, as BS.1770 annex 2
//! describes), look-ahead gain computed as a sliding minimum then smoothed, so that no
//! reconstructed peak passes the ceiling.

use crate::dsp::{db_to_lin, Delay, SlidingMin};

// 4 phases of 33 taps from a 129-tap design centred on a tap, so the phases fall exactly on
// 0, 1/4, 1/2 and 3/4 of a sample.
const TAPS: usize = 129;
const PHASES: usize = 4;
const PER_PHASE: usize = 33;

fn design() -> [[f32; PER_PHASE]; PHASES] {
    let mut h = [0f64; TAPS];
    let mid = (TAPS as f64 - 1.0) / 2.0;
    let mut out = [[0f32; PER_PHASE]; PHASES];
    for (n, v) in h.iter_mut().enumerate() {
        let x = (n as f64 - mid) / PHASES as f64;
        let s = if x == 0.0 {
            1.0
        } else {
            (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
        };
        let t = n as f64 / (TAPS as f64 - 1.0);
        let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * t).cos()
            + 0.08 * (4.0 * std::f64::consts::PI * t).cos();
        *v = s * w;
    }
    for p in 0..PHASES {
        let at = |j: usize| {
            if p + PHASES * j < TAPS {
                h[p + PHASES * j]
            } else {
                0.0
            }
        };
        let sum: f64 = (0..PER_PHASE).map(at).sum();
        for j in 0..PER_PHASE {
            out[p][j] = (at(j) / sum) as f32;
        }
    }
    out
}

pub struct TruePeakLimiter {
    taps: [[f32; PER_PHASE]; PHASES],
    hist: Vec<[f32; PER_PHASE]>,
    chans: usize,
    ceiling: f32,
    tap_bound: f32,
    delay: Vec<Delay>,
    min: SlidingMin,
    box_ring: Vec<f32>,
    box_pos: usize,
    box_sum: f64,
    gain: f32,
    release: f32,
    look: usize,
    /// Deepest gain reduction (linear) seen since the last `take_reduction`.
    deepest: f32,
}

impl TruePeakLimiter {
    pub fn new(rate: f32, chans: usize, ceiling_db: f32) -> Self {
        let b = ((rate * 0.001).round() as usize).max(8);
        let look = b + PER_PHASE;
        let taps = design();
        let tap_bound = taps
            .iter()
            .map(|p| p.iter().map(|v| v.abs()).sum::<f32>())
            .fold(1.0f32, f32::max);
        TruePeakLimiter {
            taps,
            tap_bound,
            hist: vec![[0.0; PER_PHASE]; chans],
            chans,
            // Keep 0.25 dB in hand for the difference between detector and any other meter.
            ceiling: db_to_lin(ceiling_db - 0.25),
            delay: (0..chans).map(|_| Delay::new(look)).collect(),
            min: SlidingMin::new(look + 1),
            box_ring: vec![1.0; b],
            box_pos: 0,
            box_sum: b as f64,
            gain: 1.0,
            release: 1.0 - (-1.0 / (0.12 * rate)).exp(),
            look,
            deepest: 1.0,
        }
    }

    pub fn latency(&self) -> usize {
        self.look
    }

    pub fn set_ceiling_db(&mut self, db: f32) {
        self.ceiling = db_to_lin(db - 0.25);
    }

    /// Smallest gain (linear) applied since the last call, then resets.
    pub fn take_reduction(&mut self) -> f32 {
        let d = self.deepest;
        self.deepest = 1.0;
        d
    }

    /// Limit one frame (one sample per channel) in place; all channels share one gain.
    #[inline]
    pub fn tick(&mut self, frame: &mut [f32]) {
        let mut peak = 0.0f32;
        for c in 0..self.chans {
            let h = &mut self.hist[c];
            h.rotate_right(1);
            h[0] = frame[c];
            peak = peak.max(frame[c].abs());
            // The interpolated value cannot exceed the sum of the taps' magnitudes times the
            // largest recent sample: skip the filters while that bound is under the ceiling.
            let recent = h.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            if recent * self.tap_bound < self.ceiling {
                continue;
            }
            for ph in &self.taps {
                let mut s = 0.0;
                for j in 0..PER_PHASE {
                    s += ph[j] * h[j];
                }
                peak = peak.max(s.abs());
            }
        }
        let g_req = if peak > self.ceiling {
            self.ceiling / peak
        } else {
            1.0
        };
        let gmin = self.min.push(g_req);
        let old = self.box_ring[self.box_pos];
        self.box_ring[self.box_pos] = gmin;
        self.box_pos = (self.box_pos + 1) % self.box_ring.len();
        self.box_sum += gmin as f64 - old as f64;
        let smoothed = (self.box_sum / self.box_ring.len() as f64) as f32;
        let relaxed = self.gain + (1.0 - self.gain) * self.release;
        self.gain = smoothed.min(relaxed).min(1.0);
        if self.gain < self.deepest {
            self.deepest = self.gain;
        }
        for c in 0..self.chans {
            frame[c] = self.delay[c].tick(frame[c]) * self.gain;
        }
    }

    /// Delay only (limiter off): keeps latency identical and the detector state warm and idle.
    #[inline]
    pub fn tick_delay_only(&mut self, frame: &mut [f32]) {
        self.min.push(1.0);
        let old = self.box_ring[self.box_pos];
        self.box_ring[self.box_pos] = 1.0;
        self.box_pos = (self.box_pos + 1) % self.box_ring.len();
        self.box_sum += 1.0 - old as f64;
        self.gain = 1.0;
        for c in 0..self.chans {
            self.hist[c].rotate_right(1);
            self.hist[c][0] = frame[c];
            frame[c] = self.delay[c].tick(frame[c]);
        }
    }
}
