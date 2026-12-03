//! Deterministic test signals (seeded, no I/O).

use studio_clean::dsp::{Biquad, BiquadCoefs};
use studio_clean::fft::Fft;

/// xorshift64* random numbers.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in [0, 1).
    pub fn uniform(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    /// Standard normal (sum of uniforms, enough for noise).
    pub fn gauss(&mut self) -> f32 {
        let mut s = 0.0;
        for _ in 0..6 {
            s += self.uniform();
        }
        (s - 3.0) * std::f32::consts::SQRT_2
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.uniform()
    }
}

pub fn white_noise(n: usize, level_db: f32, seed: u64) -> Vec<f32> {
    let mut r = Rng::new(seed);
    let a = 10f32.powf(level_db / 20.0);
    (0..n).map(|_| r.gauss() * a).collect()
}

/// Pink-ish noise (Paul Kellet's filter).
pub fn pink_noise(n: usize, level_db: f32, seed: u64) -> Vec<f32> {
    let mut r = Rng::new(seed);
    let (mut b0, mut b1, mut b2) = (0.0f32, 0.0f32, 0.0f32);
    let a = 10f32.powf(level_db / 20.0) * 0.35;
    (0..n)
        .map(|_| {
            let w = r.gauss();
            b0 = 0.99765 * b0 + w * 0.0990460;
            b1 = 0.96300 * b1 + w * 0.2965164;
            b2 = 0.57000 * b2 + w * 1.0526913;
            (b0 + b1 + b2 + w * 0.1848) * a
        })
        .collect()
}

pub fn sine(rate: f32, n: usize, f: f32, amp_db: f32) -> Vec<f32> {
    let a = 10f32.powf(amp_db / 20.0);
    (0..n)
        .map(|i| a * (2.0 * std::f64::consts::PI * f as f64 * i as f64 / rate as f64).sin() as f32)
        .collect()
}

/// Mains hum: the fundamental and harmonics with falling levels.
pub fn hum(rate: f32, n: usize, f0: f32, harmonics: usize, level_db: f32) -> Vec<f32> {
    let mut out = vec![0.0; n];
    for h in 1..=harmonics {
        let t = sine(rate, n, f0 * h as f32, level_db - 3.0 * (h as f32 - 1.0));
        for (o, v) in out.iter_mut().zip(t) {
            *o += v;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Voiced,
    Sibilant,
    Pause,
}

#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

const VOWELS: [[f32; 3]; 5] = [
    [730.0, 1090.0, 2440.0],
    [270.0, 2290.0, 3010.0],
    [300.0, 870.0, 2240.0],
    [530.0, 1840.0, 2480.0],
    [570.0, 840.0, 2410.0],
];

/// A speech-like signal: voiced syllables (a harmonic source through three formants with a
/// moving pitch), sibilant noise bursts (5 to 9 kHz) and pauses. Returns the labelled segments.
/// Level: voiced parts about -22 dBFS RMS. Not intelligible, but shaped like speech.
pub fn speech_like(rate: f32, seconds: f32, seed: u64) -> (Vec<f32>, Vec<Segment>) {
    let mut r = Rng::new(seed);
    let total = (rate * seconds) as usize;
    let mut out = vec![0.0f32; total];
    let mut segs = vec![];
    let mut pos = (rate * 0.2) as usize;
    let mut phase = 0.0f32;
    while pos < total {
        let kind = if r.uniform() < 0.22 {
            Kind::Sibilant
        } else {
            Kind::Voiced
        };
        let dur = match kind {
            Kind::Voiced => r.range(0.16, 0.30),
            _ => r.range(0.08, 0.14),
        };
        let len = ((dur * rate) as usize).min(total - pos);
        let end = pos + len;
        match kind {
            Kind::Voiced => {
                let v = VOWELS[(r.next_u64() % 5) as usize];
                let mut fs: Vec<Biquad> = v
                    .iter()
                    .map(|&f| Biquad::new(BiquadCoefs::bandpass(rate, f, 6.0)))
                    .collect();
                let f0 = r.range(105.0, 150.0);
                for i in 0..len {
                    let t = i as f32 / len as f32;
                    let f = f0 * (1.0 + 0.1 * (t - 0.5));
                    phase += f / rate;
                    if phase >= 1.0 {
                        phase -= 1.0;
                    }
                    let src = (2.0 * phase - 1.0) + 0.01 * r.gauss();
                    let env = (std::f32::consts::PI * t).sin().powf(0.5).min(1.0)
                        * (i as f32 / (0.015 * rate)).min(1.0);
                    let mut y = 0.0;
                    for (k, f) in fs.iter_mut().enumerate() {
                        y += f.tick(src) * [1.0, 0.7, 0.35][k];
                    }
                    out[pos + i] = y * env * 0.11;
                }
            }
            _ => {
                let mut bp =
                    Biquad::new(BiquadCoefs::bandpass(rate, 7000.0f32.min(rate * 0.4), 1.2));
                let hp = BiquadCoefs::highpass(rate, 4500.0, 0.7);
                let mut hp = Biquad::new(hp);
                for i in 0..len {
                    let t = i as f32 / len as f32;
                    let env = (std::f32::consts::PI * t).sin().min(1.0);
                    out[pos + i] = hp.tick(bp.tick(r.gauss())) * env * 0.06;
                }
            }
        }
        segs.push(Segment {
            kind,
            start: pos,
            end,
        });
        let gap = (r.range(0.04, 0.22) * rate) as usize;
        let pend = (end + gap).min(total);
        if pend > end {
            segs.push(Segment {
                kind: Kind::Pause,
                start: end,
                end: pend,
            });
        }
        pos = pend;
    }
    // normalise voiced parts to -22 dBFS RMS
    let (mut e, mut n) = (0.0f64, 0usize);
    for s in segs.iter().filter(|s| s.kind == Kind::Voiced) {
        for &x in &out[s.start..s.end] {
            e += (x * x) as f64;
            n += 1;
        }
    }
    if n > 0 {
        let rms = (e / n as f64).sqrt() as f32;
        let g = 10f32.powf(-22.0 / 20.0) / rms.max(1e-9);
        out.iter_mut().for_each(|x| *x *= g);
    }
    (out, segs)
}

/// Music-like: sustained chords (harmonic tones) changing every 1.5 s plus a soft noise "hat"
/// every 0.25 s. Steady in level compared with speech.
pub fn music_like(rate: f32, seconds: f32, seed: u64) -> Vec<f32> {
    let mut r = Rng::new(seed);
    let n = (rate * seconds) as usize;
    let mut out = vec![0.0f32; n];
    let roots = [110.0f32, 123.5, 98.0, 146.8];
    let chord_len = (1.5 * rate) as usize;
    let mut i = 0;
    let mut ci = 0;
    while i < n {
        let root = roots[ci % 4];
        ci += 1;
        let e = (i + chord_len).min(n);
        for note in [1.0f32, 1.25, 1.5, 2.0] {
            let f = root * note;
            for h in 1..=6 {
                let a = 0.06 / h as f32;
                let ph = r.uniform() * std::f32::consts::TAU;
                for (k, o) in out[i..e].iter_mut().enumerate() {
                    *o += a
                        * ((2.0 * std::f64::consts::PI * (f * h as f32) as f64 * (i + k) as f64
                            / rate as f64) as f32
                            + ph)
                            .sin();
                }
            }
        }
        i = e;
    }
    let mut hp = Biquad::new(BiquadCoefs::highpass(rate, 6000.0, 0.7));
    let hat = (0.25 * rate) as usize;
    for t in 0..n {
        let k = t % hat;
        let env = (-(k as f32) / (0.02 * rate)).exp();
        out[t] += hp.tick(r.gauss()) * 0.05 * env;
    }
    out
}

/// A synthetic room impulse response: a direct path, a few early reflections, then an
/// exponentially decaying noise tail with the given RT60.
pub fn synth_rir(rate: f32, rt60: f32, seed: u64) -> Vec<f32> {
    let mut r = Rng::new(seed);
    let n = (rate * rt60 * 1.1) as usize;
    let mut h = vec![0.0f32; n];
    h[0] = 1.0;
    for k in 0..6 {
        let at = (rate * (0.004 + 0.0045 * k as f32 + 0.002 * r.uniform())) as usize;
        if at < n {
            h[at] += 0.5 * (1.0 - k as f32 * 0.1) * if r.uniform() < 0.5 { 1.0 } else { -1.0 };
        }
    }
    let start = (rate * 0.03) as usize;
    let decay = 6.9078 / (rt60 * rate); // ln(1000): 60 dB in amplitude
    for (i, v) in h.iter_mut().enumerate().skip(start) {
        *v += r.gauss() * 0.18 * (-(decay * (i - start) as f32)).exp();
    }
    h
}

/// FFT convolution; the output has the length of `x`.
pub fn convolve(x: &[f32], h: &[f32]) -> Vec<f32> {
    let need = x.len() + h.len();
    let n = need.next_power_of_two();
    let fft = Fft::new(n);
    let (mut ar, mut ai) = (vec![0.0; n], vec![0.0; n]);
    let (mut br, mut bi) = (vec![0.0; n], vec![0.0; n]);
    ar[..x.len()].copy_from_slice(x);
    br[..h.len()].copy_from_slice(h);
    fft.forward(&mut ar, &mut ai);
    fft.forward(&mut br, &mut bi);
    for k in 0..n {
        let (re, im) = (ar[k] * br[k] - ai[k] * bi[k], ar[k] * bi[k] + ai[k] * br[k]);
        ar[k] = re;
        ai[k] = im;
    }
    fft.inverse(&mut ar, &mut ai);
    ar.truncate(x.len());
    ar
}

/// Scale `noise` so that `signal + noise` has the given SNR (by RMS over the whole signal).
pub fn mix_at_snr(signal: &[f32], noise: &[f32], snr_db: f32) -> Vec<f32> {
    let rms = |v: &[f32]| {
        (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
    };
    let g = rms(signal) / rms(noise).max(1e-12) / 10f64.powf(snr_db as f64 / 20.0);
    signal
        .iter()
        .zip(noise)
        .map(|(s, n)| s + (*n as f64 * g) as f32)
        .collect()
}

pub fn gain_db(x: &mut [f32], db: f32) {
    let g = 10f32.powf(db / 20.0);
    x.iter_mut().for_each(|v| *v *= g);
}
