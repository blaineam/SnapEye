//! Teleprompter: scroll a script or notes to follow the presenter's place. The script is tracked
//! with the same word-level model as songs (a paragraph is a section, a sentence a line), but with
//! more forgiving jumps because presenters paraphrase, skip and go back.

use crate::model::{Micros, Section, SectionKind, TimedWord};
use crate::song::{SongTracker, TrackerConfig};

pub struct Teleprompter {
    tracker: SongTracker,
    /// Sentences, in order, for the UI to lay out; `scroll` is an index into this list.
    pub lines: Vec<String>,
    scroll: f32,
    last: Option<Micros>,
    /// Smoothing time constant.
    pub tau_us: f32,
}

fn sentences(p: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in p.chars() {
        cur.push(c);
        if matches!(c, '.' | '!' | '?' | ';') {
            if !cur.trim().is_empty() {
                out.push(cur.trim().to_string());
            }
            cur.clear();
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

impl Teleprompter {
    pub fn new(script: &str) -> Self {
        let mut sections = vec![];
        let mut lines = vec![];
        for (i, para) in script.split("\n\n").enumerate() {
            let sents = sentences(para);
            if sents.is_empty() {
                continue;
            }
            lines.extend(sents.iter().cloned());
            sections.push(Section {
                id: format!("p{i}"),
                kind: SectionKind::Other,
                lines: sents,
                group: 0,
            });
        }
        let cfg = TrackerConfig {
            jump: 0.03,
            ..Default::default()
        };
        Teleprompter {
            tracker: SongTracker::new(&sections, cfg),
            lines,
            scroll: 0.0,
            last: None,
            tau_us: 900_000.0,
        }
    }

    pub fn push(&mut self, w: &TimedWord) {
        self.tracker.push(w);
    }

    /// Where the presenter is, in sentences from the top (fractional), smoothed to `now`.
    pub fn scroll(&mut self, now: Micros) -> f32 {
        let target = match self.tracker.expected_line() {
            Some((t, mass)) if mass > 0.0 => t,
            _ => self.scroll,
        };
        let dt = self.last.map(|l| now.saturating_sub(l)).unwrap_or(0) as f32;
        self.last = Some(now);
        let k = 1.0 - (-dt / self.tau_us).exp();
        self.scroll += (target - self.scroll) * k.clamp(0.0, 1.0);
        self.scroll
    }

    /// Where the tracker thinks the presenter is right now, unsmoothed.
    pub fn target(&self) -> Option<f32> {
        self.tracker.expected_line().map(|x| x.0)
    }
}
