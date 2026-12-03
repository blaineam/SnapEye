//! Small shared building blocks: biquads, dB helpers, smoothing, a delay line.

use serde::{Deserialize, Serialize};

pub const DB_FLOOR: f32 = -120.0;

#[inline]
pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[inline]
pub fn lin_to_db(x: f32) -> f32 {
    if x <= 1e-6 {
        DB_FLOOR
    } else {
        20.0 * x.log10()
    }
}

#[inline]
pub fn pow_to_db(p: f32) -> f32 {
    if p <= 1e-12 {
        DB_FLOOR
    } else {
        10.0 * p.log10()
    }
}

/// Flush values that would become denormal to zero.
#[inline]
pub fn flush(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

/// Replace NaN/inf and clamp to a sane range so no input can poison the state.
#[inline]
pub fn sanitize(x: f32) -> f32 {
    if x.is_finite() {
        if x.abs() < 1e-20 {
            0.0
        } else {
            x.clamp(-1000.0, 1000.0)
        }
    } else {
        0.0
    }
}

/// Move `current` toward `target` by at most `max_step`.
#[inline]
pub fn slew(current: f32, target: f32, max_step: f32) -> f32 {
    current + (target - current).clamp(-max_step, max_step)
}

/// One-pole smoothing coefficient for a time constant in seconds at `rate` Hz per step.
#[inline]
pub fn coef(time_s: f32, steps_per_s: f32) -> f32 {
    if time_s <= 0.0 {
        0.0
    } else {
        (-1.0 / (time_s * steps_per_s)).exp()
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BiquadCoefs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl BiquadCoefs {
    pub const IDENTITY: BiquadCoefs = BiquadCoefs {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    fn norm(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        BiquadCoefs {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    pub fn notch(rate: f32, f: f32, q: f32) -> Self {
        let w = 2.0 * std::f64::consts::PI * f as f64 / rate as f64;
        let alpha = w.sin() / (2.0 * q as f64);
        let c = w.cos();
        Self::norm(1.0, -2.0 * c, 1.0, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }

    pub fn lowpass(rate: f32, f: f32, q: f32) -> Self {
        let w = 2.0 * std::f64::consts::PI * f as f64 / rate as f64;
        let alpha = w.sin() / (2.0 * q as f64);
        let c = w.cos();
        Self::norm(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    pub fn highpass(rate: f32, f: f32, q: f32) -> Self {
        let w = 2.0 * std::f64::consts::PI * f as f64 / rate as f64;
        let alpha = w.sin() / (2.0 * q as f64);
        let c = w.cos();
        Self::norm(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    pub fn bandpass(rate: f32, f: f32, q: f32) -> Self {
        let w = 2.0 * std::f64::consts::PI * f as f64 / rate as f64;
        let alpha = w.sin() / (2.0 * q as f64);
        let c = w.cos();
        Self::norm(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * c, 1.0 - alpha)
    }
}

/// Direct form II transposed, in f64 so low-frequency filters stay accurate.
#[derive(Clone, Debug, Default)]
pub struct Biquad {
    pub c: BiquadCoefs,
    z1: f64,
    z2: f64,
}

impl Biquad {
    pub fn new(c: BiquadCoefs) -> Self {
        Biquad {
            c,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.c.b0 * x + self.z1;
        self.z1 = self.c.b1 * x - self.c.a1 * y + self.z2;
        self.z2 = self.c.b2 * x - self.c.a2 * y;
        if self.z1.abs() < 1e-30 {
            self.z1 = 0.0;
        }
        if self.z2.abs() < 1e-30 {
            self.z2 = 0.0;
        }
        y as f32
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// A fixed delay line (allocated once).
#[derive(Clone, Debug)]
pub struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    pub fn new(samples: usize) -> Self {
        Delay {
            buf: vec![0.0; samples.max(1)],
            pos: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Push a sample and get the one from `len()` samples ago.
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let out = self.buf[self.pos];
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        out
    }
}

/// Sliding-window minimum over the last `w` values (monotonic deque in a fixed ring).
#[derive(Clone, Debug)]
pub struct SlidingMin {
    vals: Vec<f32>,
    idx: Vec<u64>,
    head: usize,
    len: usize,
    t: u64,
    w: u64,
}

impl SlidingMin {
    pub fn new(window: usize) -> Self {
        let cap = window + 2;
        SlidingMin {
            vals: vec![0.0; cap],
            idx: vec![0; cap],
            head: 0,
            len: 0,
            t: 0,
            w: window as u64,
        }
    }

    pub fn push(&mut self, v: f32) -> f32 {
        let cap = self.vals.len();
        while self.len > 0 {
            let last = (self.head + self.len - 1) % cap;
            if self.vals[last] >= v {
                self.len -= 1;
            } else {
                break;
            }
        }
        let at = (self.head + self.len) % cap;
        self.vals[at] = v;
        self.idx[at] = self.t;
        self.len += 1;
        while self.idx[self.head] + self.w <= self.t {
            self.head = (self.head + 1) % cap;
            self.len -= 1;
        }
        self.t += 1;
        self.vals[self.head]
    }
}
