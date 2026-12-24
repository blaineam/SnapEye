//! The song follower: tracks where the performers are in a set of lyric sections from the stream of
//! recognised words.
//!
//! Method: a hidden Markov model whose states are the words of the lyrics (all sections laid end
//! to end, in the order of the loaded arrangement). Each recognised word is matched against every
//! state with a tolerant word similarity ([`crate::text::sim`]), so substitutions and homophones
//! still score. Transitions: stay (held notes, harmony duplicates), step on, skip 1-3 words
//! (words the recogniser lost to the band), and costlier **jumps** to the start of any line (a
//! repeated chorus, back to the bridge, a tag ending, a skipped verse), cheaper to the first line of
//! a section and within the same song. A small uniform floor lets the model re-acquire from anywhere
//! when it is lost, but a single word cannot move the committed place: committing a new line needs
//! enough probability mass held for several words (more for a jump than for the next line).

use crate::model::{Estimate, Micros, Moved, Section, TimedWord};
use crate::text::{self, Tok};

#[derive(Clone, Debug)]
pub struct TrackerConfig {
    /// 0 (cautious) .. 1 (eager). Moves the commit thresholds.
    pub sensitivity: f32,
    /// Probability of a jump to some line start, per step, before weighting.
    pub jump: f64,
    /// Words below this recogniser confidence count for little.
    pub low_confidence: f32,
    /// Silence longer than this makes a section change more likely.
    pub long_gap_us: Micros,
    /// Expected speed of the singing, a hint only: scales the long-gap threshold.
    pub tempo_hint_words_per_s: Option<f32>,
}

impl Default for TrackerConfig {
    fn default() -> Self {
        TrackerConfig {
            sensitivity: 0.5,
            jump: 0.012,
            low_confidence: 0.35,
            long_gap_us: 6_000_000,
            tempo_hint_words_per_s: None,
        }
    }
}

struct WState {
    tok: Tok,
    line: usize,
    last_in_line: bool,
}

struct LInfo {
    section: usize,
    line_in_section: usize,
    first: usize,
    len: usize,
    group: u32,
    section_first: bool,
}

const P_STAY: f64 = 0.07;
const P_STEP: [f64; 4] = [0.74, 0.12, 0.05, 0.02];
const P_INS: f64 = 0.06;
const NOISE: f64 = 0.08;
const FLOOR: f64 = 0.0008;

pub struct SongTracker {
    cfg: TrackerConfig,
    words: Vec<WState>,
    lines: Vec<LInfo>,
    sections: usize,
    groups: usize,
    belief: Vec<f64>,
    /// Decaying posterior mass that was actually *heard* (matching words) per line.
    heard: Vec<f64>,
    committed: Option<usize>,
    cand: Option<usize>,
    cand_count: u32,
    seen: u32,
    last_at: Option<Micros>,
}

impl SongTracker {
    pub fn new(sections: &[Section], cfg: TrackerConfig) -> Self {
        let mut words = vec![];
        let mut lines = vec![];
        let mut groups = 0usize;
        for (si, s) in sections.iter().enumerate() {
            groups = groups.max(s.group as usize + 1);
            let mut line_in_section = 0;
            for l in &s.lines {
                let toks = text::tokens(l);
                if toks.is_empty() {
                    continue;
                }
                let li = lines.len();
                let first = words.len();
                let len = toks.len();
                for (k, tok) in toks.into_iter().enumerate() {
                    words.push(WState {
                        tok,
                        line: li,
                        last_in_line: k + 1 == len,
                    });
                }
                lines.push(LInfo {
                    section: si,
                    line_in_section,
                    first,
                    len,
                    group: s.group,
                    section_first: line_in_section == 0,
                });
                line_in_section += 1;
            }
        }
        let mut t = SongTracker {
            cfg,
            sections: sections.len(),
            groups: groups.max(1),
            belief: vec![0.0; words.len()],
            heard: vec![0.0; lines.len()],
            words,
            lines,
            committed: None,
            cand: None,
            cand_count: 0,
            seen: 0,
            last_at: None,
        };
        t.reset();
        t
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Back to the start of the event: nothing committed, belief on the first line of each section
    /// (the first of all most).
    pub fn reset(&mut self) {
        let n = self.words.len();
        self.belief = vec![0.0; n];
        self.heard = vec![0.0; self.lines.len()];
        for (i, l) in self.lines.iter().enumerate() {
            let w = if i == 0 {
                4.0
            } else if l.section_first {
                1.0
            } else {
                0.1
            };
            self.belief[l.first] += w;
        }
        self.normalise();
        self.committed = None;
        self.cand = None;
        self.cand_count = 0;
        self.seen = 0;
        self.last_at = None;
    }

    /// The operator moved the show: believe in the start of `section` and commit to it.
    pub fn relocate(&mut self, section: usize) {
        let Some(li) = self.lines.iter().position(|l| l.section == section) else {
            return;
        };
        let n = self.words.len();
        let mut b = vec![0.0; n];
        b[self.lines[li].first] = 0.7;
        let spread = 0.3 / n.max(1) as f64;
        for x in b.iter_mut() {
            *x += spread;
        }
        self.belief = b;
        self.normalise();
        self.committed = Some(li);
        self.cand = None;
        self.cand_count = 0;
        self.heard = vec![0.0; self.lines.len()];
    }

    fn normalise(&mut self) {
        let s: f64 = self.belief.iter().sum();
        if s > 0.0 {
            for b in self.belief.iter_mut() {
                *b /= s;
            }
        } else if !self.belief.is_empty() {
            let u = 1.0 / self.belief.len() as f64;
            self.belief.iter_mut().for_each(|b| *b = u);
        }
    }

    fn line_mass(&self) -> Vec<f64> {
        let mut m = vec![0.0; self.lines.len()];
        for (i, w) in self.words.iter().enumerate() {
            m[w.line] += self.belief[i];
        }
        m
    }

    /// The best current estimate (not the committed one: see [`Self::committed_estimate`]).
    pub fn estimate(&self) -> Option<Estimate> {
        if self.words.is_empty() {
            return None;
        }
        let lm = self.line_mass();
        let (li, &m) = lm
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())?;
        Some(self.estimate_for(li, m, &lm))
    }

    fn estimate_for(&self, li: usize, m: f64, lm: &[f64]) -> Estimate {
        let l = &self.lines[li];
        let word = (l.first..l.first + l.len)
            .max_by(|&a, &b| self.belief[a].partial_cmp(&self.belief[b]).unwrap())
            .unwrap_or(l.first)
            - l.first;
        let sec_mass: f64 = self
            .lines
            .iter()
            .enumerate()
            .filter(|(_, x)| x.section == l.section)
            .map(|(i, _)| lm[i])
            .sum();
        Estimate {
            section: l.section,
            line: l.line_in_section,
            word,
            confidence: m as f32,
            section_confidence: sec_mass as f32,
        }
    }

    /// Where in the lyrics the performers are as a fractional global line number (line 2.5 = halfway
    /// through the third line), averaged over the lines around the most likely one, and the mass
    /// behind it. Used for smooth scrolling.
    pub fn expected_line(&self) -> Option<(f32, f32)> {
        if self.words.is_empty() {
            return None;
        }
        let lm = self.line_mass();
        let (top, _) = lm
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())?;
        let lo = top.saturating_sub(1);
        let hi = (top + 1).min(self.lines.len() - 1);
        let (mut num, mut den) = (0.0f64, 0.0f64);
        for l in lo..=hi {
            let li = &self.lines[l];
            for k in 0..li.len {
                let b = self.belief[li.first + k];
                num += b * (l as f64 + (k as f64 + 0.5) / li.len as f64);
                den += b;
            }
        }
        (den > 0.0).then_some(((num / den) as f32, den as f32))
    }

    /// The place the tracker has committed to (hysteresis applied), if any.
    pub fn committed_estimate(&self) -> Option<Estimate> {
        let li = self.committed?;
        let lm = self.line_mass();
        Some(self.estimate_for(li, lm[li], &lm))
    }

    pub fn sections(&self) -> usize {
        self.sections
    }

    /// Feed one recognised word. Returns a [`Moved`] when the committed section changes.
    pub fn push(&mut self, w: &TimedWord) -> Option<Moved> {
        let tok = Tok::new(&w.text)?;
        if self.words.is_empty() {
            return None;
        }
        let gap = self
            .last_at
            .map(|l| w.start_us.saturating_sub(l))
            .unwrap_or(0);
        self.last_at = Some(w.end_us.max(w.start_us));
        if tok.filler {
            return None; // sung "oh"s tell us nothing about the place
        }
        self.seen += 1;
        let long_gap = {
            let scale = self
                .cfg
                .tempo_hint_words_per_s
                .map(|t| (2.5 / t.max(0.2)).clamp(0.5, 2.0))
                .unwrap_or(1.0);
            gap as f32 > self.cfg.long_gap_us as f32 * scale
        };
        self.step(&tok, w.confidence, long_gap);
        self.update_commit(w)
    }

    fn step(&mut self, o: &Tok, conf: f32, long_gap: bool) {
        let n = self.words.len();
        let mut pred = vec![0.0f64; n];
        let mut m_end = vec![0.0f64; self.groups];
        let mut m_all = vec![0.0f64; self.groups];
        for i in 0..n {
            let b = self.belief[i];
            if b < 1e-14 {
                continue;
            }
            pred[i] += b * P_STAY;
            for (k, p) in P_STEP.iter().enumerate() {
                let j = i + k + 1;
                if j < n {
                    pred[j] += b * p;
                }
            }
            let g = self.lines[self.words[i].line].group as usize;
            m_all[g] += b;
            if self.words[i].last_in_line {
                m_end[g] += b;
            }
        }
        let jump = self.cfg.jump * if long_gap { 3.0 } else { 1.0 };
        let g_mass: Vec<f64> = (0..self.groups)
            .map(|g| 0.7 * m_end[g] + 0.3 * m_all[g])
            .collect();
        let total_g: f64 = g_mass.iter().sum();
        for l in &self.lines {
            let w = if l.section_first { 1.0 } else { 0.3 };
            let g = l.group as usize;
            let src = g_mass[g] + 0.25 * (total_g - g_mass[g]);
            pred[l.first] += jump * w * src;
        }
        let total: f64 = pred.iter().sum();
        let floor = FLOOR * total.max(1e-12) / n as f64;
        let ceff = if conf < self.cfg.low_confidence {
            0.35 + 0.65 * conf as f64 / self.cfg.low_confidence as f64 * 0.5
        } else {
            0.8 + 0.2 * conf.clamp(0.0, 1.0) as f64
        };
        let mut next = vec![0.0f64; n];
        for j in 0..n {
            let s = text::sim(o, &self.words[j].tok) as f64;
            let emit = NOISE + (1.0 - NOISE) * ceff * s;
            next[j] = (1.0 - P_INS) * emit * (pred[j] + floor) + P_INS * NOISE * self.belief[j];
        }
        self.belief = next;
        self.normalise();
        for h in self.heard.iter_mut() {
            *h *= 0.5;
        }
        for (j, w) in self.words.iter().enumerate() {
            if text::sim(o, &w.tok) >= 0.6 {
                self.heard[w.line] += self.belief[j];
            }
        }
    }

    fn update_commit(&mut self, w: &TimedWord) -> Option<Moved> {
        let lm = self.line_mass();
        let (top, &m) = lm
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())?;
        let adj = (0.5 - self.cfg.sensitivity.clamp(0.0, 1.0) as f64) * 0.2;
        let enter_first = 0.55 + adj;
        let enter_adjacent = 0.5 + adj;
        let enter_jump = 0.8 + adj;
        let stay_floor = 0.15;
        let Some(cur) = self.committed else {
            if self.seen >= 3 && m >= enter_first && self.heard[top] >= 0.2 {
                return self.commit(top, m, w, "acquired the place".into());
            }
            return None;
        };
        if top == cur {
            self.cand = None;
            self.cand_count = 0;
            return None;
        }
        // The committed line still holds a good share: do not move for a rival that is not clearly ahead.
        if lm[cur] > stay_floor && m < enter_jump {
            let near = top > cur && top - cur <= 2;
            if !(near && m >= enter_adjacent) {
                self.cand = None;
                self.cand_count = 0;
                return None;
            }
        }
        // Never move on prediction alone: the new line's words must actually have been heard.
        if self.heard[top] < 0.2 {
            return None;
        }
        if self.cand == Some(top) {
            self.cand_count += 1;
        } else {
            self.cand = Some(top);
            self.cand_count = 1;
        }
        let near_fwd = top > cur && top - cur <= 2;
        let (need_conf, need_count, why) = if near_fwd {
            (enter_adjacent, 2, "sang the next line")
        } else if top > cur {
            (enter_jump, 4, "jumped ahead")
        } else {
            (enter_jump, 4, "went back")
        };
        if m >= need_conf && self.cand_count >= need_count {
            return self.commit(top, m, w, why.into());
        }
        None
    }

    fn commit(&mut self, li: usize, m: f64, w: &TimedWord, why: String) -> Option<Moved> {
        let from = self.committed.map(|c| self.lines[c].section);
        let to = self.lines[li].section;
        self.committed = Some(li);
        self.cand = None;
        self.cand_count = 0;
        (from != Some(to)).then(|| Moved {
            from,
            to,
            line: self.lines[li].line_in_section,
            confidence: m as f32,
            at_us: w.start_us,
            why,
        })
    }
}
