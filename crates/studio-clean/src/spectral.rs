//! The spectral stage: one STFT analysis/synthesis shared by noise reduction, room (reverb)
//! reduction, tone balance (with bounded resonance cuts), the feedback guard and the
//! voice/music detector. Streaming and sample-exact, so live (any block size) and offline
//! results are bit-identical.
//!
//! Techniques (all published, all written from scratch here): Wiener filtering with the
//! decision-directed a priori SNR estimate (Ephraim and Malah 1984) and a minimum-follower noise
//! floor; late-reverberation spectral subtraction (Lebart et al. 2001); long-term-average spectrum
//! equalisation against a target curve; narrow persistent growing peak detection for howl.

use crate::dsp::{coef, db_to_lin, flush, pow_to_db, sanitize, slew};
use crate::fft::Fft;
use serde::{Deserialize, Serialize};

/// What kind of sound a feed carries; picks the tone target curve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Detect voice or music live.
    #[default]
    Auto,
    Voice,
    Music,
    Instrument,
    Room,
}

/// Which parts of the spectral stage are on, and how hard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpectralParams {
    pub noise: Option<f32>,
    pub room: Option<f32>,
    pub tone: Option<f32>,
    pub feedback: Option<f32>,
    pub kind: SourceKind,
    pub learning: bool,
    pub frozen: bool,
}

/// What the spectral stage is doing, for the meters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpectralStatus {
    pub noise_reduction_db: f32,
    pub room_reduction_db: f32,
    pub tone_max_cut_db: f32,
    pub tone_max_boost_db: f32,
    pub resonance_cuts: u32,
    pub feedback_notches: u32,
    pub noise_floor_db: f32,
    pub voice_probability: f32,
    /// The detected (or forced) kind.
    pub kind: SourceKind,
    pub active: bool,
}

const TARGET_VOICE: &[(f32, f32)] = &[
    (100.0, -14.0),
    (125.0, -9.0),
    (160.0, -6.0),
    (200.0, -3.5),
    (250.0, -1.5),
    (315.0, 0.0),
    (400.0, 0.0),
    (500.0, 0.0),
    (630.0, -0.5),
    (800.0, -2.0),
    (1000.0, -4.5),
    (1250.0, -6.0),
    (1600.0, -8.0),
    (2000.0, -9.5),
    (2500.0, -11.0),
    (3150.0, -12.5),
    (4000.0, -14.0),
    (5000.0, -16.0),
    (6300.0, -19.0),
    (8000.0, -22.0),
    (10000.0, -26.0),
    (12500.0, -31.0),
    (16000.0, -38.0),
];
const TARGET_MUSIC: &[(f32, f32)] = &[
    (100.0, -2.0),
    (125.0, -1.5),
    (160.0, -1.0),
    (200.0, 0.0),
    (250.0, -0.5),
    (315.0, -1.5),
    (400.0, -2.5),
    (500.0, -3.5),
    (630.0, -4.5),
    (800.0, -5.5),
    (1000.0, -6.5),
    (1250.0, -7.5),
    (1600.0, -8.5),
    (2000.0, -9.5),
    (2500.0, -11.0),
    (3150.0, -12.0),
    (4000.0, -13.5),
    (5000.0, -15.0),
    (6300.0, -17.0),
    (8000.0, -19.0),
    (10000.0, -22.0),
    (12500.0, -26.0),
    (16000.0, -31.0),
];

/// Target 1/3-octave band energy (dB, relative) for a source kind at `f` Hz.
pub fn target_db(kind: SourceKind, f: f32) -> f32 {
    let (table, extra_tilt) = match kind {
        SourceKind::Voice => (TARGET_VOICE, 0.0),
        SourceKind::Music | SourceKind::Auto => (TARGET_MUSIC, 0.0),
        SourceKind::Instrument => (TARGET_MUSIC, 1.2),
        SourceKind::Room => (TARGET_MUSIC, -0.8),
    };
    let lf = f.max(table[0].0).min(table[table.len() - 1].0).log2();
    let mut v = table[0].1;
    for w in table.windows(2) {
        let (a, b) = (w[0].0.log2(), w[1].0.log2());
        if lf >= a && lf <= b {
            let t = (lf - a) / (b - a);
            v = w[0].1 + t * (w[1].1 - w[0].1);
            break;
        }
        v = w[1].1;
    }
    // extra_tilt dB per octave above 2 kHz (positive = brighter target)
    v + extra_tilt * (f / 2000.0).max(1.0).log2()
}

#[derive(Clone, Copy)]
struct Band {
    centre: f32,
    lo: usize,
    hi: usize, // exclusive
}

pub struct Spectral {
    n: usize,
    hop: usize,
    nb: usize,
    rate: f32,
    fft: Fft,
    win: Vec<f32>,
    norm: f32,
    inbuf: Vec<f32>,
    ola: Vec<f32>,
    count: u64,
    re: Vec<f32>,
    im: Vec<f32>,
    p: Vec<f32>,
    psm: Vec<f32>,
    // noise reduction
    noise: Vec<f32>,
    prev_clean: Vec<f32>,
    g_nr: Vec<f32>,
    mix_nr: f32,
    nr_rise: f32,
    /// Hops of the start-up average taken so far (see `track_noise`).
    warm: u32,
    warm_hops: u32,
    warm_mean: Vec<f32>,
    warm_min: Vec<f32>,
    warm_max: Vec<f32>,
    nr_db: f32,
    // room
    hist: Vec<f32>,
    hist_pos: usize,
    hist_len: usize,
    late_decay: f32,
    g_dr: Vec<f32>,
    mix_dr: f32,
    dr_db: f32,
    // tone
    bands: Vec<Band>,
    lt_band: Vec<f32>,
    band_noise: Vec<f32>,
    tone_db: Vec<f32>,
    tone_bin_db: Vec<f32>,
    lt_bin: Vec<f32>,
    res_cut: Vec<f32>,
    prefix: Vec<f32>,
    tone_mix: f32,
    tone_tick: u32,
    lt_active_frames: u32,
    // feedback
    fb_cut: Vec<f32>,
    fb_run: Vec<u16>,
    fb_ref: Vec<f32>,
    fb_grow: Vec<u8>,
    fb_hold: Vec<u32>,
    // detector
    blk_acc: f32,
    blk_frames: u32,
    blk_ring: [f32; 48],
    blk_pos: usize,
    blk_filled: usize,
    low_frac: f32,
    voice_p: f32,
    detected: SourceKind,
    floor_db: f32,
    gain: Vec<f32>,
    status: SpectralStatus,
    params: SpectralParams,
    frame_ms: f32,
}

impl Spectral {
    pub fn new(rate: f32) -> Self {
        let n = (2f32.powf((rate * 0.0107).log2().round()) as usize).clamp(256, 2048);
        let hop = n / 4;
        let nb = n / 2 + 1;
        let win: Vec<f32> = (0..n)
            .map(|i| {
                (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()).sqrt() as f32
            })
            .collect();
        let sumw: f32 = win.iter().sum();
        let hz = |k: usize| k as f32 * rate / n as f32;
        let mut bands = vec![];
        let mut i = -10i32; // 1000 * 2^(-10/3) ~ 100 Hz
        loop {
            let fc = 1000.0 * 2f32.powf(i as f32 / 3.0);
            if fc * 2f32.powf(1.0 / 6.0) > rate * 0.47 || fc > 16000.0 {
                break;
            }
            let (flo, fhi) = (fc * 2f32.powf(-1.0 / 6.0), fc * 2f32.powf(1.0 / 6.0));
            let lo = (0..nb).find(|&k| hz(k) >= flo).unwrap_or(nb);
            let hi = (0..nb).find(|&k| hz(k) >= fhi).unwrap_or(nb);
            if hi > lo {
                bands.push(Band { centre: fc, lo, hi });
            }
            i += 1;
        }
        let nbands = bands.len();
        let hops_per_s = rate / hop as f32;
        let d = ((0.06 * hops_per_s).round() as usize).max(2);
        let late = 10f32.powf(-6.0 * (d as f32 * hop as f32 / rate) / 0.6);
        Spectral {
            n,
            hop,
            nb,
            rate,
            fft: Fft::new(n),
            win,
            norm: 4.0 / (sumw * sumw),
            inbuf: vec![0.0; n],
            ola: vec![0.0; n + hop],
            count: 0,
            re: vec![0.0; n],
            im: vec![0.0; n],
            p: vec![0.0; nb],
            psm: vec![0.0; nb],
            noise: vec![0.0; nb],
            prev_clean: vec![0.0; nb],
            g_nr: vec![1.0; nb],
            mix_nr: 0.0,
            nr_rise: 10f32.powf(5.0 * hop as f32 / rate / 10.0),
            warm: 0,
            warm_hops: (0.3 * rate / hop as f32) as u32,
            warm_mean: vec![0.0; nb],
            warm_min: vec![0.0; nb / 32 + 1],
            warm_max: vec![0.0; nb / 32 + 1],
            nr_db: 0.0,
            hist: vec![0.0; (d + 1) * nb],
            hist_pos: 0,
            hist_len: d + 1,
            late_decay: late,
            g_dr: vec![1.0; nb],
            mix_dr: 0.0,
            dr_db: 0.0,
            bands,
            lt_band: vec![0.0; nbands],
            band_noise: vec![0.0; nbands],
            tone_db: vec![0.0; nbands],
            tone_bin_db: vec![0.0; nb],
            lt_bin: vec![0.0; nb],
            res_cut: vec![0.0; nb],
            prefix: vec![0.0; nb + 1],
            tone_mix: 0.0,
            tone_tick: 0,
            lt_active_frames: 0,
            fb_cut: vec![0.0; nb],
            fb_run: vec![0; nb],
            fb_ref: vec![0.0; nb],
            fb_grow: vec![0; nb],
            fb_hold: vec![0; nb],
            blk_acc: 0.0,
            blk_frames: 0,
            blk_ring: [0.0; 48],
            blk_pos: 0,
            blk_filled: 0,
            low_frac: 0.9,
            voice_p: 0.5,
            detected: SourceKind::Music,
            floor_db: -100.0,
            gain: vec![1.0; nb],
            status: SpectralStatus::default(),
            params: SpectralParams::default(),
            frame_ms: hop as f32 / rate * 1000.0,
        }
    }

    /// Samples of delay this stage adds, always (so toggling never changes alignment).
    pub fn latency(&self) -> usize {
        self.n
    }

    pub fn set_params(&mut self, p: SpectralParams) {
        self.params = p;
    }

    pub fn status(&self) -> SpectralStatus {
        self.status
    }

    /// Detected source kind (or the forced one) and the voice probability.
    pub fn kind(&self) -> (SourceKind, f32) {
        (self.effective_kind(), self.voice_p)
    }

    fn effective_kind(&self) -> SourceKind {
        match self.params.kind {
            SourceKind::Auto => self.detected,
            k => k,
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let n = self.n as u64;
        self.inbuf[(self.count % n) as usize] = x;
        self.count += 1;
        if self.count.is_multiple_of(self.hop as u64) {
            self.frame();
        }
        let m = (self.n + self.hop) as i64;
        let slot = (self.count as i64 - 1 - self.n as i64).rem_euclid(m) as usize;
        let out = self.ola[slot];
        self.ola[slot] = 0.0;
        out
    }

    fn frame(&mut self) {
        let (n, nb) = (self.n, self.nb);
        let start = self.count as i64 - n as i64;
        for i in 0..n {
            let idx = (start + i as i64).rem_euclid(n as i64) as usize;
            self.re[i] = self.inbuf[idx] * self.win[i];
            self.im[i] = 0.0;
        }
        self.fft.forward(&mut self.re, &mut self.im);
        let mut total = 0.0f32;
        for k in 0..nb {
            let p = (self.re[k] * self.re[k] + self.im[k] * self.im[k]) * self.norm;
            self.p[k] = p;
            total += p;
        }
        let frame_db = pow_to_db(total);
        let active = total > 1e-9 && frame_db.is_finite();
        self.status.active = active;
        let prm = self.params;
        let adapt = active && !prm.frozen;
        let learn = prm.learning;
        if adapt {
            self.detect(frame_db);
        }
        // ramps for the on/off mixes (50 ms)
        let ramp = (self.frame_ms / 50.0).min(1.0);
        self.mix_nr = slew(
            self.mix_nr,
            if prm.noise.is_some() { 1.0 } else { 0.0 },
            ramp,
        );
        self.mix_dr = slew(
            self.mix_dr,
            if prm.room.is_some() { 1.0 } else { 0.0 },
            ramp,
        );
        self.tone_mix = slew(
            self.tone_mix,
            if prm.tone.is_some() { 1.0 } else { 0.0 },
            ramp * 0.25,
        );

        // smoothed power (always, cheap): also the noise tracker's input
        for k in 0..nb {
            self.psm[k] = 0.6 * self.psm[k] + 0.4 * self.p[k];
        }
        if adapt && (prm.noise.is_some() || prm.tone.is_some() || prm.room.is_some()) {
            self.track_noise(learn);
        }
        self.status.noise_floor_db = pow_to_db(self.noise.iter().sum::<f32>());

        // history for late reverb
        let hp = self.hist_pos;
        self.hist[hp * nb..(hp + 1) * nb].copy_from_slice(&self.psm);
        let old = (hp + 1) % self.hist_len; // oldest entry (D frames back)
        self.hist_pos = old;

        for g in self.gain.iter_mut() {
            *g = 1.0;
        }
        if self.mix_nr > 0.0 && active {
            self.noise_reduction(prm.noise.unwrap_or(0.5), adapt);
        }
        if self.mix_dr > 0.0 && active {
            self.room_reduction(prm.room.unwrap_or(0.5), old);
        }
        // smooth the broadband-statistics gains over frequency against musical noise
        if (self.mix_nr > 0.0 || self.mix_dr > 0.0) && active {
            let mut prev = self.gain[0];
            for k in 1..nb - 1 {
                let cur = self.gain[k];
                self.gain[k] = 0.25 * prev + 0.5 * cur + 0.25 * self.gain[k + 1];
                prev = cur;
            }
        }
        let mut tone_cut = 0.0f32;
        let mut tone_boost = 0.0f32;
        let mut res_count = 0;
        if (prm.tone.is_some() || self.tone_mix > 0.0) && active {
            self.tone(prm.tone.unwrap_or(0.5), adapt, learn);
        }
        if self.tone_mix > 0.0 {
            for k in 0..nb {
                let db = (self.tone_bin_db[k] + self.res_cut[k]).max(-9.0) * self.tone_mix;
                if db < tone_cut {
                    tone_cut = db;
                }
                if db > tone_boost {
                    tone_boost = db;
                }
                if self.res_cut[k] < -0.5 {
                    res_count += 1;
                }
                self.gain[k] *= db_to_lin(db);
            }
        }
        let mut notches = 0;
        if let Some(s) = prm.feedback {
            if active || self.fb_cut.iter().any(|&c| c < 0.0) {
                self.feedback(s, adapt);
            }
        }
        for k in 0..nb {
            if self.fb_cut[k] < -0.5 {
                notches += 1;
                self.gain[k] *= db_to_lin(self.fb_cut[k]);
            }
        }
        self.status.tone_max_cut_db = tone_cut;
        self.status.tone_max_boost_db = tone_boost;
        self.status.resonance_cuts = res_count;
        self.status.feedback_notches = notches;
        self.status.voice_probability = self.voice_p;
        self.status.kind = self.effective_kind();

        // apply
        for k in 0..nb {
            let g = self.gain[k];
            self.re[k] *= g;
            self.im[k] *= g;
            if k != 0 && k != n / 2 {
                self.re[n - k] *= g;
                self.im[n - k] *= g;
            }
        }
        self.fft.inverse(&mut self.re, &mut self.im);
        let m = (n + self.hop) as i64;
        for i in 0..n {
            let slot = (start + i as i64).rem_euclid(m) as usize;
            self.ola[slot] += 0.5 * sanitize(self.re[i] * self.win[i]);
        }
    }

    /// Minimum-follower noise floor per bin (fast down, slow up); in Learn it averages instead.
    fn track_noise(&mut self, learn: bool) {
        let nb = self.nb;
        if learn {
            for k in 0..nb {
                self.noise[k] = if self.noise[k] == 0.0 {
                    self.psm[k]
                } else {
                    0.95 * self.noise[k] + 0.05 * self.psm[k]
                };
            }
            return;
        }
        for k in 0..nb {
            let s = self.psm[k];
            let nz = self.noise[k];
            self.noise[k] = if nz == 0.0 {
                s
            } else if s < nz {
                flush(0.7 * nz + 0.3 * s)
            } else {
                flush(nz * self.nr_rise)
            };
        }
        // Start-up: the follower dives far below the real floor on its first dips and then needs
        // seconds to climb back, so steady hiss is cleaned too little at first. Over the first
        // 300 ms also take the mean power, and where a band (about 1.5 kHz wide) held steady
        // through it (hiss, not speech or music, whose bands rise and fall), start that band at
        // a quarter of the mean, where the follower settles. Anything that moved keeps the
        // follower's own (conservative) estimate, so speech at the start is never taken for noise.
        if self.warm < self.warm_hops {
            self.warm += 1;
            let w = self.warm as f32;
            const G: usize = 32;
            for k in 0..nb {
                self.warm_mean[k] += (self.psm[k] - self.warm_mean[k]) / w;
            }
            for (g, lo) in (0..nb).step_by(G).enumerate() {
                let p: f32 = self.psm[lo..(lo + G).min(nb)].iter().sum();
                if self.warm <= 6 {
                    // (the smoothed power is still filling up: not a level yet)
                    self.warm_min[g] = f32::MAX;
                    self.warm_max[g] = 0.0;
                } else {
                    self.warm_min[g] = self.warm_min[g].min(p);
                    self.warm_max[g] = self.warm_max[g].max(p);
                }
            }
            if self.warm == self.warm_hops {
                for k in 0..nb {
                    let g = k / G;
                    if self.warm_max[g] < 4.0 * self.warm_min[g] {
                        self.noise[k] = 0.25 * self.warm_mean[k];
                    }
                }
            }
        }
    }

    fn noise_reduction(&mut self, s: f32, adapt: bool) {
        let nb = self.nb;
        let floor = db_to_lin(-(6.0 + 18.0 * s));
        let nu = 1.0 + 3.0 * s;
        let bias = 1.6; // the minimum follower sits below the mean of a noisy periodogram
        let xi_min = 10f32.powf(-2.5);
        let (mut num, mut den) = (0.0f32, 1e-20f32);
        for k in 0..nb {
            let nz = self.noise[k] * bias + 1e-14;
            let gamma = self.p[k] / nz;
            let xi = (0.96 * self.prev_clean[k] / nz + 0.04 * (gamma - 1.0).max(0.0)).max(xi_min);
            let g = (xi / (xi + nu)).max(floor);
            let gs = if g > self.g_nr[k] {
                0.4 * self.g_nr[k] + 0.6 * g
            } else {
                0.75 * self.g_nr[k] + 0.25 * g
            };
            self.g_nr[k] = gs;
            if adapt || self.p[k] > 0.0 {
                self.prev_clean[k] = flush(gs * gs * self.p[k]);
            }
            let eff = 1.0 + self.mix_nr * (gs - 1.0);
            self.gain[k] *= eff;
            num += -eff.max(1e-6).log2() * 6.0206;
            den += 1.0;
        }
        // the mean reduction across the spectrum, in dB: what the "working" meter shows
        let red = num / den;
        self.nr_db = 0.9 * self.nr_db + 0.1 * red;
        self.status.noise_reduction_db = self.nr_db.max(0.0);
    }

    fn room_reduction(&mut self, s: f32, old: usize) {
        let nb = self.nb;
        let a = 1.5 + 3.0 * s;
        let floor = db_to_lin(-(4.0 + 14.0 * s));
        let (mut num, mut den) = (0.0f32, 1e-20f32);
        for k in 0..nb {
            let late = self.late_decay * self.hist[old * nb + k];
            let cur = self.psm[k] + 1e-14;
            // only where the sound is dying away (a tail), never at onsets or steady parts
            let falling = self.psm[k] < 0.75 * self.hist[old * nb + k];
            let gp = if falling {
                (1.0 - a * late / cur).max(floor * floor)
            } else {
                1.0
            };
            let g = gp.sqrt();
            let gs = if g > self.g_dr[k] {
                0.4 * self.g_dr[k] + 0.6 * g
            } else {
                0.7 * self.g_dr[k] + 0.3 * g
            };
            self.g_dr[k] = gs;
            let eff = 1.0 + self.mix_dr * (gs - 1.0);
            self.gain[k] *= eff;
            num += -eff.max(1e-6).log2() * 6.0206;
            den += 1.0;
        }
        let red = num / den;
        self.dr_db = 0.9 * self.dr_db + 0.1 * red;
        self.status.room_reduction_db = self.dr_db.max(0.0);
    }

    fn tone(&mut self, s: f32, adapt: bool, learn: bool) {
        let nb = self.nb;
        let nbands = self.bands.len();
        // long-term spectrum: only from frames clearly above the floor
        let frame_total: f32 = self.p.iter().sum();
        let noise_total: f32 = self.noise.iter().sum::<f32>() * 1.8;
        let loud =
            frame_total > noise_total * 10.0 || (self.params.noise.is_none() && frame_total > 1e-8);
        if adapt && loud {
            let hops_per_s = self.rate / self.hop as f32;
            let a = coef(if learn { 0.6 } else { 6.0 }, hops_per_s);
            let ab = coef(if learn { 0.6 } else { 3.0 }, hops_per_s);
            for (b, band) in self.bands.iter().enumerate() {
                let e: f32 = self.p[band.lo..band.hi].iter().sum();
                self.lt_band[b] = if self.lt_band[b] == 0.0 {
                    e
                } else {
                    a * self.lt_band[b] + (1.0 - a) * e
                };
                let nz: f32 = self.noise[band.lo..band.hi].iter().sum();
                self.band_noise[b] = nz;
            }
            for k in 0..nb {
                self.lt_bin[k] = if self.lt_bin[k] == 0.0 {
                    self.p[k]
                } else {
                    ab * self.lt_bin[k] + (1.0 - ab) * self.p[k]
                };
            }
            self.lt_active_frames = self.lt_active_frames.saturating_add(1);
        }
        self.tone_tick += 1;
        if self.tone_tick < 4 {
            return;
        }
        self.tone_tick = 0;
        if self.lt_active_frames < 24 {
            return;
        }
        let kind = self.effective_kind();
        let lim_cut = 3.0 + 6.0 * s;
        let lim_boost = 0.5 * lim_cut;
        let step = if learn { 0.5 } else { 0.02 };
        // reference level: mean deviation over the speech/music core
        let (mut sum, mut cnt) = (0.0f32, 0u32);
        for (b, band) in self.bands.iter().enumerate() {
            if band.centre >= 150.0 && band.centre <= 5000.0 && self.lt_band[b] > 0.0 {
                sum += pow_to_db(self.lt_band[b]) - target_db(kind, band.centre);
                cnt += 1;
            }
        }
        if cnt == 0 {
            return;
        }
        let reference = sum / cnt as f32;
        for b in 0..nbands {
            let band = self.bands[b];
            let meas = self.lt_band[b];
            let want = if meas <= 0.0 {
                0.0
            } else {
                let dev = pow_to_db(meas) - target_db(kind, band.centre) - reference;
                let dev = if dev.abs() < 1.0 {
                    0.0
                } else {
                    dev - dev.signum() * 1.0
                };
                let c = -dev;
                if c >= 0.0 {
                    // never boost into the noise
                    if meas < self.band_noise[b] * 1.8 * 16.0 {
                        0.0
                    } else {
                        lim_boost * (c / lim_boost).tanh()
                    }
                } else {
                    -lim_cut * (-c / lim_cut).tanh()
                }
            };
            if !self.params.frozen {
                self.tone_db[b] = slew(self.tone_db[b], want, step);
            }
        }
        // interpolate band corrections to bins (linear in log frequency)
        for k in 0..nb {
            let f = (k as f32 * self.rate / self.n as f32).max(1.0);
            let first = self.bands[0].centre;
            let last = self.bands[nbands - 1].centre;
            self.tone_bin_db[k] = if f <= first {
                self.tone_db[0]
            } else if f >= last {
                self.tone_db[nbands - 1]
            } else {
                let mut v = self.tone_db[nbands - 1];
                for w in 0..nbands - 1 {
                    let (fa, fb) = (self.bands[w].centre, self.bands[w + 1].centre);
                    if f >= fa && f <= fb {
                        let t = (f / fa).log2() / (fb / fa).log2();
                        v = self.tone_db[w] + t * (self.tone_db[w + 1] - self.tone_db[w]);
                        break;
                    }
                }
                v
            };
        }
        // resonances: persistent narrow peaks well above their log-spaced neighbourhood
        self.prefix[0] = 0.0;
        for k in 0..nb {
            self.prefix[k + 1] = self.prefix[k] + self.lt_bin[k];
        }
        for k in 2..nb - 2 {
            let w = (k / 4).max(3);
            let (lo, hi) = (k.saturating_sub(w), (k + w + 1).min(nb));
            let around = (self.prefix[hi]
                - self.prefix[lo]
                - (self.lt_bin[k - 1] + self.lt_bin[k] + self.lt_bin[k + 1]))
                / ((hi - lo - 3).max(1) as f32);
            let f = k as f32 * self.rate / self.n as f32;
            let excess = if around > 0.0
                && f > 150.0
                && f < 12000.0
                && self.lt_bin[k] > noise_total / nb as f32 * 20.0
            {
                pow_to_db(self.lt_bin[k] / around)
            } else {
                0.0
            };
            let want = if excess > 7.0 {
                -(excess - 5.0).min(6.0) * (0.4 + 0.6 * s)
            } else {
                0.0
            };
            if !self.params.frozen {
                self.res_cut[k] = slew(self.res_cut[k], want, step);
            }
        }
    }

    fn feedback(&mut self, s: f32, adapt: bool) {
        let nb = self.nb;
        let hop_s = self.hop as f32 / self.rate;
        let hold_frames = (6.0 / hop_s) as u32;
        let max_cut = 10.0 + 14.0 * s;
        let check = ((0.25 / hop_s) as u16).max(4);
        for k in 8..nb - 8 {
            let f = k as f32 * self.rate / self.n as f32;
            let q = self.p[k - 1] + self.p[k] + self.p[k + 1];
            let mut near = 0.0;
            for d in 4..=8usize {
                near += self.p[k - d] + self.p[k + d];
            }
            near /= 10.0;
            let peak = adapt && f > 200.0 && q > 1e-7 && q > near * 3.0 * 25.0;
            if peak {
                if self.fb_run[k] == 0 {
                    self.fb_ref[k] = q;
                }
                self.fb_run[k] = self.fb_run[k].saturating_add(1);
                if self.fb_run[k].is_multiple_of(check) {
                    // a howl keeps growing; a held note does not
                    if q > self.fb_ref[k] * 1.2 {
                        self.fb_grow[k] = self.fb_grow[k].saturating_add(1);
                    } else {
                        self.fb_grow[k] = 0;
                    }
                    self.fb_ref[k] = q;
                }
                if self.fb_cut[k] < -0.5 {
                    // still there in the input while we are cutting it: keep holding
                    self.fb_hold[k] = hold_frames;
                }
                if self.fb_grow[k] >= 2 {
                    self.fb_hold[k] = hold_frames;
                    self.fb_cut[k] = slew(self.fb_cut[k], -max_cut, 3.0);
                    for kk in [k - 1, k + 1] {
                        self.fb_hold[kk] = hold_frames;
                        self.fb_cut[kk] = slew(self.fb_cut[kk], -0.7 * max_cut, 3.0);
                    }
                }
            } else {
                self.fb_run[k] = 0;
                self.fb_grow[k] = 0;
            }
        }
        for k in 0..nb {
            if self.fb_cut[k] < 0.0 {
                if self.fb_hold[k] > 0 {
                    self.fb_hold[k] -= 1;
                } else {
                    self.fb_cut[k] = slew(self.fb_cut[k], 0.0, 0.05);
                }
            }
        }
    }

    fn detect(&mut self, frame_db: f32) {
        let nb = self.nb;
        let hz_per_bin = self.rate / self.n as f32;
        let (mut low, mut all) = (0.0f32, 1e-20f32);
        for k in 0..nb {
            all += self.p[k];
            let f = k as f32 * hz_per_bin;
            if (100.0..4000.0).contains(&f) {
                low += self.p[k];
            }
        }
        self.low_frac = 0.97 * self.low_frac + 0.03 * (low / all);
        self.blk_acc += frame_db;
        self.blk_frames += 1;
        if self.blk_frames == 8 {
            self.blk_ring[self.blk_pos] = self.blk_acc / 8.0;
            self.blk_pos = (self.blk_pos + 1) % 48;
            self.blk_filled = (self.blk_filled + 1).min(48);
            self.blk_acc = 0.0;
            self.blk_frames = 0;
            if self.blk_filled >= 16 {
                let vals = &self.blk_ring[..self.blk_filled];
                let mean = vals.iter().sum::<f32>() / vals.len() as f32;
                let var =
                    vals.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / vals.len() as f32;
                let std = var.sqrt();
                let p = 0.7 * ((std - 3.5) / 5.0).clamp(0.0, 1.0)
                    + 0.3 * ((self.low_frac - 0.8) / 0.15).clamp(0.0, 1.0);
                self.voice_p = 0.9 * self.voice_p + 0.1 * p;
                if self.detected != SourceKind::Voice && self.voice_p > 0.55 {
                    self.detected = SourceKind::Voice;
                } else if self.detected == SourceKind::Voice && self.voice_p < 0.42 {
                    self.detected = SourceKind::Music;
                }
            }
        }
        self.floor_db = self.floor_db.min(frame_db);
    }
}
