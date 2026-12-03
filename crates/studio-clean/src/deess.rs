//! De-esser: splits off the sibilant region, compares it with the voice body and turns it down
//! only while it stands out against that voice's own usual ratio.

use crate::dsp::{coef, lin_to_db, slew, Biquad, BiquadCoefs, Delay};

pub struct DeEsser {
    rate: f32,
    lp_a: Biquad,
    lp_b: Biquad,
    hp_det: Biquad,
    delay: Delay,
    low_delay: Delay,
    hi_env: f32,
    lo_env: f32,
    hi_att: f32,
    hi_rel: f32,
    base: f32,
    base_init: bool,
    gain_db: f32,
    att_step: f32,
    rel_step: f32,
    strength: f32,
    pub frozen: bool,
    pub learning: bool,
}

pub const LOOKAHEAD_S: f32 = 0.001;

impl DeEsser {
    pub fn new(rate: f32) -> Self {
        let fc = 4800.0f32.min(rate * 0.3);
        DeEsser {
            rate,
            lp_a: Biquad::new(BiquadCoefs::lowpass(
                rate,
                fc,
                std::f32::consts::FRAC_1_SQRT_2,
            )),
            lp_b: Biquad::new(BiquadCoefs::lowpass(
                rate,
                fc,
                std::f32::consts::FRAC_1_SQRT_2,
            )),
            hp_det: Biquad::new(BiquadCoefs::highpass(
                rate,
                fc,
                std::f32::consts::FRAC_1_SQRT_2,
            )),
            delay: Delay::new(((rate * LOOKAHEAD_S) as usize).max(1)),
            low_delay: Delay::new(((rate * LOOKAHEAD_S) as usize).max(1)),
            hi_env: 0.0,
            lo_env: 0.0,
            hi_att: coef(0.0006, rate),
            hi_rel: coef(0.015, rate),
            base: -15.0,
            base_init: false,
            gain_db: 0.0,
            att_step: 12.0 / (0.001 * rate),
            rel_step: 12.0 / (0.025 * rate),
            strength: 0.5,
            frozen: false,
            learning: false,
        }
    }

    pub fn latency(&self) -> usize {
        self.delay.len()
    }

    pub fn set_strength(&mut self, s: f32) {
        self.strength = s.clamp(0.0, 1.0);
    }

    pub fn reduction_db(&self) -> f32 {
        -self.gain_db
    }

    #[inline]
    pub fn tick(&mut self, x: f32, enabled: bool) -> f32 {
        let low = self.lp_b.tick(self.lp_a.tick(x));
        let hi_det = self.hp_det.tick(x).abs();
        self.hi_env = if hi_det > self.hi_env {
            self.hi_att * self.hi_env + (1.0 - self.hi_att) * hi_det
        } else {
            self.hi_rel * self.hi_env + (1.0 - self.hi_rel) * hi_det
        };
        self.lo_env = 0.9995 * self.lo_env + 0.0005 * low.abs();
        let hi_db = lin_to_db(self.hi_env);
        let lo_db = lin_to_db(self.lo_env);
        let ratio = hi_db - lo_db;
        let voiced = lo_db > -55.0 && hi_db > -75.0;
        if voiced && !self.frozen {
            if !self.base_init {
                self.base = ratio;
                self.base_init = true;
            } else {
                // follow the median of the voice's own high/low ratio: sibilants are brief
                // excursions above it and never drag it up
                let k = if self.learning { 8.0 } else { 1.0 };
                self.base = slew(self.base, ratio, 3.0 * k / self.rate);
            }
        }
        let thr = 8.0 - 3.0 * self.strength;
        let max_red = 3.0 + 9.0 * self.strength;
        let want = if enabled && voiced && hi_db > -60.0 && self.base_init {
            -((ratio - self.base - thr).max(0.0) * 0.9).min(max_red)
        } else {
            0.0
        };
        self.gain_db = if want < self.gain_db {
            (self.gain_db - self.att_step).max(want)
        } else {
            (self.gain_db + self.rel_step).min(want)
        };
        let d = self.delay.tick(x);
        let dl = self.low_delay.tick(low);
        if self.gain_db > -0.0001 {
            d
        } else {
            // turn down only the part above the split: y = low + g * (x - low)
            dl + 10f32.powf(self.gain_db / 20.0) * (d - dl)
        }
    }
}
