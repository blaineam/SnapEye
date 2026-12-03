//! Mains hum removal: auto-detects 50 or 60 Hz and its harmonics with Hann-windowed Goertzel lines
//! on a decimated copy of the signal, then removes only the lines that are really there. A line is
//! removed by a synchronous detector (an adaptive sinusoid subtractor: demodulate at the mains
//! harmonic, average over about half a second, subtract what was found). That is far narrower
//! than any practical notch and has no ringing, so speech that happens to pass through a
//! harmonic frequency is left alone.

use crate::dsp::{Biquad, BiquadCoefs};

const MAX_H: usize = 12;

pub struct HumRemover {
    rate: f32,
    // detection path
    lp1: Biquad,
    lp2: Biquad,
    dec: usize,
    dec_count: usize,
    dec_rate: f32,
    block: usize,
    pos: usize,
    window: Vec<f32>,
    // goertzel state: [family][harmonic][3 freqs] -> (s1, s2, coeff)
    gz: Vec<[(f64, f64, f64); 3]>,
    votes: [u8; MAX_H * 2],
    family: usize, // 0 = 50 Hz, 1 = 60 Hz
    present: bool,
    // synchronous detectors per harmonic: (cos, sin, rotation cos, rotation sin, a, b)
    line: Vec<[f64; 6]>,
    k_est: f64,
    mix: [f32; MAX_H],
    want: [bool; MAX_H],
    mix_step: f32,
    strength: f32,
    pub frozen: bool,
    pub enabled: bool,
    detected_f0: f32,
    lines_active: u32,
    max_f: f32,
}

fn nominal(family: usize, h: usize) -> f32 {
    (if family == 0 { 50.0 } else { 60.0 }) * (h + 1) as f32
}

impl HumRemover {
    fn line_state(rate: f32, f: f32) -> [f64; 6] {
        let w = 2.0 * std::f64::consts::PI * f as f64 / rate as f64;
        [1.0, 0.0, w.cos(), w.sin(), 0.0, 0.0]
    }

    pub fn new(rate: f32) -> Self {
        let dec = ((rate / 3000.0).floor() as usize).max(1);
        let dec_rate = rate / dec as f32;
        let block = dec_rate.round() as usize; // one second
        let window: Vec<f32> = (0..block)
            .map(|i| {
                0.5 - 0.5 * (2.0 * std::f32::consts::PI * (i as f32 + 0.5) / block as f32).cos()
            })
            .collect();
        let max_f = (dec_rate * 0.4).min(650.0);
        let mut gz = vec![];
        for fam in 0..2 {
            for h in 0..MAX_H {
                let f = nominal(fam, h);
                let mk = |ff: f32| {
                    let w = 2.0 * std::f64::consts::PI * ff as f64 / dec_rate as f64;
                    (0.0, 0.0, 2.0 * w.cos())
                };
                gz.push([mk(f), mk(f - 6.0), mk(f + 6.0)]);
            }
        }
        let line = (0..MAX_H)
            .map(|h| Self::line_state(rate, nominal(0, h)))
            .collect();
        HumRemover {
            rate,
            lp1: Biquad::new(BiquadCoefs::lowpass(rate, 600.0, 0.5412)),
            lp2: Biquad::new(BiquadCoefs::lowpass(rate, 600.0, 1.3066)),
            dec,
            dec_count: 0,
            dec_rate,
            block,
            pos: 0,
            window,
            gz,
            votes: [0; MAX_H * 2],
            family: 0,
            present: false,
            line,
            k_est: 1.0 - (-1.0 / (0.6 * rate as f64)).exp(),
            mix: [0.0; MAX_H],
            want: [false; MAX_H],
            mix_step: 1.0 / (0.4 * rate),
            strength: 1.0,
            frozen: false,
            enabled: true,
            detected_f0: 0.0,
            lines_active: 0,
            max_f,
        }
    }

    pub fn set_strength(&mut self, s: f32) {
        self.strength = s.clamp(0.0, 1.0);
    }

    /// Mains frequency being removed, if any.
    pub fn detected_hz(&self) -> Option<f32> {
        (self.lines_active > 0).then_some(self.detected_f0)
    }

    pub fn lines(&self) -> u32 {
        self.lines_active
    }

    fn end_block(&mut self) {
        let norm = {
            let sw: f32 = self.window.iter().sum();
            (2.0 / sw) as f64
        };
        let mut best = (0usize, 0u32);
        let mut hits = [[false; MAX_H]; 2];
        let mut soft = [[false; MAX_H]; 2];
        for fam in 0..2 {
            let mut count = 0;
            for h in 0..MAX_H {
                let f = nominal(fam, h);
                let idx = fam * MAX_H + h;
                let g = &mut self.gz[idx];
                let mut pw = [0f64; 3];
                for (i, st) in g.iter_mut().enumerate() {
                    // power from final goertzel state, normalised to amplitude squared
                    pw[i] = (st.0 * st.0 + st.1 * st.1 - st.0 * st.1 * st.2) * norm * norm;
                    st.0 = 0.0;
                    st.1 = 0.0;
                }
                if f <= self.max_f {
                    let reference = 0.5 * (pw[1] + pw[2]) + 1e-12;
                    let strong = pw[0] > 1e-8 && pw[0] > 10.0 * reference;
                    hits[fam][h] = strong;
                    // once the family is confirmed, a line only has to stand clearly above its
                    // neighbours (voice energy sits around some harmonics and hides them)
                    soft[fam][h] = pw[0] > 1e-8 && pw[0] > 2.5 * reference;
                    if strong {
                        count += 1;
                    }
                }
            }
            if count > best.1 {
                best = (fam, count);
            }
        }
        if self.frozen || !self.enabled {
            if !self.enabled {
                self.want = [false; MAX_H];
            }
            self.pos = 0;
            return;
        }
        let (fam, count) = best;
        // a hum has at least two lines, or one very strong fundamental
        let ok = count >= 2;
        if ok {
            if self.family != fam {
                self.family = fam;
                self.votes = [0; MAX_H * 2];
                for h in 0..MAX_H {
                    self.line[h] = Self::line_state(self.rate, nominal(fam, h));
                }
            }
            self.detected_f0 = nominal(fam, 0);
        }
        for h in 0..MAX_H {
            let v = &mut self.votes[h];
            *v = (*v << 1)
                | if ok && (hits[fam][h] || soft[fam][h]) {
                    1
                } else {
                    0
                };
            *v &= 0b111;
            self.want[h] = v.count_ones() >= 2 && nominal(self.family, h) <= self.max_f;
        }
        self.present = self.want.iter().any(|&w| w);
        self.pos = 0;
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        // detection
        let d = self.lp2.tick(self.lp1.tick(x));
        self.dec_count += 1;
        if self.dec_count == self.dec {
            self.dec_count = 0;
            let v = (d * self.window[self.pos]) as f64;
            for g in self.gz.iter_mut() {
                for st in g.iter_mut() {
                    let s0 = v + st.2 * st.0 - st.1;
                    st.1 = st.0;
                    st.0 = s0;
                }
            }
            self.pos += 1;
            if self.pos == self.block {
                self.end_block();
            }
        }
        // removal
        let mut y = x;
        let mut active = 0;
        let target_scale = self.strength;
        let xd = x as f64;
        let mut est = 0.0f64;
        for h in 0..MAX_H {
            let target = if self.want[h] { target_scale } else { 0.0 };
            let m = self.mix[h];
            let m = if m < target {
                (m + self.mix_step).min(target)
            } else {
                (m - self.mix_step).max(target)
            };
            self.mix[h] = m;
            if m > 0.0 || self.want[h] {
                let l = &mut self.line[h];
                let (c, s) = (l[0], l[1]);
                l[4] += self.k_est * (2.0 * xd * c - l[4]);
                l[5] += self.k_est * (2.0 * xd * s - l[5]);
                est += m as f64 * (l[4] * c + l[5] * s);
                // rotate the oscillator; renormalise now and then through the magnitude
                let (nc, ns) = (c * l[2] - s * l[3], c * l[3] + s * l[2]);
                let mag = (nc * nc + ns * ns).sqrt();
                l[0] = nc / mag;
                l[1] = ns / mag;
                if m > 0.0 {
                    active += 1;
                }
            } else {
                self.line[h][4] = 0.0;
                self.line[h][5] = 0.0;
            }
        }
        y -= est as f32;
        self.lines_active = active;
        let _ = self.present;
        let _ = self.dec_rate;
        y
    }
}
