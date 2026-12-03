//! The interface a speech recogniser plugs into (Vosk, whisper.cpp, a browser build of either),
//! and a deterministic fake for tests. Real engines live outside this crate: they only have to
//! turn audio into [`Hypothesis`] values.

use std::collections::VecDeque;

use studio_core::time::Micros;

use crate::keyword::Hypothesis;

pub trait Recogniser {
    /// Limit recognition to these phrases (a grammar-limited engine uses it; others may ignore it).
    fn set_phrases(&mut self, phrases: &[String]);
    /// Feed mono 16-bit audio; `at` is the show-clock time of its first sample. Returns whatever
    /// the engine recognised so far.
    fn accept(&mut self, at: Micros, pcm: &[i16], sample_rate: u32) -> Vec<Hypothesis>;
    /// Drop any partial recognition.
    fn reset(&mut self);
}

/// A recogniser that "hears" a script: each entry is emitted once the audio fed in reaches its
/// time. Deterministic, so the whole standby chain can be tested without a model.
#[derive(Clone, Debug, Default)]
pub struct FakeRecogniser {
    script: VecDeque<Hypothesis>,
    pub phrases: Vec<String>,
    pub samples_fed: u64,
    pub resets: u32,
}

impl FakeRecogniser {
    /// `(time, text, confidence)` in order of time.
    pub fn new(script: &[(Micros, &str, f32)]) -> Self {
        FakeRecogniser {
            script: script
                .iter()
                .map(|&(at, t, c)| Hypothesis {
                    text: t.into(),
                    confidence: c,
                    at,
                })
                .collect(),
            ..Default::default()
        }
    }
}

impl Recogniser for FakeRecogniser {
    fn set_phrases(&mut self, phrases: &[String]) {
        self.phrases = phrases.to_vec();
    }

    fn accept(&mut self, at: Micros, pcm: &[i16], sample_rate: u32) -> Vec<Hypothesis> {
        self.samples_fed += pcm.len() as u64;
        let end = at + pcm.len() as u64 * 1_000_000 / sample_rate.max(1) as u64;
        let mut out = vec![];
        while self.script.front().is_some_and(|h| h.at <= end) {
            out.extend(self.script.pop_front());
        }
        out
    }

    fn reset(&mut self) {
        self.resets += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_script_entries_as_audio_reaches_them() {
        let mut r = FakeRecogniser::new(&[(500_000, "a", 0.9), (1_500_000, "b", 0.9)]);
        let chunk = vec![0i16; 8000]; // 0.5 s at 16 kHz
        assert!(!r.accept(0, &chunk, 16_000).is_empty());
        assert!(r.accept(500_000, &chunk, 16_000).is_empty());
        let got = r.accept(1_000_000, &chunk, 16_000);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].text, "b");
        assert_eq!(r.samples_fed, 24_000);
    }

    #[test]
    fn records_grammar_and_resets() {
        let mut r = FakeRecogniser::default();
        r.set_phrases(&["x".into()]);
        r.reset();
        assert_eq!((r.phrases.len(), r.resets), (1, 1));
    }
}
