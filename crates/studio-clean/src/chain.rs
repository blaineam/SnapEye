//! The `Cleanup` chain: the ticked processors for one feed (or the master) in a fixed, sensible
//! order, with parameter smoothing, rate-limited changes, a fixed reported latency, a bypass for
//! A/B, Learn and Freeze.
//!
//! Order: hum removal -> spectral stage (noise reduction, room reduction, tone balance, feedback
//! guard) -> gate/expander -> de-ess -> compressor -> leveller -> true-peak limiter (master).
//!
//! Processing is driven sample by sample with all control updates on a fixed 64-sample grid, so
//! the result does not depend on how the audio is cut into blocks: live and offline (the
//! edit-list re-render) are bit-identical when settings changes arrive at the same samples.

use crate::deess::{self, DeEsser};
use crate::dsp::{sanitize, slew, Delay};
use crate::dynamics::{Compressor, Leveller};
use crate::gate::{self, Gate};
use crate::hum::HumRemover;
use crate::limiter::TruePeakLimiter;
use crate::spectral::{SourceKind, Spectral, SpectralParams};
use serde::{Deserialize, Serialize};

/// One check box: on or off, and how hard.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    pub on: bool,
    pub strength: f32,
}

impl Feature {
    pub const fn off(strength: f32) -> Self {
        Feature {
            on: false,
            strength,
        }
    }
    pub const fn on(strength: f32) -> Self {
        Feature { on: true, strength }
    }
}

/// Loudness presets for the master, by integrated LUFS.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoudnessPreset {
    /// EBU R128 / ATSC A/85 broadcast: -23 LUFS (-24 for ATSC; R128 here).
    Broadcast,
    /// Web video, -16 LUFS.
    Web,
    /// Streaming loud, -14 LUFS.
    WebLoud,
    /// Podcast (stereo), -16 LUFS.
    Podcast,
    Custom(f32),
}

impl LoudnessPreset {
    pub fn lufs(self) -> f32 {
        match self {
            LoudnessPreset::Broadcast => -23.0,
            LoudnessPreset::Web | LoudnessPreset::Podcast => -16.0,
            LoudnessPreset::WebLoud => -14.0,
            LoudnessPreset::Custom(v) => v.clamp(-40.0, -6.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MasterSettings {
    pub preset: LoudnessPreset,
    /// True-peak ceiling in dBTP.
    pub ceiling_dbtp: f32,
}

/// Everything the check-box panel sets for one feed or the master.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub kind: SourceKind,
    /// A/B: pass the (delayed) dry sound instead of the clean-up.
    pub bypass: bool,
    pub tone: Feature,
    pub level: Feature,
    pub noise: Feature,
    pub hum: Feature,
    pub gate: Feature,
    pub deess: Feature,
    pub room: Feature,
    pub feedback: Feature,
    /// For music feeds: used by the host's `Ducker`.
    pub ducking: Feature,
    /// For microphones: used by the host's `Masker`.
    pub masking: Feature,
    /// Master only: the loudness target and limiter.
    pub master: MasterSettings,
    /// Master: the loudness leveller on.
    pub loudness: Feature,
    /// Master: the true-peak limiter on.
    pub limiter: Feature,
    /// Seconds a Learn pass lasts.
    pub learn_seconds: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            kind: SourceKind::Auto,
            bypass: false,
            tone: Feature::off(0.5),
            level: Feature::off(0.5),
            noise: Feature::off(0.5),
            hum: Feature::off(1.0),
            gate: Feature::off(0.5),
            deess: Feature::off(0.5),
            room: Feature::off(0.4),
            feedback: Feature::off(0.6),
            ducking: Feature::off(0.5),
            masking: Feature::off(0.5),
            master: MasterSettings {
                preset: LoudnessPreset::Broadcast,
                ceiling_dbtp: -1.0,
            },
            loudness: Feature::off(0.5),
            limiter: Feature::off(1.0),
            learn_seconds: 10.0,
        }
    }
}

/// The named starting points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Microphone,
    CameraSound,
    Music,
    Master,
    /// Ordinary recordings (quick mode): a gentle microphone clean-up.
    QuickMic,
}

impl Settings {
    pub fn preset(p: Preset) -> Settings {
        let mut s = Settings::default();
        match p {
            Preset::Microphone => {
                s.kind = SourceKind::Voice;
                s.hum.on = true;
                s.noise.on = true;
                s.gate.on = true;
                s.deess.on = true;
                s.tone.on = true;
                s.level.on = true;
                s.feedback.on = true;
                s.masking.on = true;
            }
            Preset::CameraSound => {
                s.hum.on = true;
                s.noise.on = true;
                s.room.on = true;
                s.tone.on = true;
                s.level.on = true;
                s.feedback.on = true;
            }
            Preset::Music => {
                s.kind = SourceKind::Music;
                s.tone.on = true;
                s.level.on = true;
                s.ducking.on = true;
            }
            Preset::Master => {
                s.tone.on = true;
                s.level.on = true;
                s.level.strength = 0.3;
                s.loudness.on = true;
                s.limiter.on = true;
            }
            Preset::QuickMic => {
                s.kind = SourceKind::Voice;
                s.hum.on = true;
                s.noise.on = true;
                s.noise.strength = 0.6;
                s.gate.on = true;
                s.gate.strength = 0.3;
                s.level.on = true;
            }
        }
        s
    }

    /// Check that a settings value read from disk is sane (clamps strengths).
    pub fn sanitized(mut self) -> Settings {
        for f in [
            &mut self.tone,
            &mut self.level,
            &mut self.noise,
            &mut self.hum,
            &mut self.gate,
            &mut self.deess,
            &mut self.room,
            &mut self.feedback,
            &mut self.ducking,
            &mut self.masking,
            &mut self.loudness,
            &mut self.limiter,
        ] {
            f.strength = if f.strength.is_finite() {
                f.strength.clamp(0.0, 1.0)
            } else {
                0.5
            };
        }
        self.master.ceiling_dbtp = if self.master.ceiling_dbtp.is_finite() {
            self.master.ceiling_dbtp.clamp(-12.0, 0.0)
        } else {
            -1.0
        };
        self.learn_seconds = if self.learn_seconds.is_finite() {
            self.learn_seconds.clamp(1.0, 60.0)
        } else {
            10.0
        };
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A microphone, camera sound or music feed.
    Feed,
    /// The master: adds the loudness target and true-peak limiter.
    Master,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearnState {
    Idle,
    Learning,
    Learned,
}

/// What the clean-up is doing right now, for the "working" meters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub latency_samples: u32,
    pub kind: SourceKind,
    pub voice_probability: f32,
    pub noise_floor_db: f32,
    pub noise_reduction_db: f32,
    pub room_reduction_db: f32,
    pub tone_max_cut_db: f32,
    pub tone_max_boost_db: f32,
    pub resonance_cuts: u32,
    pub feedback_notches: u32,
    pub hum_hz: Option<f32>,
    pub hum_lines: u32,
    pub gate_reduction_db: f32,
    pub deess_reduction_db: f32,
    pub compressor_reduction_db: f32,
    pub compressor_ratio: f32,
    pub level_gain_db: f32,
    pub input_lufs: f32,
    pub output_lufs: f32,
    pub limiter_reduction_db: f32,
    pub learn: LearnState,
    pub frozen: bool,
    pub silent: bool,
}

/// Feature ids as the control surface names them.
pub const FEATURES: [&str; 11] = [
    "tone", "level", "noise", "hum", "gate", "deess", "room", "feedback", "ducking", "masking",
    "loudness",
];

impl Status {
    /// How hard a feature is working, 0 (idle or silent feed) to 1, for its meter.
    pub fn working(&self, feature: &str) -> f32 {
        if self.silent {
            return 0.0;
        }
        let v = match feature {
            "tone" => self.tone_max_cut_db.abs().max(self.tone_max_boost_db) / 6.0,
            "level" => (self.level_gain_db.abs() / 12.0).max(self.compressor_reduction_db / 8.0),
            "noise" => self.noise_reduction_db / 10.0,
            "hum" => (self.hum_lines.min(3)) as f32 / 3.0,
            "gate" => self.gate_reduction_db / 20.0,
            "deess" => self.deess_reduction_db / 8.0,
            "room" => self.room_reduction_db / 5.0,
            "feedback" => (self.feedback_notches.min(3)) as f32 / 3.0,
            "loudness" => self.level_gain_db.abs() / 12.0,
            "limiter" => self.limiter_reduction_db / 6.0,
            _ => 0.0,
        };
        v.clamp(0.0, 1.0)
    }
}

const CONTROL: u32 = 64;

pub struct Cleanup {
    rate: f32,
    chans: usize,
    role: Role,
    s: Settings,
    pending: Option<Settings>,
    hum: Vec<HumRemover>,
    spec: Vec<Spectral>,
    gate: Vec<Gate>,
    deess: Vec<DeEsser>,
    comp: Compressor,
    lev: Leveller,
    lim: Option<TruePeakLimiter>,
    dry: Vec<Delay>,
    mix: f32,
    latency: u32,
    ctl: u32,
    learn: LearnState,
    learn_left: u64,
    frozen: bool,
    silent_run: u32,
    silent: bool,
    // smoothed enable flags (a processor that is switched off stays in the chain as a delay)
    auto_level_on: bool,
}

impl Cleanup {
    /// `channels` is 1 (a feed) or 2 (the stereo master or a stereo feed; dynamics are linked).
    pub fn new(sample_rate: f32, channels: usize, role: Role, settings: Settings) -> Self {
        assert!((1..=2).contains(&channels));
        let rate = sample_rate;
        let s = settings.sanitized();
        let spec: Vec<Spectral> = (0..channels).map(|_| Spectral::new(rate)).collect();
        let gate: Vec<Gate> = (0..channels).map(|_| Gate::new(rate)).collect();
        let deess: Vec<DeEsser> = (0..channels).map(|_| DeEsser::new(rate)).collect();
        let lim = (role == Role::Master)
            .then(|| TruePeakLimiter::new(rate, channels, s.master.ceiling_dbtp));
        let latency = spec[0].latency()
            + gate[0].latency()
            + deess[0].latency()
            + lim.as_ref().map_or(0, |l| l.latency());
        let mut c = Cleanup {
            rate,
            chans: channels,
            role,
            comp: Compressor::new(rate, channels),
            lev: Leveller::new(rate, channels, -20.0),
            hum: (0..channels).map(|_| HumRemover::new(rate)).collect(),
            spec,
            gate,
            deess,
            lim,
            dry: (0..channels).map(|_| Delay::new(latency)).collect(),
            mix: if s.bypass { 0.0 } else { 1.0 },
            latency: latency as u32,
            s: s.clone(),
            pending: None,
            ctl: 0,
            learn: LearnState::Idle,
            learn_left: 0,
            frozen: false,
            silent_run: 0,
            silent: true,
            auto_level_on: false,
        };
        c.apply();
        c
    }

    pub fn channels(&self) -> usize {
        self.chans
    }

    pub fn settings(&self) -> &Settings {
        &self.s
    }

    /// New settings take effect at the next 64-sample control step.
    pub fn set_settings(&mut self, s: Settings) {
        self.pending = Some(s.sanitized());
    }

    /// Reported delay in samples: constant, whatever is ticked (an unticked stage stays a delay).
    pub fn latency_samples(&self) -> u32 {
        self.latency
    }

    /// Start a Learn pass: faster adaptation for `learn_seconds`, then the learned state is kept.
    pub fn learn(&mut self) {
        self.learn = LearnState::Learning;
        self.learn_left = (self.s.learn_seconds * self.rate) as u64;
        self.frozen = false;
        self.apply();
    }

    pub fn learn_state(&self) -> LearnState {
        self.learn
    }

    /// Hold the learned settings: nothing adapts until unfrozen.
    pub fn set_frozen(&mut self, on: bool) {
        self.frozen = on;
        if on && self.learn == LearnState::Learning {
            self.learn = LearnState::Learned;
            self.learn_left = 0;
        }
        self.apply();
    }

    pub fn frozen(&self) -> bool {
        self.frozen
    }

    pub fn status(&self) -> Status {
        let st = self.spec[0].status();
        let (kind, vp) = self.spec[0].kind();
        Status {
            latency_samples: self.latency,
            kind,
            voice_probability: vp,
            noise_floor_db: st.noise_floor_db,
            noise_reduction_db: st.noise_reduction_db,
            room_reduction_db: st.room_reduction_db,
            tone_max_cut_db: st.tone_max_cut_db,
            tone_max_boost_db: st.tone_max_boost_db,
            resonance_cuts: st.resonance_cuts,
            feedback_notches: st.feedback_notches,
            hum_hz: self.hum[0].detected_hz(),
            hum_lines: self.hum[0].lines(),
            gate_reduction_db: self.gate[0].reduction_db(),
            deess_reduction_db: self.deess[0].reduction_db(),
            compressor_reduction_db: self.comp.gain_reduction_db(),
            compressor_ratio: self.comp.ratio(),
            level_gain_db: self.lev.gain_db(),
            input_lufs: self.lev.input_lufs(),
            output_lufs: self.lev.output_lufs(),
            limiter_reduction_db: 0.0,
            learn: self.learn,
            frozen: self.frozen,
            silent: self.silent,
        }
    }

    /// Deepest limiter gain reduction in dB since the last call (master).
    pub fn take_limiter_reduction_db(&mut self) -> f32 {
        match &mut self.lim {
            Some(l) => -20.0 * l.take_reduction().max(1e-6).log10(),
            None => 0.0,
        }
    }

    fn apply(&mut self) {
        if let Some(p) = self.pending.take() {
            self.s = p;
        }
        let s = self.s.clone();
        let learning = self.learn == LearnState::Learning;
        let frozen = self.frozen;
        let on = |f: &Feature| f.on.then_some(f.strength);
        for c in 0..self.chans {
            self.spec[c].set_params(SpectralParams {
                noise: on(&s.noise),
                room: on(&s.room),
                tone: on(&s.tone),
                feedback: on(&s.feedback),
                kind: s.kind,
                learning,
                frozen,
            });
            self.hum[c].enabled = s.hum.on;
            self.hum[c].set_strength(s.hum.strength);
            self.hum[c].frozen = frozen;
            self.gate[c].set_strength(s.gate.strength);
            self.gate[c].frozen = frozen;
            self.gate[c].learning = learning;
            self.deess[c].set_strength(s.deess.strength);
            self.deess[c].frozen = frozen;
            self.deess[c].learning = learning;
        }
        self.comp.set_strength(s.level.strength);
        self.comp.frozen = frozen;
        self.comp.learning = learning;
        self.lev.frozen = frozen;
        self.lev.learning = learning;
        if self.role == Role::Master {
            self.lev.set_master(true);
            self.lev.set_target(s.master.preset.lufs());
            self.lev.set_strength(s.loudness.strength);
            if let Some(l) = &mut self.lim {
                l.set_ceiling_db(s.master.ceiling_dbtp);
            }
            self.auto_level_on = s.loudness.on;
        } else {
            // a feed levels to a sensible mic/program level
            let target = match s.kind {
                SourceKind::Voice => -20.0,
                _ => -22.0,
            };
            self.lev.set_target(target);
            self.lev.set_strength(s.level.strength);
            self.auto_level_on = s.level.on;
        }
    }

    /// Process a mono feed in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        assert_eq!(self.chans, 1);
        let mut frame = [0.0f32; 2];
        for x in buf.iter_mut() {
            frame[0] = *x;
            self.tick(&mut frame);
            *x = frame[0];
        }
    }

    /// Process a stereo pair in place (the two slices must be the same length).
    pub fn process_stereo(&mut self, l: &mut [f32], r: &mut [f32]) {
        assert_eq!(self.chans, 2);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let mut frame = [*a, *b];
            self.tick(&mut frame);
            *a = frame[0];
            *b = frame[1];
        }
    }

    #[inline]
    fn tick(&mut self, frame: &mut [f32; 2]) {
        if self.ctl == 0 {
            self.apply();
        }
        self.ctl = (self.ctl + 1) % CONTROL;
        if self.learn == LearnState::Learning {
            if self.learn_left == 0 {
                self.learn = LearnState::Learned;
                self.apply();
            } else {
                self.learn_left -= 1;
            }
        }
        let n = self.chans;
        let mut peak = 0.0f32;
        for x in frame[..n].iter_mut() {
            *x = sanitize(*x);
            peak = peak.max(x.abs());
        }
        if peak < 1e-7 {
            self.silent_run = self.silent_run.saturating_add(1);
            self.silent = self.silent_run > (self.rate * 0.5) as u32;
        } else {
            self.silent_run = 0;
            self.silent = false;
        }
        let dry = *frame;
        let s = &self.s;
        let (hum_on, gate_on, deess_on, comp_on) = (s.hum.on, s.gate.on, s.deess.on, s.level.on);
        for c in 0..n {
            let mut x = frame[c];
            if hum_on || self.hum[c].detected_hz().is_some() {
                x = self.hum[c].tick(x);
            }
            x = self.spec[c].tick(x);
            x = self.gate[c].tick(x, gate_on);
            x = self.deess[c].tick(x, deess_on);
            frame[c] = x;
        }
        let g = self.comp.gain_for(&frame[..n], comp_on);
        for x in frame[..n].iter_mut() {
            *x *= g;
        }
        let lg = self.lev.gain_for(&frame[..n], self.auto_level_on);
        for x in frame[..n].iter_mut() {
            *x *= lg;
        }
        if let Some(l) = &mut self.lim {
            if self.s.limiter.on {
                l.tick(&mut frame[..n]);
            } else {
                // stay a plain delay when off, so latency does not move
                let mut tmp = [frame[0], frame[1]];
                l.tick_delay_only(&mut tmp[..n]);
                frame[..n].copy_from_slice(&tmp[..n]);
            }
        }
        self.lev.observe_output(&frame[..n]);
        self.mix = slew(
            self.mix,
            if self.s.bypass { 0.0 } else { 1.0 },
            1.0 / (0.02 * self.rate),
        );
        for c in 0..n {
            let d = self.dry[c].tick(dry[c]);
            let wet = frame[c];
            frame[c] = crate::dsp::flush(if self.mix >= 1.0 {
                wet
            } else if self.mix <= 0.0 {
                d
            } else {
                d + self.mix * (wet - d)
            });
        }
        let _ = (gate::LOOKAHEAD_S, deess::LOOKAHEAD_S);
    }
}
