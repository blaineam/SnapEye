//! Auto-ducking (music under speech) and the mic-to-mic masking pass.

use crate::dsp::{coef, db_to_lin, lin_to_db, slew, Biquad, BiquadCoefs};

/// Lowers a music feed while speech is present on a key feed.
pub struct Ducker {
    rate: f32,
    bp_hp: Biquad,
    bp_lp: Biquad,
    env: f32,
    env_att: f32,
    env_rel: f32,
    floor_db: f32,
    fall: f32,
    active: bool,
    hold: u32,
    hold_len: u32,
    gain_db: f32,
    depth_db: f32,
    pub frozen: bool,
}

impl Ducker {
    /// `strength` 0..1 sets the depth (6 to 20 dB).
    pub fn new(rate: f32, strength: f32) -> Self {
        let mut d = Ducker {
            rate,
            bp_hp: Biquad::new(BiquadCoefs::highpass(
                rate,
                300.0,
                std::f32::consts::FRAC_1_SQRT_2,
            )),
            bp_lp: Biquad::new(BiquadCoefs::lowpass(
                rate,
                3400.0,
                std::f32::consts::FRAC_1_SQRT_2,
            )),
            env: 0.0,
            env_att: coef(0.004, rate),
            env_rel: coef(0.05, rate),
            floor_db: -80.0,
            fall: coef(0.3, rate),
            active: false,
            hold: 0,
            hold_len: (0.35 * rate) as u32,
            gain_db: 0.0,
            depth_db: 12.0,
            frozen: false,
        };
        d.set_strength(strength);
        d
    }

    pub fn set_strength(&mut self, s: f32) {
        self.depth_db = 6.0 + 14.0 * s.clamp(0.0, 1.0);
    }

    pub fn reduction_db(&self) -> f32 {
        -self.gain_db
    }

    pub fn speech_active(&self) -> bool {
        self.active
    }

    /// One key sample in, the gain (linear) for the music out.
    #[inline]
    pub fn tick(&mut self, key: f32, enabled: bool) -> f32 {
        let b = self.bp_lp.tick(self.bp_hp.tick(key)).abs();
        self.env = if b > self.env {
            self.env_att * self.env + (1.0 - self.env_att) * b
        } else {
            self.env_rel * self.env + (1.0 - self.env_rel) * b
        };
        let db = lin_to_db(self.env);
        if !self.frozen {
            if db < self.floor_db {
                self.floor_db = self.fall * self.floor_db + (1.0 - self.fall) * db;
            } else {
                self.floor_db += 2.0 / self.rate;
            }
        }
        if db > self.floor_db + 12.0 && db > -55.0 {
            self.active = true;
            self.hold = self.hold_len;
        } else if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.active = false;
        }
        let want = if enabled && self.active {
            -self.depth_db
        } else {
            0.0
        };
        // down 40 dB/s, up 10 dB/s
        let step = if want < self.gain_db { 40.0 } else { 10.0 } / self.rate;
        self.gain_db = slew(self.gain_db, want, step);
        if self.gain_db > -1e-4 {
            1.0
        } else {
            db_to_lin(self.gain_db)
        }
    }

    pub fn process(&mut self, music: &mut [f32], key: &[f32], enabled: bool) {
        for (m, k) in music.iter_mut().zip(key) {
            *m *= self.tick(*k, enabled);
        }
    }
}

fn peaking(rate: f32, f: f32, q: f32, gain_db: f32) -> BiquadCoefs {
    let a = 10f64.powf(gain_db as f64 / 40.0);
    let w = 2.0 * std::f64::consts::PI * f as f64 / rate as f64;
    let alpha = w.sin() / (2.0 * q as f64);
    let c = w.cos();
    let a0 = 1.0 + alpha / a;
    BiquadCoefs {
        b0: (1.0 + alpha * a) / a0,
        b1: -2.0 * c / a0,
        b2: (1.0 - alpha * a) / a0,
        a1: -2.0 * c / a0,
        a2: (1.0 - alpha / a) / a0,
    }
}

/// Keeps simultaneous speakers clear: the mics that are not the dominant voice are turned down
/// (gain sharing) and given a bounded presence dip so the dominant voice is not masked.
pub struct Masker {
    rate: f32,
    n: usize,
    env: Vec<f32>,
    env_att: f32,
    env_rel: f32,
    gain_db: Vec<f32>,
    dip_db: Vec<f32>,
    eq: Vec<Biquad>,
    max_red: f32,
    max_dip: f32,
    tick: u32,
}

impl Masker {
    pub fn new(rate: f32, mics: usize, strength: f32) -> Self {
        let mut m = Masker {
            rate,
            n: mics,
            env: vec![0.0; mics],
            env_att: coef(0.005, rate),
            env_rel: coef(0.08, rate),
            gain_db: vec![0.0; mics],
            dip_db: vec![0.0; mics],
            eq: (0..mics)
                .map(|_| Biquad::new(BiquadCoefs::IDENTITY))
                .collect(),
            max_red: 10.0,
            max_dip: 3.0,
            tick: 0,
        };
        m.set_strength(strength);
        m
    }

    pub fn set_strength(&mut self, s: f32) {
        let s = s.clamp(0.0, 1.0);
        self.max_red = 4.0 + 12.0 * s;
        self.max_dip = 1.0 + 5.0 * s;
    }

    pub fn reduction_db(&self, mic: usize) -> f32 {
        -self.gain_db[mic] + self.dip_db[mic].abs() * 0.0
    }

    /// One sample per mic, processed in place.
    pub fn tick(&mut self, frame: &mut [f32], enabled: bool) {
        let n = self.n;
        let mut maxdb = -200.0f32;
        let mut dbs = [-200.0f32; 16];
        for i in 0..n {
            let a = frame[i].abs();
            self.env[i] = if a > self.env[i] {
                self.env_att * self.env[i] + (1.0 - self.env_att) * a
            } else {
                self.env_rel * self.env[i] + (1.0 - self.env_rel) * a
            };
            dbs[i] = lin_to_db(self.env[i]);
            maxdb = maxdb.max(dbs[i]);
        }
        self.tick = (self.tick + 1) % 32;
        for i in 0..n {
            let (want_g, want_dip) = if enabled && maxdb > -60.0 {
                let deficit = maxdb - dbs[i];
                // a mic well under the leader is bleed or idle: bring it down
                let red = ((deficit - 3.0) * 0.8).clamp(0.0, self.max_red);
                let dip = if dbs[i] > maxdb - 20.0 && deficit > 2.0 {
                    -((deficit / 8.0).min(1.0) * self.max_dip)
                } else {
                    0.0
                };
                (-red, dip)
            } else {
                (0.0, 0.0)
            };
            let step = if want_g < self.gain_db[i] { 30.0 } else { 10.0 } / self.rate;
            self.gain_db[i] = slew(self.gain_db[i], want_g, step);
            self.dip_db[i] = slew(self.dip_db[i], want_dip, 6.0 / self.rate);
            if self.tick == 0 {
                self.eq[i].c = if self.dip_db[i].abs() > 0.01 {
                    peaking(self.rate, 2600.0, 0.9, self.dip_db[i])
                } else {
                    BiquadCoefs::IDENTITY
                };
            }
            let y = self.eq[i].tick(frame[i]);
            frame[i] = y * if self.gain_db[i] > -1e-4 {
                1.0
            } else {
                db_to_lin(self.gain_db[i])
            };
        }
    }

    /// Process whole feeds (all the same length).
    pub fn process(&mut self, mics: &mut [&mut [f32]], enabled: bool) {
        let len = mics.iter().map(|m| m.len()).min().unwrap_or(0);
        let mut frame = [0.0f32; 16];
        for t in 0..len {
            for (i, m) in mics.iter().enumerate() {
                frame[i] = m[t];
            }
            self.tick(&mut frame[..self.n], enabled);
            for (i, m) in mics.iter_mut().enumerate() {
                m[t] = frame[i];
            }
        }
    }
}
