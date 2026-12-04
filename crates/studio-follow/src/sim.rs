//! Deterministic generators of recogniser output with known truth, for tests (and for the replay
//! test mode's self-checks). A sung or spoken structure goes in; the word stream a recogniser
//! might hand back, with injected errors, comes out together with when each slide really began.

use crate::model::{Micros, Moved, Section, TimedWord};
use crate::text;

/// A small deterministic generator (no dependencies).
#[derive(Clone, Debug)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u32(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    pub fn f32(&mut self) -> f32 {
        self.next_u32() as f32 / (1u64 << 31) as f32
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u32() as usize) % n.max(1)
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }
}

#[derive(Clone, Debug)]
pub struct Errors {
    pub drop: f32,
    pub substitute: f32,
    /// A word is also heard a moment later (a harmony voice, an echo).
    pub duplicate: f32,
    /// A word the lyrics do not contain is heard.
    pub insert: f32,
    pub filler: f32,
    /// Chance per word to start a run of low-confidence words.
    pub dip: f32,
    pub dip_len: usize,
    pub base_confidence: f32,
}

impl Errors {
    pub fn clean() -> Self {
        Errors {
            drop: 0.0,
            substitute: 0.0,
            duplicate: 0.0,
            insert: 0.0,
            filler: 0.0,
            dip: 0.0,
            dip_len: 0,
            base_confidence: 0.9,
        }
    }
    /// A noisy but workable sung recognition: about a quarter of words lost or wrong.
    pub fn noisy() -> Self {
        Errors {
            drop: 0.12,
            substitute: 0.12,
            duplicate: 0.08,
            insert: 0.05,
            filler: 0.05,
            dip: 0.03,
            dip_len: 5,
            base_confidence: 0.8,
        }
    }
}

pub struct Generated {
    pub words: Vec<TimedWord>,
    /// `(time the slide's first word is sung, section index)`.
    pub truth: Vec<(Micros, usize)>,
    pub end_us: Micros,
}

const JUNK: [&str; 12] = [
    "the", "love", "going", "morning", "water", "thunder", "silver", "carry", "window", "river",
    "broken", "number",
];

/// Sing (or speak) `order` (indices into `sections`) with the given errors. `word_us` is the
/// time per word; lines and sections are separated by pauses.
pub fn perform(
    sections: &[Section],
    order: &[usize],
    err: &Errors,
    seed: u64,
    word_us: Micros,
    start_us: Micros,
) -> Generated {
    let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) ^ 0xA5A5);
    let mut t = start_us;
    let mut words = vec![];
    let mut truth: Vec<(Micros, usize)> = vec![];
    let mut dip_left = 0usize;
    for &si in order {
        let mut first = true;
        for line in &sections[si].lines {
            for w in text::words(line) {
                let at = t;
                t += word_us + (rng.below(100) as u64) * word_us / 600;
                if first {
                    if truth.last().map(|x| &sections[x.1].lines) != Some(&sections[si].lines) {
                        truth.push((at, si));
                    }
                    first = false;
                }
                let mut conf = err.base_confidence - rng.f32() * 0.1;
                if dip_left > 0 {
                    dip_left -= 1;
                    conf = 0.1 + rng.f32() * 0.2;
                } else if rng.chance(err.dip) {
                    dip_left = err.dip_len;
                }
                if rng.chance(err.drop) {
                    continue;
                }
                let mut heard = w.clone();
                if rng.chance(err.substitute) {
                    heard = match rng.below(2) {
                        0 => JUNK[rng.below(JUNK.len())].to_string(),
                        _ => {
                            let mut s: Vec<char> = w.chars().collect();
                            let k = rng.below(s.len());
                            s[k] = 'x';
                            s.into_iter().collect()
                        }
                    };
                    conf = conf.min(0.5);
                }
                words.push(TimedWord::new(&heard, at, at + word_us * 8 / 10, conf));
                if rng.chance(err.duplicate) {
                    words.push(TimedWord::new(
                        &heard,
                        at + word_us / 5,
                        at + word_us,
                        conf * 0.6,
                    ));
                }
                if rng.chance(err.insert) {
                    let j = JUNK[rng.below(JUNK.len())];
                    words.push(TimedWord::new(j, at + word_us / 2, at + word_us, 0.4));
                }
                if rng.chance(err.filler) {
                    words.push(TimedWord::new(
                        "oh",
                        at + word_us / 3,
                        at + word_us / 2,
                        0.6,
                    ));
                }
            }
            t += word_us * 6 / 10;
        }
        t += word_us * 3;
    }
    words.sort_by_key(|w| w.start_us);
    Generated {
        words,
        truth,
        end_us: t,
    }
}

/// A presenter who talks about each slide: for each `(section index, extra tangent words)` the
/// text of the slide is paraphrased loosely (words kept with probability `keep`) interleaved with
/// unrelated filler talk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
    pub truth_steps: usize,
    pub advances: usize,
    pub correct: usize,
    pub wrong: usize,
    pub missed: usize,
    pub mean_delay_us: u64,
    pub max_delay_us: u64,
}

/// Compare advances to when the slides really changed. An advance is *correct* when it goes to
/// the section the truth shows at that moment (allowing `early_us` before it) and *wrong* otherwise;
/// a truth step with no correct advance within `late_us` is *missed*.
pub fn score(
    moves: &[Moved],
    truth: &[(Micros, usize)],
    early_us: Micros,
    late_us: Micros,
) -> Score {
    let mut s = Score {
        truth_steps: truth.len(),
        advances: moves.len(),
        ..Default::default()
    };
    let active = |t: Micros| -> Option<usize> {
        truth
            .iter()
            .rev()
            .find(|(at, _)| *at <= t + early_us)
            .map(|x| x.1)
    };
    let mut delays = vec![];
    for m in moves {
        if active(m.at_us) == Some(m.to) {
            s.correct += 1;
        } else {
            s.wrong += 1;
        }
    }
    for (i, &(at, sec)) in truth.iter().enumerate() {
        let next_at = truth.get(i + 1).map(|x| x.0).unwrap_or(u64::MAX);
        let hit = moves.iter().find(|m| {
            m.to == sec && m.at_us + early_us >= at && m.at_us < next_at.saturating_add(early_us)
        });
        match hit {
            Some(m) if m.at_us.saturating_sub(at) <= late_us => {
                delays.push(m.at_us.saturating_sub(at));
            }
            _ => s.missed += 1,
        }
    }
    if !delays.is_empty() {
        s.mean_delay_us = delays.iter().sum::<u64>() / delays.len() as u64;
        s.max_delay_us = *delays.iter().max().unwrap();
    }
    s
}

const NEUTRAL: [&str; 24] = [
    "so", "you", "know", "and", "today", "we", "see", "that", "the", "when", "think", "about",
    "it", "is", "really", "friends", "because", "what", "this", "means", "for", "us", "now",
    "again",
];
const TANGENT: [&str; 20] = [
    "golf",
    "yesterday",
    "fishing",
    "weekend",
    "grandfather",
    "lake",
    "truck",
    "engine",
    "pizza",
    "basketball",
    "vacation",
    "airport",
    "puppy",
    "garden",
    "tomato",
    "hammer",
    "garage",
    "movie",
    "cousin",
    "marathon",
];

/// One stretch of a talk: speak about `slide` for `sentences`, preceded by `tangent_words` of
/// unrelated talk (a story, a joke).
#[derive(Clone, Copy, Debug)]
pub struct Talk {
    pub slide: usize,
    pub sentences: usize,
    pub tangent_words: usize,
}

/// A presenter following (loosely) the prepared slides: the slide's own words and its notes are
/// kept with probability `keep` in each sentence, mixed with neutral talk.
pub fn speak(
    slides: &[(String, String)],
    talks: &[Talk],
    keep: f32,
    err: &Errors,
    seed: u64,
    word_us: Micros,
) -> Generated {
    let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) ^ 0x5151);
    let mut t = 1_000_000;
    let mut words = vec![];
    let mut truth: Vec<(Micros, usize)> = vec![];
    let push =
        |w: &str, t: &mut Micros, rng: &mut Rng, words: &mut Vec<TimedWord>, err: &Errors| {
            let at = *t;
            *t += word_us + rng.below(100) as u64 * word_us / 500;
            if rng.chance(err.drop) {
                return;
            }
            let mut h = w.to_string();
            let mut conf = err.base_confidence - rng.f32() * 0.15;
            if rng.chance(err.substitute) {
                h = TANGENT[rng.below(TANGENT.len())].to_string();
                conf = conf.min(0.5);
            }
            words.push(TimedWord::new(&h, at, at + word_us * 8 / 10, conf));
        };
    for talk in talks {
        for _ in 0..talk.tangent_words {
            let w = TANGENT[rng.below(TANGENT.len())];
            push(w, &mut t, &mut rng, &mut words, err);
            if rng.chance(0.5) {
                let n = NEUTRAL[rng.below(NEUTRAL.len())];
                push(n, &mut t, &mut rng, &mut words, err);
            }
        }
        let (text_s, notes_s) = &slides[talk.slide];
        let keys: Vec<String> = text::words(&format!("{text_s} {notes_s}"))
            .into_iter()
            .filter(|w| !text::is_stopword(w) && w.len() > 2)
            .collect();
        let mut first = true;
        for _ in 0..talk.sentences {
            let len = 9 + rng.below(6);
            for _ in 0..len {
                let w = if rng.chance(keep) && !keys.is_empty() {
                    keys[rng.below(keys.len())].clone()
                } else {
                    NEUTRAL[rng.below(NEUTRAL.len())].to_string()
                };
                if first {
                    truth.push((t, talk.slide));
                    first = false;
                }
                push(&w, &mut t, &mut rng, &mut words, err);
            }
            t += word_us * 2;
        }
        t += word_us * 3;
    }
    Generated {
        words,
        truth,
        end_us: t,
    }
}
