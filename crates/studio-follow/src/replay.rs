//! Replay test mode: run a recorded service (a timestamped transcript, or audio through a
//! recogniser) through the autopilot and report where it would have advanced.

use crate::controller::{Advance, Autopilot};
use crate::follower::Follower;
use crate::model::{Micros, TimedWord};

#[derive(Clone, Debug, PartialEq)]
pub struct ReplayReport {
    pub advances: Vec<Advance>,
    pub final_slide: Option<usize>,
    pub words: usize,
    pub duration_us: Micros,
}

/// Parse a transcript. One utterance per line: `start[-end] [@confidence] words...`, times in
/// seconds. Without an end time the words are spaced 0.4 s apart. Blank lines and `#` comments are skipped.
pub fn parse_transcript(text: &str) -> Vec<TimedWord> {
    let mut out = vec![];
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(times) = parts.next() else { continue };
        let (s, e) = match times.split_once('-') {
            Some((a, b)) => (a.parse::<f64>().ok(), b.parse::<f64>().ok()),
            None => (times.parse::<f64>().ok(), None),
        };
        let Some(start) = s else { continue };
        let rest: Vec<&str> = parts.collect();
        let (conf, words) = match rest.first() {
            Some(c) if c.starts_with('@') => (c[1..].parse::<f32>().unwrap_or(0.9), &rest[1..]),
            _ => (0.9, &rest[..]),
        };
        if words.is_empty() {
            continue;
        }
        let step = match e {
            Some(e) if e > start => (e - start) / words.len() as f64,
            _ => 0.4,
        };
        for (i, w) in words.iter().enumerate() {
            let a = ((start + step * i as f64) * 1e6) as u64;
            out.push(TimedWord::new(w, a, a + (step * 0.8 * 1e6) as u64, conf));
        }
    }
    out.sort_by_key(|w| w.start_us);
    out
}

/// Run `words` through the autopilot (which should be armed by the caller or here) as if live:
/// each word is delivered at its own end time, with ticks in between.
pub fn replay<F: Follower>(
    ap: &mut Autopilot<F>,
    words: &[TimedWord],
    start_slide: Option<usize>,
) -> ReplayReport {
    ap.arm(start_slide);
    let mut advances = vec![];
    let mut last = 0;
    for w in words {
        // ticks every 250 ms up to this word
        let mut t = last + 250_000;
        while t < w.end_us {
            advances.extend(ap.tick(t));
            t += 250_000;
        }
        advances.extend(ap.on_words(std::slice::from_ref(w), w.end_us));
        last = w.end_us;
    }
    for k in 1..=8 {
        advances.extend(ap.tick(last + k * 250_000));
    }
    ReplayReport {
        advances,
        final_slide: ap.shown(),
        words: words.len(),
        duration_us: last,
    }
}

/// A recogniser as the replay sees it: audio in, timed words out. Adapters over Vosk, whisper,
/// or a fake implement this outside the crate.
pub trait WordSource {
    fn accept(&mut self, at_us: Micros, pcm: &[i16], rate: u32) -> Vec<TimedWord>;
    fn finish(&mut self) -> Vec<TimedWord>;
}

/// Recognise `pcm` (mono 16-bit) in `chunk_ms` pieces and return the words in order.
pub fn recognise(
    src: &mut dyn WordSource,
    pcm: &[i16],
    rate: u32,
    chunk_ms: u32,
) -> Vec<TimedWord> {
    let chunk = (rate as usize * chunk_ms as usize / 1000).max(1);
    let mut words = vec![];
    for (i, c) in pcm.chunks(chunk).enumerate() {
        words.extend(src.accept((i * chunk) as u64 * 1_000_000 / rate as u64, c, rate));
    }
    words.extend(src.finish());
    words.sort_by_key(|w| w.start_us);
    words
}

/// Replay a recording: recognise it, then run the words through the autopilot.
pub fn replay_audio<F: Follower>(
    ap: &mut Autopilot<F>,
    src: &mut dyn WordSource,
    pcm: &[i16],
    rate: u32,
    start_slide: Option<usize>,
) -> ReplayReport {
    let words = recognise(src, pcm, rate, 100);
    replay(ap, &words, start_slide)
}
