//! Turning a recogniser's output into cues.

use crate::cue::{Cue, Micros, Word};
use crate::rules::{break_lines, Rules};

/// Streaming captioner. Feed it partial text as it arrives and finished utterances (words with
/// times); it returns cues. Cues from [`Captioner::finish`] are final and never overlap.
pub struct Captioner {
    rules: Rules,
    next_id: u64,
    /// The utterance currently being spoken, if a partial has been seen.
    open: Option<(u64, Micros)>,
    last_end: Micros,
}

impl Captioner {
    pub fn new(rules: Rules) -> Self {
        Captioner {
            rules,
            next_id: 1,
            open: None,
            last_end: 0,
        }
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Partial text at show time `at`: a provisional cue that grows as more is heard. Same `id`
    /// until [`Captioner::finish`].
    pub fn partial(&mut self, at: Micros, text: &str) -> Option<Cue> {
        let text = clean(text);
        if text.is_empty() {
            return None;
        }
        let (id, start) = *self.open.get_or_insert_with(|| {
            let id = self.next_id;
            self.next_id += 1;
            (id, at.max(self.last_end))
        });
        // Only the tail that fits is shown while the phrase is still being spoken.
        let shown = tail_that_fits(&text, &self.rules);
        Some(Cue {
            id,
            start_us: start,
            end_us: at + self.rules.provisional_hold_us,
            text: shown,
            provisional: true,
        })
    }

    /// A finished utterance. Returns its final cues (the first carries the id of the provisional
    /// cue, if any, so the consumer replaces it).
    pub fn finish(&mut self, words: &[Word]) -> Vec<Cue> {
        if words.is_empty() {
            self.open = None;
            return vec![];
        }
        let id = match self.open.take() {
            Some((id, _)) => id,
            None => {
                let id = self.next_id;
                self.next_id += 1;
                id
            }
        };
        let r = &self.rules;
        // Group words into blocks.
        let mut blocks: Vec<Vec<&Word>> = vec![vec![]];
        for w in words {
            let cur = blocks.last().unwrap();
            let split = match cur.last() {
                None => false,
                Some(prev) => {
                    let text_len = join(cur.iter().map(|w| w.text.as_str())).chars().count()
                        + 1
                        + w.text.chars().count();
                    w.start_us.saturating_sub(prev.end_us) >= r.gap_break_us
                        || text_len > r.max_chars()
                        || w.end_us.saturating_sub(cur[0].start_us) > r.max_duration_us
                        || break_lines(
                            &join(cur.iter().map(|w| w.text.as_str()).chain([w.text.as_str()])),
                            r.max_chars_per_line,
                            r.max_lines,
                        )
                        .is_none()
                }
            };
            if split {
                blocks.push(vec![]);
            }
            blocks.last_mut().unwrap().push(w);
        }
        let mut cues: Vec<Cue> = blocks
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let text = capitalise(&join(b.iter().map(|w| w.text.as_str())));
                Cue {
                    id: if i == 0 { id } else { self.next_id_bump() },
                    start_us: b[0].start_us.max(self.last_end),
                    end_us: b.last().unwrap().end_us,
                    text: break_lines(&text, self.rules.max_chars_per_line, self.rules.max_lines)
                        .unwrap_or(text),
                    provisional: false,
                }
            })
            .collect();
        // Timing rules: reading speed and minimum duration, without running into the next cue.
        let n = cues.len();
        for i in 0..n {
            let limit = if i + 1 < n {
                cues[i + 1].start_us
            } else {
                Micros::MAX
            };
            let need = ((cues[i].chars() as f64 / self.rules.max_cps as f64) * 1e6) as Micros;
            let want = need
                .max(self.rules.min_duration_us)
                .min(self.rules.max_duration_us);
            let end = cues[i].end_us.max(cues[i].start_us + want).min(limit);
            cues[i].end_us = end.max(cues[i].start_us + 1);
        }
        self.last_end = cues.last().map_or(self.last_end, |c| c.end_us);
        cues
    }

    fn next_id_bump(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

fn join<'a>(w: impl Iterator<Item = &'a str>) -> String {
    w.collect::<Vec<_>>().join(" ")
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The last words of `text` that fit the caption box.
fn tail_that_fits(text: &str, r: &Rules) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    for start in 0..words.len() {
        let t = capitalise(&words[start..].join(" "));
        if let Some(b) = break_lines(&t, r.max_chars_per_line, r.max_lines) {
            return b;
        }
    }
    capitalise(words.last().copied().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(t: &str, s: u64, e: u64) -> Word {
        Word {
            text: t.into(),
            start_us: s * 1000,
            end_us: e * 1000,
            confidence: 0.9,
        }
    }

    #[test]
    fn a_short_phrase_becomes_one_capitalised_cue_with_a_minimum_duration() {
        let mut c = Captioner::new(Rules::default());
        let cues = c.finish(&[
            w("we", 1000, 1200),
            w("are", 1200, 1400),
            w("back", 1400, 1700),
        ]);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "We are back");
        assert_eq!(cues[0].start_us, 1_000_000);
        assert_eq!(
            cues[0].end_us, 2_000_000,
            "stretched to the one second minimum"
        );
        assert!(!cues[0].provisional);
    }

    #[test]
    fn a_pause_starts_a_new_cue() {
        let mut c = Captioner::new(Rules::default());
        let cues = c.finish(&[
            w("hello", 0, 400),
            w("there", 400, 800),
            w("again", 2500, 2900),
        ]);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[1].text, "Again");
        assert!(cues[0].end_us <= cues[1].start_us);
    }

    #[test]
    fn long_speech_splits_into_cues_that_fit_the_box() {
        let mut c = Captioner::new(Rules::default());
        let words: Vec<Word> = (0..40)
            .map(|i| w("wonderful", i * 300, i * 300 + 280))
            .collect();
        let cues = c.finish(&words);
        assert!(cues.len() >= 4);
        for q in &cues {
            assert!(q.text.lines().count() <= 2);
            assert!(q.text.lines().all(|l| l.chars().count() <= 42), "{q:?}");
            assert!(q.duration_us() <= 7_000_000);
        }
        assert!(
            cues.windows(2).all(|p| p[0].end_us <= p[1].start_us),
            "no overlaps"
        );
    }

    #[test]
    fn dense_text_is_held_longer_to_be_readable() {
        let mut c = Captioner::new(Rules::default());
        // 34 characters in a quarter of a second: needs 2 s at 17 characters per second.
        let cues = c.finish(&[
            w("extraordinarily", 0, 100),
            w("complicated", 100, 250),
            w("words", 250, 300),
        ]);
        assert!(cues[0].duration_us() >= 1_900_000, "{:?}", cues[0]);
    }

    #[test]
    fn extension_never_runs_into_the_next_cue() {
        let mut c = Captioner::new(Rules::default());
        let cues = c.finish(&[w("one", 0, 100), w("two", 600, 700)]);
        assert_eq!(cues.len(), 1, "gap under the break limit stays together");
        let cues = c.finish(&[w("a", 5000, 5100), w("b", 6000, 6100), w("c", 6200, 6300)]);
        assert!(cues.windows(2).all(|p| p[0].end_us <= p[1].start_us));
    }

    #[test]
    fn partials_grow_under_one_id_and_the_final_replaces_them() {
        let mut c = Captioner::new(Rules::default());
        let a = c.partial(1_000_000, "good").unwrap();
        let b = c.partial(1_400_000, "good morning").unwrap();
        assert_eq!((a.id, a.start_us), (b.id, b.start_us));
        assert!(a.provisional && b.text == "Good morning");
        assert_eq!(b.end_us, 1_400_000 + 1_500_000);
        let f = c.finish(&[w("good", 1000, 1300), w("morning", 1300, 1800)]);
        assert_eq!(f[0].id, a.id);
        assert!(!f[0].provisional);
        // a new utterance gets a new id
        assert_ne!(c.partial(9_000_000, "next").unwrap().id, a.id);
    }

    #[test]
    fn a_long_partial_shows_only_the_tail_that_fits() {
        let mut c = Captioner::new(Rules::default());
        let p = c.partial(0, &"alpha beta gamma delta ".repeat(10)).unwrap();
        assert!(p.text.lines().all(|l| l.chars().count() <= 42) && p.text.lines().count() <= 2);
    }

    #[test]
    fn empty_input_makes_no_cues() {
        let mut c = Captioner::new(Rules::default());
        assert!(c.partial(0, "  ").is_none());
        assert!(c.finish(&[]).is_empty());
    }
}
