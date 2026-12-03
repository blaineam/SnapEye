//! ITU-R BS.1770 K-weighting and a gated, sliding loudness estimate for the leveller.
//!
//! Written from the published recommendation (the pre-filter's analogue prototype parameters
//! are in BS.1770-4 annex 1). Cross-checked in the tests against the `ebur128` crate.

use crate::dsp::{Biquad, BiquadCoefs};

/// The BS.1770 two-stage K-weighting filter for any sample rate.
#[derive(Clone, Debug)]
pub struct KWeight {
    shelf: Biquad,
    hp: Biquad,
}

impl KWeight {
    pub fn new(rate: f32) -> Self {
        let fs = rate as f64;
        let (f0, g, q) = (
            1_681.974_450_955_533_f64,
            3.999_843_853_973_347_f64,
            0.707_175_236_955_419_6_f64,
        );
        let k = (std::f64::consts::PI * f0 / fs).tan();
        let vh = 10f64.powf(g / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        let shelf = BiquadCoefs {
            b0: (vh + vb * k / q + k * k) / a0,
            b1: 2.0 * (k * k - vh) / a0,
            b2: (vh - vb * k / q + k * k) / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
        };
        let (f1, q1) = (38.135_470_876_024_44_f64, 0.500_327_037_323_877_3_f64);
        let k1 = (std::f64::consts::PI * f1 / fs).tan();
        let a0 = 1.0 + k1 / q1 + k1 * k1;
        let hp = BiquadCoefs {
            b0: 1.0,
            b1: -2.0,
            b2: 1.0,
            a1: 2.0 * (k1 * k1 - 1.0) / a0,
            a2: (1.0 - k1 / q1 + k1 * k1) / a0,
        };
        KWeight {
            shelf: Biquad::new(shelf),
            hp: Biquad::new(hp),
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.hp.tick(self.shelf.tick(x))
    }
}

/// Loudness in LUFS of a mean-square value (sum over channels, K-weighted).
#[inline]
pub fn lufs_from_power(p: f64) -> f32 {
    if p <= 1e-14 {
        -140.0
    } else {
        (-0.691 + 10.0 * p.log10()) as f32
    }
}

/// 100 ms K-weighted block powers (the BS.1770 gating block step) with a sliding gated mean.
#[derive(Clone, Debug)]
pub struct BlockLoudness {
    k: Vec<KWeight>,
    block_len: usize,
    count: usize,
    acc: f64,
    ring: Vec<f64>,
    filled: usize,
    pos: usize,
    last_block: f64,
}

impl BlockLoudness {
    /// `channels` filters; `window_blocks` blocks of 100 ms are remembered.
    pub fn new(rate: f32, channels: usize, window_blocks: usize) -> Self {
        BlockLoudness {
            k: (0..channels).map(|_| KWeight::new(rate)).collect(),
            block_len: ((rate * 0.1).round() as usize).max(1),
            count: 0,
            acc: 0.0,
            ring: vec![0.0; window_blocks.max(1)],
            filled: 0,
            pos: 0,
            last_block: 0.0,
        }
    }

    /// Feed one frame (one sample per channel). Returns true when a 100 ms block completed.
    #[inline]
    pub fn push_frame(&mut self, frame: &[f32]) -> bool {
        for (f, x) in self.k.iter_mut().zip(frame) {
            let y = f.tick(*x) as f64;
            self.acc += y * y;
        }
        self.count += 1;
        if self.count == self.block_len {
            let p = self.acc / self.block_len as f64;
            self.last_block = p;
            self.ring[self.pos] = p;
            self.pos = (self.pos + 1) % self.ring.len();
            self.filled = (self.filled + 1).min(self.ring.len());
            self.count = 0;
            self.acc = 0.0;
            true
        } else {
            false
        }
    }

    /// Loudness of the most recent 400 ms (momentary), ungated.
    pub fn momentary(&self) -> f32 {
        let n = self.filled.min(4);
        if n == 0 {
            return -140.0;
        }
        let len = self.ring.len();
        let mut s = 0.0;
        for i in 0..n {
            s += self.ring[(self.pos + len - 1 - i) % len];
        }
        lufs_from_power(s / n as f64)
    }

    pub fn last_block_lufs(&self) -> f32 {
        lufs_from_power(self.last_block)
    }

    /// Gated loudness over the whole window, as BS.1770 does it: 400 ms windows stepping 100 ms,
    /// the absolute gate (-70 LUFS), then a relative gate 10 LU below the mean of what passed.
    /// `None` while nothing is loud enough.
    pub fn gated(&self) -> Option<f32> {
        let len = self.ring.len();
        let oldest = if self.filled == len { self.pos } else { 0 };
        let at = |i: usize| self.ring[(oldest + i) % len];
        if self.filled < 4 {
            return None;
        }
        let windows = self.filled - 3;
        let abs_gate = 10f64.powf((-70.0 + 0.691) / 10.0);
        let win = |i: usize| (at(i) + at(i + 1) + at(i + 2) + at(i + 3)) * 0.25;
        let (mut sum, mut n) = (0.0, 0usize);
        for i in 0..windows {
            let p = win(i);
            if p > abs_gate {
                sum += p;
                n += 1;
            }
        }
        if n == 0 {
            return None;
        }
        let rel = sum / n as f64 * 0.1;
        let (mut s2, mut n2) = (0.0, 0usize);
        for i in 0..windows {
            let p = win(i);
            if p > abs_gate && p > rel {
                s2 += p;
                n2 += 1;
            }
        }
        (n2 > 0).then(|| lufs_from_power(s2 / n2 as f64))
    }

    pub fn reset(&mut self) {
        self.filled = 0;
        self.pos = 0;
        self.count = 0;
        self.acc = 0.0;
        self.ring.iter_mut().for_each(|v| *v = 0.0);
    }
}
