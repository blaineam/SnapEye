//! Gate/expander that follows the noise floor, with look-ahead so word starts are never chopped.

use crate::dsp::{coef, lin_to_db, Delay};

pub struct Gate {
    delay: Delay,
    env: f32,
    env_att: f32,
    env_rel: f32,
    floor_db: f32,
    blk_min: f32,
    blk_n: u32,
    blk_len: u32,
    mins: [f32; 200],
    mins_pos: usize,
    mins_filled: usize,
    open: bool,
    hold: u32,
    hold_len: u32,
    gain_db: f32,
    att_step: f32,
    rel_step: f32,
    strength: f32,
    pub frozen: bool,
    pub learning: bool,
    seen: u32,
}

pub const LOOKAHEAD_S: f32 = 0.005;

impl Gate {
    pub fn new(rate: f32) -> Self {
        Gate {
            delay: Delay::new((rate * LOOKAHEAD_S) as usize),
            env: 0.0,
            env_att: coef(0.0005, rate),
            env_rel: coef(0.006, rate),
            floor_db: -90.0,
            blk_min: 0.0,
            blk_n: 0,
            blk_len: (rate * 0.01) as u32,
            mins: [0.0; 200],
            mins_pos: 0,
            mins_filled: 0,
            open: false,
            hold: 0,
            hold_len: (0.03 * rate) as u32,
            gain_db: 0.0,
            att_step: 80.0 / (0.002 * rate),
            rel_step: 20.0 / (0.04 * rate),
            strength: 0.5,
            frozen: false,
            learning: false,
            seen: 0,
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

    pub fn floor_db(&self) -> f32 {
        self.floor_db
    }

    /// `x` is the live sample; the returned sample is `LOOKAHEAD_S` late. `enabled` false makes
    /// it a plain delay (the gain relaxes to unity) so latency never changes.
    #[inline]
    pub fn tick(&mut self, x: f32, enabled: bool) -> f32 {
        let a = x.abs();
        self.env = if a > self.env {
            self.env_att * self.env + (1.0 - self.env_att) * a
        } else {
            self.env_rel * self.env + (1.0 - self.env_rel) * a
        };
        let env_db = lin_to_db(self.env);
        self.seen = self.seen.saturating_add(1);
        // noise floor: the quietest 10 ms seen in the last two seconds (a pause always comes)
        self.blk_min = if self.blk_n == 0 {
            env_db
        } else {
            self.blk_min.min(env_db)
        };
        self.blk_n += 1;
        if self.blk_n >= self.blk_len {
            self.blk_n = 0;
            if !self.frozen {
                self.mins[self.mins_pos] = self.blk_min;
                self.mins_pos = (self.mins_pos + 1) % 200;
                self.mins_filled = (self.mins_filled + 1).min(200);
                let used = if self.learning {
                    self.mins_filled.min(40)
                } else {
                    self.mins_filled
                };
                let mut lo = f32::MAX;
                for i in 0..used {
                    lo = lo.min(self.mins[(self.mins_pos + 200 - 1 - i) % 200]);
                }
                self.floor_db = lo + 1.0;
            }
        }
        let margin = 5.0 + 8.0 * self.strength;
        let open_at = self.floor_db + margin;
        let close_at = open_at - 3.0;
        if env_db > open_at {
            self.open = true;
            self.hold = self.hold_len;
        } else if env_db < close_at {
            if self.hold > 0 {
                self.hold -= 1;
            } else {
                self.open = false;
            }
        }
        let max_red = 4.0 + 26.0 * self.strength;
        let want = if !enabled || self.open {
            0.0
        } else {
            -((open_at - env_db) * 2.0).clamp(3.0_f32.min(max_red), max_red)
        };
        self.gain_db = if want < self.gain_db {
            (self.gain_db - self.rel_step).max(want)
        } else {
            (self.gain_db + self.att_step).min(want)
        };
        let d = self.delay.tick(x);
        if self.gain_db > -0.0001 {
            d
        } else {
            d * 10f32.powf(self.gain_db / 20.0)
        }
    }
}
