//! Low-latency words from a recogniser that gives partial text while the person is still singing
//! or speaking, and timed words when it finishes a phrase. Words are passed on as soon as they
//! are stable (every word but the last of a partial), and the final result adds only what was
//! not yet passed on.

use crate::model::{Micros, TimedWord};

#[derive(Debug, Default)]
pub struct PartialFeeder {
    passed: usize,
}

impl PartialFeeder {
    pub fn new() -> Self {
        Self::default()
    }

    /// A partial hypothesis at show time `at`. Returns the newly stable words.
    pub fn partial(&mut self, at: Micros, text: &str) -> Vec<TimedWord> {
        let toks: Vec<&str> = text.split_whitespace().collect();
        let stable = toks.len().saturating_sub(1);
        if stable <= self.passed {
            return vec![];
        }
        let fresh = &toks[self.passed..stable];
        let step = 300_000u64;
        let n = fresh.len() as u64;
        let out = fresh
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let end = at.saturating_sub(step * (n - i as u64));
                TimedWord::new(w, end.saturating_sub(step * 8 / 10), end, 0.6)
            })
            .collect();
        self.passed = stable;
        out
    }

    /// The recogniser finished a phrase: the words it did not already hand over.
    pub fn finished(&mut self, words: &[TimedWord]) -> Vec<TimedWord> {
        let out = words.iter().skip(self.passed).cloned().collect();
        self.passed = 0;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_each_word_once_and_holds_back_the_unstable_last() {
        let mut f = PartialFeeder::new();
        assert!(f.partial(1_000_000, "lift").is_empty());
        let a = f.partial(1_500_000, "lift your");
        assert_eq!(
            a.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(),
            ["lift"]
        );
        let b = f.partial(2_500_000, "lift your voice for the");
        assert_eq!(
            b.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(),
            ["your", "voice", "for"]
        );
        assert!(b.windows(2).all(|p| p[0].end_us <= p[1].end_us));
        let fin = vec![
            TimedWord::new("lift", 1, 2, 0.9),
            TimedWord::new("your", 2, 3, 0.9),
            TimedWord::new("voice", 3, 4, 0.9),
            TimedWord::new("for", 4, 5, 0.9),
            TimedWord::new("the", 5, 6, 0.9),
            TimedWord::new("lantern", 6, 7, 0.9),
        ];
        let rest = f.finished(&fin);
        assert_eq!(
            rest.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(),
            ["the", "lantern"]
        );
        assert!(f.partial(9_000_000, "carry the").len() == 1);
    }
}
