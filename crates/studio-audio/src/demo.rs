//! Built-in sample sources for a demo studio: a voice-like bed and a music-like bed, generated on
//! the fly (no files, no licences). They give a new install moving meters and a recording or a
//! marketing capture something to show. Deterministic: the same blocks every time.

use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemoKind {
    /// Talking: syllable-sized bursts of a buzzing voice with vowel colours, and short pauses.
    Voice,
    /// A slow chord progression with a soft pad and a plucked top line.
    Music,
}

impl DemoKind {
    pub fn parse(s: &str) -> Option<DemoKind> {
        match s {
            "voice" => Some(DemoKind::Voice),
            "music" => Some(DemoKind::Music),
            _ => None,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            DemoKind::Voice => "voice",
            DemoKind::Music => "music",
        }
    }
}

pub struct DemoSource {
    kind: DemoKind,
    rate: f32,
    n: u64,
    seed: u32,
}

impl DemoSource {
    pub fn new(kind: DemoKind, rate: u32) -> Self {
        DemoSource {
            kind,
            rate: rate as f32,
            n: 0,
            seed: 0x1234_5678,
        }
    }

    pub fn kind(&self) -> DemoKind {
        self.kind
    }

    fn rand(&mut self) -> f32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / (1u32 << 24) as f32
    }

    /// The next `frames` mono samples.
    pub fn next_block(&mut self, frames: usize) -> Vec<f32> {
        (0..frames).map(|_| self.sample()).collect()
    }

    fn sample(&mut self) -> f32 {
        let t = self.n as f32 / self.rate;
        self.n += 1;
        match self.kind {
            DemoKind::Voice => {
                // a syllable every 0.28 s, the last of every six left out (a breath); the pitch
                // moves a little per syllable; three formants give it a vowel colour
                let syl = (t / 0.28) as u32;
                let within = (t % 0.28) / 0.28;
                let pause = syl % 6 == 5;
                let env = if pause {
                    0.0
                } else {
                    (within * 12.0).min(1.0) * (1.0 - within).powf(0.6)
                };
                let f0 = 105.0 + 22.0 * (((syl * 7) % 5) as f32) + 8.0 * (TAU * 0.7 * t).sin();
                let vowel = [
                    (700.0, 1100.0),
                    (400.0, 2000.0),
                    (300.0, 800.0),
                    (550.0, 1500.0),
                ][(syl % 4) as usize];
                let mut v = 0.0;
                for h in 1..=24u32 {
                    let f = f0 * h as f32;
                    let g = (-((f - vowel.0) / 220.0).powi(2)).exp()
                        + 0.7 * (-((f - vowel.1) / 320.0).powi(2)).exp()
                        + 0.12 * (-((f - 2800.0) / 500.0).powi(2)).exp();
                    v += g * (TAU * f * t).sin() / (h as f32).sqrt();
                }
                let breath = (self.rand() - 0.5) * 0.004;
                0.12 * env * v + breath
            }
            DemoKind::Music => {
                // four chords, two seconds each; pad plus a plucked arpeggio on the beat
                const CHORDS: [[f32; 3]; 4] = [
                    [220.0, 261.63, 329.63],
                    [174.61, 220.0, 261.63],
                    [196.0, 246.94, 293.66],
                    [164.81, 207.65, 246.94],
                ];
                let bar = (t / 2.0) as usize % 4;
                let c = CHORDS[bar];
                let in_bar = t % 2.0;
                let swell =
                    (in_bar * 4.0).min(1.0) * (1.0 - ((in_bar - 1.7).max(0.0) * 3.3).min(1.0));
                let pad: f32 = c
                    .iter()
                    .map(|f| (TAU * f * t).sin() + 0.4 * (TAU * 2.0 * f * t).sin())
                    .sum();
                let beat = in_bar % 0.5;
                let pluck_env = (-beat * 9.0).exp();
                let note = c[((in_bar / 0.5) as usize) % 3] * 2.0;
                let pluck = (TAU * note * t).sin() * pluck_env;
                0.045 * swell * pad + 0.12 * pluck
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms_db(v: &[f32]) -> f32 {
        let e = v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32;
        10.0 * e.max(1e-12).log10()
    }

    fn windows(kind: DemoKind) -> Vec<f32> {
        let mut s = DemoSource::new(kind, 48_000);
        let all = s.next_block(48_000 * 12);
        assert!(
            all.iter().all(|x| x.is_finite() && x.abs() <= 1.0),
            "{kind:?} stays in range"
        );
        all.chunks(4_800).map(rms_db).collect()
    }

    #[test]
    fn both_sources_are_audible_not_hot_and_move_so_meters_move() {
        for kind in [DemoKind::Voice, DemoKind::Music] {
            let w = windows(kind);
            let (lo, hi) = w
                .iter()
                .fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(*x), h.max(*x)));
            println!("{kind:?}: 100 ms levels {lo:.1} to {hi:.1} dB");
            assert!(
                hi > -30.0 && hi < -6.0,
                "{kind:?} peaks at a sensible level: {hi}"
            );
            assert!(hi - lo > 6.0, "{kind:?} moves: {lo} to {hi}");
        }
    }

    #[test]
    fn the_voice_pauses_and_the_blocks_join_without_a_jump() {
        let mut a = DemoSource::new(DemoKind::Voice, 48_000);
        let whole = a.next_block(48_000 * 4);
        let mut b = DemoSource::new(DemoKind::Voice, 48_000);
        let mut parts = vec![];
        for n in [1, 480, 1599, 1600, 77] {
            parts.extend(b.next_block(n));
        }
        assert_eq!(
            &whole[..parts.len()],
            &parts[..],
            "chunking does not change the sound"
        );
        // a breath: some 100 ms window is nearly silent
        let quiet = whole.chunks(4_800).any(|c| rms_db(c) < -50.0);
        assert!(quiet, "the voice has pauses");
        assert_eq!(DemoKind::parse("voice"), Some(DemoKind::Voice));
        assert_eq!(DemoKind::parse("x"), None);
    }
}
