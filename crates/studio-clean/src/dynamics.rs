//! Self-adjusting compressor and the loudness-aware leveller.

use crate::dsp::{coef, slew};
use crate::loudness::BlockLoudness;

const HIST_BINS: usize = 90; // 1 dB bins from -90 dBFS to 0

/// A feed-forward compressor whose threshold, ratio and release follow the feed's own level
/// distribution (a histogram of its short-term level) and crest factor.
pub struct Compressor {
    rate: f32,
    chans: usize,
    pow: f32,
    pow_coef: f32,
    hist: [f32; HIST_BINS],
    hist_decay: f32,
    ctl_count: u32,
    ctl_len: u32,
    ctl_n: u32,
    threshold: f32,
    ratio: f32,
    release_s: f32,
    gain_db: f32,
    strength: f32,
    pub frozen: bool,
    pub learning: bool,
    floor_db: f32,
    peak_env: f32,
    max_down_step: f32,
    max_up_step: f32,
}

impl Compressor {
    pub fn new(rate: f32, chans: usize) -> Self {
        Compressor {
            rate,
            chans,
            pow: 0.0,
            pow_coef: coef(0.02, rate),
            hist: [0.0; HIST_BINS],
            hist_decay: 0.9985,
            ctl_count: 0,
            ctl_len: (rate * 0.01) as u32,
            ctl_n: 0,
            threshold: -30.0,
            ratio: 1.0,
            release_s: 0.4,
            gain_db: 0.0,
            strength: 0.5,
            frozen: false,
            learning: false,
            floor_db: -80.0,
            peak_env: 0.0,
            max_down_step: 60.0 / rate,
            max_up_step: 25.0 / rate,
        }
    }

    pub fn set_strength(&mut self, s: f32) {
        self.strength = s.clamp(0.0, 1.0);
    }

    pub fn gain_reduction_db(&self) -> f32 {
        -self.gain_db
    }

    pub fn ratio(&self) -> f32 {
        self.ratio
    }

    pub fn threshold_db(&self) -> f32 {
        self.threshold
    }

    fn percentile(&self, q: f32) -> f32 {
        let total: f32 = self.hist.iter().sum();
        if total <= 0.0 {
            return -60.0;
        }
        let mut acc = 0.0;
        for (i, &h) in self.hist.iter().enumerate() {
            acc += h;
            if acc >= q * total {
                return i as f32 - 90.0;
            }
        }
        0.0
    }

    /// Returns the linear gain to apply to the whole frame (linked across channels).
    #[inline]
    pub fn gain_for(&mut self, frame: &[f32], enabled: bool) -> f32 {
        let mut p = 0.0f32;
        let mut pk = 0.0f32;
        for &x in &frame[..self.chans] {
            p = p.max(x * x);
            pk = pk.max(x.abs());
        }
        self.pow = self.pow_coef * self.pow + (1.0 - self.pow_coef) * p;
        self.peak_env = pk.max(self.peak_env * 0.9995);
        let lev = 10.0 * (self.pow.max(1e-12)).log10();
        self.ctl_count += 1;
        if self.ctl_count >= self.ctl_len {
            self.ctl_count = 0;
            self.control(lev);
        }
        let want_gr = if enabled && self.ratio > 1.001 {
            let over = lev - self.threshold;
            let knee = 6.0;
            let eff = if over <= -knee / 2.0 {
                0.0
            } else if over < knee / 2.0 {
                (over + knee / 2.0) * (over + knee / 2.0) / (2.0 * knee)
            } else {
                over
            };
            eff * (1.0 - 1.0 / self.ratio)
        } else {
            0.0
        };
        // attack 8 ms, release program-dependent; both through a bounded rate of change
        let target = -want_gr;
        let rel = 1.0 / (self.release_s * self.rate);
        let step_up = (self.max_up_step).min((self.gain_db - target).abs() * rel * 3.0);
        self.gain_db = if target < self.gain_db {
            let a = 1.0 / (0.008 * self.rate);
            slew(
                self.gain_db,
                target,
                ((self.gain_db - target) * a)
                    .min(self.max_down_step)
                    .max(1e-6),
            )
        } else {
            slew(self.gain_db, target, step_up.max(1e-9))
        };
        if self.gain_db > -1e-5 {
            1.0
        } else {
            10f32.powf(self.gain_db / 20.0)
        }
    }

    fn control(&mut self, lev: f32) {
        self.ctl_n += 1;
        if !self.frozen {
            let decay = if self.learning { 0.98 } else { self.hist_decay };
            if lev > self.floor_db + 6.0 && lev > -70.0 {
                for h in self.hist.iter_mut() {
                    *h *= decay;
                }
                let bin = ((lev + 90.0).clamp(0.0, (HIST_BINS - 1) as f32)) as usize;
                self.hist[bin] += 1.0;
            }
            // floor from a slow minimum follower of the level
            self.floor_db = if lev < self.floor_db {
                0.9 * self.floor_db + 0.1 * lev
            } else {
                self.floor_db + 0.002
            };
        }
        if self.ctl_n.is_multiple_of(10) && !self.frozen {
            let total: f32 = self.hist.iter().sum();
            if total > 30.0 {
                let (p30, p50, p90) = (
                    self.percentile(0.3),
                    self.percentile(0.5),
                    self.percentile(0.9),
                );
                let spread = p90 - p30;
                // a narrow distribution is steady material: leave it alone (never pumps it)
                let need = ((spread - 4.0) / 10.0).clamp(0.0, 1.0);
                let max_ratio = 1.0 + 3.5 * (0.3 + 0.7 * self.strength);
                let want_ratio = 1.0 + need * (max_ratio - 1.0);
                let step = if self.learning { 0.5 } else { 0.01 };
                self.ratio = slew(self.ratio, want_ratio, step);
                self.threshold = slew(
                    self.threshold,
                    p50 + 1.0,
                    if self.learning { 1.0 } else { 0.05 },
                );
                let want_rel = 0.12 + 0.5 * (1.0 - need);
                self.release_s = slew(self.release_s, want_rel, 0.005);
            }
        }
    }
}

/// Slow, gated gain towards a loudness target. Feed-forward (it measures its input), with a
/// slow feedback trim from the output so downstream limiting is accounted for.
pub struct Leveller {
    input: BlockLoudness,
    output: BlockLoudness,
    target: f32,
    max_boost: f32,
    max_cut: f32,
    ff_db: f32,
    trim_db: f32,
    gain_db: f32,
    gain_lin: f32,
    ctl_target_db: f32,
    sample_step: f32,
    up_per_block: f32,
    down_per_block: f32,
    locked: bool,
    strength: f32,
    pub frozen: bool,
    pub learning: bool,
    measured: f32,
    chans: usize,
    out_lufs: f32,
    block_len: f32,
    master: bool,
}

impl Leveller {
    pub fn new(rate: f32, chans: usize, target_lufs: f32) -> Self {
        Leveller {
            input: BlockLoudness::new(rate, chans, 100),
            output: BlockLoudness::new(rate, chans, 100),
            target: target_lufs,
            max_boost: 24.0,
            max_cut: 30.0,
            ff_db: 0.0,
            trim_db: 0.0,
            gain_db: 0.0,
            gain_lin: 1.0,
            ctl_target_db: 0.0,
            sample_step: 0.0,
            up_per_block: 0.3,
            down_per_block: 0.6,
            locked: false,
            strength: 0.5,
            frozen: false,
            learning: false,
            measured: -140.0,
            chans,
            out_lufs: -140.0,
            block_len: (rate * 0.1).round().max(1.0),
            master: false,
        }
    }

    pub fn set_target(&mut self, lufs: f32) {
        self.target = lufs;
    }

    pub fn set_strength(&mut self, s: f32) {
        self.strength = s.clamp(0.0, 1.0);
        self.max_boost = if self.master {
            36.0
        } else {
            6.0 + 18.0 * self.strength
        };
    }

    /// The master can lift a quiet programme all the way to a broadcast target.
    pub fn set_master(&mut self, on: bool) {
        self.master = on;
    }

    pub fn gain_db(&self) -> f32 {
        self.gain_db
    }

    pub fn trim_db(&self) -> f32 {
        self.trim_db
    }

    pub fn input_lufs(&self) -> f32 {
        self.measured
    }

    pub fn output_lufs(&self) -> f32 {
        self.out_lufs
    }

    /// Meter the (post-processing) output; used for the trim.
    #[inline]
    pub fn observe_output(&mut self, frame: &[f32]) {
        if self.output.push_frame(&frame[..self.chans]) && !self.frozen {
            if let Some(l) = self.output.gated() {
                self.out_lufs = l;
                if self.locked {
                    let err = self.target - l;
                    self.trim_db =
                        (self.trim_db + (0.01 * err).clamp(-0.02, 0.02)).clamp(-6.0, 6.0);
                }
            }
        }
    }

    /// Meter one input frame and return the gain to apply to it.
    #[inline]
    pub fn gain_for(&mut self, frame: &[f32], enabled: bool) -> f32 {
        if self.input.push_frame(&frame[..self.chans]) {
            self.block_done(enabled);
        }
        self.gain_db += self.sample_step;
        self.gain_lin = if enabled || self.gain_db.abs() > 0.001 {
            10f32.powf(self.gain_db / 20.0)
        } else {
            1.0
        };
        self.gain_lin
    }

    fn block_done(&mut self, enabled: bool) {
        let mut desired = if enabled { self.ctl_target_db } else { 0.0 };
        if enabled && !self.frozen {
            if let Some(l) = self.input.gated() {
                self.measured = l;
                let blk = self.input.last_block_lufs();
                // do not chase a pause: only learn the gain from blocks that carry programme
                if blk > l - 12.0 && l > -55.0 {
                    let want =
                        (self.target - l + self.trim_db).clamp(-self.max_cut, self.max_boost);
                    let (up, down) = if !self.locked || self.learning {
                        (3.0, 3.0)
                    } else {
                        (
                            self.up_per_block * (0.5 + self.strength),
                            self.down_per_block,
                        )
                    };
                    self.ff_db = if want > self.ff_db {
                        (self.ff_db + up).min(want)
                    } else {
                        (self.ff_db - down).max(want)
                    };
                    if (want - self.ff_db).abs() < 0.5 {
                        self.locked = true;
                    }
                }
            }
            desired = self.ff_db;
        } else if enabled {
            desired = self.ff_db;
        }
        self.ctl_target_db = desired;
        // reach the new value over the next block, so gain changes are smooth ramps
        let blocks = self.input_block_len();
        self.sample_step = (desired - self.gain_db) / blocks;
    }

    fn input_block_len(&self) -> f32 {
        self.block_len
    }
}
