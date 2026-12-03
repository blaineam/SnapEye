use serde::{Deserialize, Serialize};

use crate::cue::Micros;

/// Readable-caption rules (the usual broadcast guidance: about 42 characters, two lines, no more
/// than 17 to 20 characters per second, 1 to 7 seconds on screen).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    pub max_chars_per_line: usize,
    pub max_lines: usize,
    /// Reading speed limit in characters per second; cues are shown longer to meet it.
    pub max_cps: f32,
    pub min_duration_us: Micros,
    pub max_duration_us: Micros,
    /// A silence this long between words starts a new cue.
    pub gap_break_us: Micros,
    /// A provisional cue stays up this long past its last update.
    pub provisional_hold_us: Micros,
    /// Words below this confidence are still shown (a caption with holes is worse) but counted.
    pub low_confidence: f32,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            max_chars_per_line: 42,
            max_lines: 2,
            max_cps: 17.0,
            min_duration_us: 1_000_000,
            max_duration_us: 7_000_000,
            gap_break_us: 800_000,
            provisional_hold_us: 1_500_000,
            low_confidence: 0.5,
        }
    }
}

impl Rules {
    pub fn max_chars(&self) -> usize {
        self.max_chars_per_line * self.max_lines
    }
}

/// Break text into at most `max_lines` lines of at most `max` characters, as evenly as possible
/// (so a cue is not one long line and one stub). Returns `None` if it cannot fit.
pub fn break_lines(text: &str, max: usize, max_lines: usize) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let total: usize =
        words.iter().map(|w| w.chars().count()).sum::<usize>() + words.len().saturating_sub(1);
    if total <= max || max_lines <= 1 {
        return (total <= max).then(|| words.join(" "));
    }
    if max_lines != 2 {
        // Greedy fill for more than two lines.
        let mut lines: Vec<String> = vec![];
        let mut cur = String::new();
        for w in words {
            let add = if cur.is_empty() {
                w.chars().count()
            } else {
                cur.chars().count() + 1 + w.chars().count()
            };
            if add > max && !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(w);
        }
        lines.push(cur);
        return (lines.len() <= max_lines && lines.iter().all(|l| l.chars().count() <= max))
            .then(|| lines.join("\n"));
    }
    // Two lines: the split that makes the longer line shortest.
    let mut best: Option<(usize, usize)> = None;
    for i in 1..words.len() {
        let a = words[..i].iter().map(|w| w.chars().count()).sum::<usize>() + i - 1;
        let b = words[i..].iter().map(|w| w.chars().count()).sum::<usize>() + (words.len() - i) - 1;
        if a <= max && b <= max && best.is_none_or(|(_, m)| a.max(b) < m) {
            best = Some((i, a.max(b)));
        }
    }
    best.map(|(i, _)| format!("{}\n{}", words[..i].join(" "), words[i..].join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_stays_on_one_line() {
        assert_eq!(break_lines("we are back", 42, 2).unwrap(), "we are back");
    }

    #[test]
    fn long_text_breaks_evenly_not_greedily() {
        let t = "good morning everyone and welcome to the service this morning";
        let b = break_lines(t, 42, 2).unwrap();
        let (a, c) = b.split_once('\n').unwrap();
        assert!(a.len() <= 42 && c.len() <= 42);
        assert!((a.len() as i32 - c.len() as i32).abs() < 12, "{b}");
    }

    #[test]
    fn text_that_cannot_fit_is_refused() {
        assert!(break_lines(&"word ".repeat(40), 42, 2).is_none());
        assert!(break_lines("a", 42, 2).is_some());
        assert!(break_lines(&"x".repeat(50), 42, 2).is_none());
    }

    #[test]
    fn three_lines_fill_greedily() {
        let t = "one two three four five six seven eight nine ten eleven twelve";
        let b = break_lines(t, 24, 3).unwrap();
        assert_eq!(b.lines().count(), 3);
    }
}
