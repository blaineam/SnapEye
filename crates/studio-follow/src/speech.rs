//! The speech follower: reference citations (book chapter:verse) said aloud, quoted passages, and key points matched to
//! the prepared slides, in the prepared order or close to it.
//!
//! Nothing is bundled. Quoted text comes only from the user's own reference slides or reference text file
//! they add ([`ReferenceText`]); with neither, a spoken reference is reported as a reference and nothing
//! more.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::align::local_align;
use crate::embed::{cosine, Embedder};
use crate::follower::Follower;
use crate::model::{Estimate, Micros, Moved, TimedWord};
use crate::reference::{find_references, Reference};
use crate::text::{self, Tok};

/// A prepared slide as the speech follower sees it.
#[derive(Clone, Debug)]
pub struct SpeechSlide {
    pub id: String,
    pub text: String,
    pub notes: String,
    /// The verse(s) this slide shows, when it is a reference slide. If `None`, a reference written
    /// in the slide text ("John 3:16") is used.
    pub reference: Option<Reference>,
}

impl SpeechSlide {
    pub fn new(id: &str, text: &str, notes: &str) -> Self {
        SpeechSlide {
            id: id.into(),
            text: text.into(),
            notes: notes.into(),
            reference: None,
        }
    }
}

/// A reference text (any passage list) the user added. Only used to recognise quoted verses and to show
/// what a spoken reference says.
#[derive(Clone, Debug, Default)]
pub struct ReferenceText {
    pub verses: Vec<(Reference, String)>,
}

impl ReferenceText {
    /// One verse per line: `John 3:16 For God so loved...` (also `John 3:16<TAB>text`).
    pub fn from_lines(text: &str) -> ReferenceText {
        let mut verses = vec![];
        for line in text.lines() {
            let line = line.trim();
            if let Some(f) = find_references(line).first() {
                if f.start == 0 && f.reference.is_complete() && f.reference.verse.is_some() {
                    // the text starts after the reference: find its end in characters
                    let body = skip_reference_words(line, f.end);
                    verses.push((f.reference, body));
                }
            }
        }
        ReferenceText { verses }
    }
    pub fn lookup(&self, r: &Reference) -> Option<&str> {
        self.verses
            .iter()
            .find(|(v, _)| v.book == r.book && v.chapter == r.chapter && v.verse == r.verse)
            .map(|(_, t)| t.as_str())
    }
}

fn skip_reference_words(line: &str, n_tokens: usize) -> String {
    // The reference is the first `n_tokens` lexer tokens; drop that many separator-delimited items.
    let mut count = 0;
    let mut in_tok = false;
    for (i, c) in line.char_indices() {
        let part = c.is_alphanumeric();
        let sep = matches!(c, ':' | '-' | '–' | '—');
        if part && !in_tok {
            count += 1;
            in_tok = true;
            if count > n_tokens {
                return line[i..].to_string();
            }
        } else if !part {
            in_tok = false;
            if sep {
                count += 1;
            }
        }
    }
    String::new()
}

#[derive(Clone, Debug)]
pub struct SpeechConfig {
    pub sensitivity: f32,
    /// Seconds of speech considered, at most.
    pub window_us: Micros,
    /// Evaluate every this many words.
    pub eval_every: usize,
    /// A spoken reference waits this long for more numbers before it counts.
    pub reference_settle_us: Micros,
}

impl Default for SpeechConfig {
    fn default() -> Self {
        SpeechConfig {
            sensitivity: 0.5,
            window_us: 40_000_000,
            eval_every: 3,
            reference_settle_us: 900_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpeechEvent {
    /// A reference was said. `slide` is the prepared slide that shows it, `text` what the user's
    /// reference text file says about it (if one was added).
    Reference {
        reference: Reference,
        slide: Option<usize>,
        text: Option<String>,
        at_us: Micros,
    },
    /// A verse was quoted without naming it.
    Quote {
        reference: Reference,
        slide: Option<usize>,
        coverage: f32,
        at_us: Micros,
    },
    KeyPoint {
        slide: usize,
        score: f32,
        at_us: Micros,
    },
}

struct SlideData {
    text_toks: Vec<Tok>,
    vec: HashMap<String, f32>,
    norm: f32,
    emb: Option<Vec<f32>>,
    reference: Option<Reference>,
}

pub struct SpeechFollower {
    cfg: SpeechConfig,
    slides: Vec<SlideData>,
    idf: HashMap<String, f32>,
    reference_text: ReferenceText,
    ref_index: HashMap<String, Vec<usize>>,
    ref_toks: Vec<Vec<Tok>>,
    embedder: Option<Box<dyn Embedder>>,
    window: VecDeque<(Tok, Micros)>,
    total_words: usize,
    last_eval_words: usize,
    last_word_end: Micros,
    ctx: Reference,
    /// Absolute word count up to which references have already been handled.
    handled_until: usize,
    pending: Option<(Reference, usize, bool)>,
    committed: Option<usize>,
    cand: Option<usize>,
    cand_count: u32,
    last_conf: f32,
    events: Vec<SpeechEvent>,
    last_quote: Option<(Reference, usize)>,
}

fn content_stems(text: &str) -> Vec<String> {
    text::tokens(text)
        .into_iter()
        .filter(|t| !t.filler && !text::is_stopword(&t.norm) && t.norm.len() > 1)
        .map(|t| text::stem(&t.norm).to_string())
        .collect()
}

impl SpeechFollower {
    pub fn new(
        slides: &[SpeechSlide],
        reference_text: ReferenceText,
        embedder: Option<Box<dyn Embedder>>,
        cfg: SpeechConfig,
    ) -> Self {
        let n = slides.len().max(1) as f32;
        let mut df: HashMap<String, f32> = HashMap::new();
        let docs: Vec<HashMap<String, f32>> = slides
            .iter()
            .map(|s| {
                let mut m: HashMap<String, f32> = HashMap::new();
                for w in content_stems(&s.text) {
                    *m.entry(w).or_default() += 1.0;
                }
                for w in content_stems(&s.notes) {
                    *m.entry(w).or_default() += 0.6;
                }
                m
            })
            .collect();
        for d in &docs {
            for k in d.keys() {
                *df.entry(k.clone()).or_default() += 1.0;
            }
        }
        let idf: HashMap<String, f32> = df
            .into_iter()
            .map(|(k, d)| (k, (1.0 + n / d).ln()))
            .collect();
        let data = slides
            .iter()
            .zip(docs)
            .map(|(s, d)| {
                let vec: HashMap<String, f32> = d
                    .into_iter()
                    .map(|(k, tf)| {
                        let w = (1.0 + tf).ln() * idf.get(&k).copied().unwrap_or(1.0);
                        (k, w)
                    })
                    .collect();
                let norm = vec.values().map(|x| x * x).sum::<f32>().sqrt();
                let reference = s.reference.or_else(|| {
                    find_references(&s.text)
                        .into_iter()
                        .map(|f| f.reference)
                        .find(|r| r.is_complete())
                });
                SlideData {
                    text_toks: text::tokens(&s.text),
                    vec,
                    norm,
                    emb: embedder
                        .as_ref()
                        .map(|e| e.embed(&format!("{} {}", s.text, s.notes))),
                    reference,
                }
            })
            .collect();
        let mut ref_index: HashMap<String, Vec<usize>> = HashMap::new();
        let mut ref_toks = vec![];
        for (i, (_, t)) in reference_text.verses.iter().enumerate() {
            let toks = text::tokens(t);
            let stems: HashSet<String> = content_stems(t).into_iter().collect();
            for s in stems {
                ref_index.entry(s).or_default().push(i);
            }
            ref_toks.push(toks);
        }
        SpeechFollower {
            cfg,
            slides: data,
            idf,
            reference_text,
            ref_index,
            ref_toks,
            embedder,
            window: VecDeque::new(),
            total_words: 0,
            last_eval_words: 0,
            last_word_end: 0,
            ctx: Reference {
                book: None,
                chapter: None,
                verse: None,
                verse_end: None,
            },
            handled_until: 0,
            pending: None,
            committed: None,
            cand: None,
            cand_count: 0,
            last_conf: 0.0,
            events: vec![],
            last_quote: None,
        }
    }

    /// Events since the last call (references said, verses quoted, key points reached).
    pub fn take_events(&mut self) -> Vec<SpeechEvent> {
        std::mem::take(&mut self.events)
    }

    fn slide_for_reference(&self, r: &Reference) -> Option<usize> {
        self.slides
            .iter()
            .position(|s| s.reference.is_some_and(|sr| sr.covers(r)))
    }

    fn move_to(&mut self, slide: usize, conf: f32, at: Micros, why: String) -> Option<Moved> {
        let from = self.committed;
        self.committed = Some(slide);
        self.cand = None;
        self.cand_count = 0;
        self.last_conf = conf;
        (from != Some(slide)).then_some(Moved {
            from,
            to: slide,
            line: 0,
            confidence: conf,
            at_us: at,
            why,
        })
    }

    fn fire_reference(&mut self, r: Reference, at: Micros) -> Option<Moved> {
        let full = r.resolve(&self.ctx);
        if !full.is_complete() {
            return None;
        }
        self.ctx = Reference {
            book: full.book,
            chapter: full.chapter,
            verse: None,
            verse_end: None,
        };
        let slide = self.slide_for_reference(&full);
        let text = full
            .verse
            .and_then(|_| self.reference_text.lookup(&full))
            .map(String::from);
        self.events.push(SpeechEvent::Reference {
            reference: full,
            slide,
            text,
            at_us: at,
        });
        self.window.clear();
        slide.and_then(|s| self.move_to(s, 0.95, at, format!("said {}", full.display())))
    }

    fn scan_references(&mut self, force: bool, now: Micros) -> Option<Moved> {
        // Look at the most recent words only.
        let recent: Vec<String> = self
            .window
            .iter()
            .rev()
            .take(14)
            .map(|(t, _)| t.norm.clone())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let base = self.total_words - recent.len();
        let found = find_references(&recent.join(" "));
        // Only references that begin after what was already handled.
        let f = found
            .into_iter()
            .rev()
            .find(|f| base + f.start >= self.handled_until)?;
        let end_abs = base + f.end;
        // Still being spoken (numbers may follow) unless more words came after it, or we were forced.
        let settled = end_abs < self.total_words || force;
        self.pending = Some((f.reference, end_abs, settled));
        if !settled {
            return None;
        }
        self.handled_until = end_abs;
        self.pending = None;
        self.fire_reference(f.reference, now)
    }

    /// Time passes with no new words: a reference being spoken is now complete.
    pub fn tick(&mut self, now: Micros) -> Option<Moved> {
        if self.pending.is_some()
            && now.saturating_sub(self.last_word_end) >= self.cfg.reference_settle_us
        {
            return self.scan_references(true, now);
        }
        None
    }

    fn window_vector(&self) -> (HashMap<String, f32>, f32) {
        let n = self.window.len();
        let mut v: HashMap<String, f32> = HashMap::new();
        for (age, (t, _)) in self.window.iter().rev().enumerate() {
            if t.filler || text::is_stopword(&t.norm) || t.norm.len() < 2 {
                continue;
            }
            let decay = 0.5f32.powf(age as f32 / 8.0);
            let st = text::stem(&t.norm).to_string();
            let idf = self.idf.get(&st).copied().unwrap_or(0.0);
            *v.entry(st).or_default() += decay * idf;
            let _ = n;
        }
        let norm = v.values().map(|x| x * x).sum::<f32>().sqrt();
        (v, norm)
    }

    fn score_slides(&self) -> Vec<f32> {
        let (wv, wn) = self.window_vector();
        let tail: Vec<Tok> = self
            .window
            .iter()
            .rev()
            .take(16)
            .map(|(t, _)| t.clone())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        // Several window lengths: a short one finds a point just made, a long one a point
        // spread over many words. Each slide takes its best.
        let wembs: Vec<Vec<f32>> = self
            .embedder
            .as_ref()
            .map(|e| {
                [10usize, 18, 30]
                    .iter()
                    .map(|&n| {
                        let text: Vec<&str> = self
                            .window
                            .iter()
                            .rev()
                            .take(n)
                            .map(|(t, _)| t.norm.as_str())
                            .collect();
                        let text: Vec<&str> = text.into_iter().rev().collect();
                        e.embed(&text.join(" "))
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.slides
            .iter()
            .map(|s| {
                let lex = if wn > 0.0 && s.norm > 0.0 {
                    wv.iter()
                        .filter_map(|(k, a)| s.vec.get(k).map(|b| a * b))
                        .sum::<f32>()
                        / (wn * s.norm)
                } else {
                    0.0
                };
                let a = local_align(&tail, &s.text_toks);
                let phrase = if a.matched >= 4 {
                    a.matched as f32 / tail.len().max(1) as f32
                } else {
                    0.0
                };
                match (wembs.is_empty(), &s.emb) {
                    // A model's cosine for unrelated sentences sits well above zero: take the
                    // baseline off so only real closeness counts.
                    (false, Some(e)) if !e.is_empty() => {
                        let best = wembs
                            .iter()
                            .filter(|w| !w.is_empty())
                            .map(|w| cosine(w, e))
                            .fold(0.0f32, f32::max);
                        let emb = ((best - 0.15) / 0.85).max(0.0);
                        0.35 * lex + 0.2 * phrase.min(1.0) + 0.6 * emb
                    }
                    _ => 0.5 * lex + 0.3 * phrase.min(1.0) + 0.3 * lex,
                }
            })
            .collect()
    }

    fn evaluate(&mut self, at: Micros) -> Option<Moved> {
        if self.slides.is_empty() || self.window.len() < 4 {
            return None;
        }
        let scores = self.score_slides();
        let adj = (0.5 - self.cfg.sensitivity.clamp(0.0, 1.0)) * 0.1;
        let min_abs = 0.16 + adj;
        let c = self.committed;
        let prior = |j: usize| -> f32 {
            match c {
                None => 1.0,
                Some(c) => match j as isize - c as isize {
                    0 => 1.0,
                    1 => 1.0,
                    2 => 0.7,
                    -1 => 0.55,
                    d if d > 2 => 0.45,
                    _ => 0.4,
                },
            }
        };
        let (best, _) = scores
            .iter()
            .enumerate()
            .map(|(j, s)| (j, s * prior(j)))
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())?;
        let s_best = scores[best];
        let second = scores
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != best)
            .map(|(_, s)| *s)
            .fold(0.0f32, f32::max);
        let conf = if s_best > 0.0 {
            (s_best / (s_best + second)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if Some(best) == c {
            self.cand = None;
            self.cand_count = 0;
            self.last_conf = conf;
            return None;
        }
        let far = c.is_some_and(|c| (best as isize - c as isize).abs() > 2);
        let need = if far { min_abs * 1.6 } else { min_abs };
        let cur_score = c.map(|c| scores[c]).unwrap_or(0.0);
        if s_best < need || s_best < cur_score * 1.15 || conf < 0.55 {
            self.cand = None;
            self.cand_count = 0;
            return None;
        }
        if self.cand == Some(best) {
            self.cand_count += 1;
        } else {
            self.cand = Some(best);
            self.cand_count = 1;
        }
        let need_count = if far { 3 } else { 2 };
        if self.cand_count >= need_count {
            self.events.push(SpeechEvent::KeyPoint {
                slide: best,
                score: s_best,
                at_us: at,
            });
            return self.move_to(best, conf, at, "key points matched".into());
        }
        None
    }

    fn check_quote(&mut self, at: Micros) -> Option<Moved> {
        if self.window.len() < 6 {
            return None;
        }
        let tail: Vec<Tok> = self
            .window
            .iter()
            .rev()
            .take(24)
            .map(|(t, _)| t.clone())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let mut hits: HashMap<usize, usize> = HashMap::new();
        let seen: HashSet<String> = tail
            .iter()
            .filter(|t| !t.filler && !text::is_stopword(&t.norm))
            .map(|t| text::stem(&t.norm).to_string())
            .collect();
        for s in &seen {
            if let Some(vs) = self.ref_index.get(s) {
                for &v in vs {
                    *hits.entry(v).or_default() += 1;
                }
            }
        }
        let mut cands: Vec<(usize, usize)> = hits.into_iter().filter(|(_, h)| *h >= 4).collect();
        cands.sort_by_key(|x| std::cmp::Reverse(x.1));
        let mut best: Option<(Reference, f32)> = None;
        for (v, _) in cands.into_iter().take(6) {
            let toks = &self.ref_toks[v];
            let a = local_align(&tail, toks);
            let cov = a.matched as f32 / toks.len().max(1) as f32;
            if a.matched >= 6 && cov >= 0.6 && best.as_ref().is_none_or(|b| cov > b.1) {
                best = Some((self.reference_text.verses[v].0, cov));
            }
        }
        // Passages on the user's own reference slides count too.
        for (si, s) in self.slides.iter().enumerate() {
            let Some(r) = s.reference else { continue };
            let body: Vec<Tok> = s
                .text_toks
                .iter()
                .filter(|t| !t.norm.chars().all(|c| c.is_ascii_digit()))
                .cloned()
                .collect();
            let a = local_align(&tail, &body);
            let cov = a.matched as f32 / body.len().max(1) as f32;
            if a.matched >= 6 && cov >= 0.6 && best.as_ref().is_none_or(|b| cov > b.1) {
                best = Some((
                    Reference {
                        verse: r.verse.or(Some(1)),
                        ..r
                    },
                    cov,
                ));
                let _ = si;
            }
        }
        let (r, cov) = best?;
        if self.last_quote == Some((r, self.total_words / 12)) {
            return None;
        }
        self.last_quote = Some((r, self.total_words / 12));
        let slide = self.slide_for_reference(&r);
        self.events.push(SpeechEvent::Quote {
            reference: r,
            slide,
            coverage: cov,
            at_us: at,
        });
        self.window.clear();
        slide.and_then(|s| self.move_to(s, cov.min(0.95), at, format!("quoted {}", r.display())))
    }
}

impl Follower for SpeechFollower {
    fn push(&mut self, w: &TimedWord) -> Option<Moved> {
        let tok = Tok::new(&w.text)?;
        if w.confidence < 0.2 {
            return None;
        }
        self.window.push_back((tok, w.start_us));
        while self
            .window
            .front()
            .is_some_and(|(_, t)| w.start_us.saturating_sub(*t) > self.cfg.window_us)
            || self.window.len() > 120
        {
            self.window.pop_front();
        }
        self.total_words += 1;
        self.last_word_end = w.end_us;
        let mut moved = self.scan_references(false, w.end_us);
        if self.total_words - self.last_eval_words >= self.cfg.eval_every {
            self.last_eval_words = self.total_words;
            if let Some(m) = self.check_quote(w.end_us) {
                moved = Some(m);
            } else if let Some(m) = self.evaluate(w.end_us) {
                moved = Some(m);
            }
        }
        moved
    }
    fn relocate(&mut self, slide: usize) {
        self.committed = Some(slide);
        self.cand = None;
        self.cand_count = 0;
        self.window.clear();
    }
    fn reset(&mut self) {
        self.committed = None;
        self.cand = None;
        self.cand_count = 0;
        self.window.clear();
        self.ctx = Reference {
            book: None,
            chapter: None,
            verse: None,
            verse_end: None,
        };
        self.events.clear();
    }
    fn place(&self) -> Option<Estimate> {
        self.committed.map(|s| Estimate {
            section: s,
            line: 0,
            word: 0,
            confidence: self.last_conf,
            section_confidence: self.last_conf,
        })
    }
    fn guess(&self) -> Option<Estimate> {
        self.place()
    }
    fn tick(&mut self, now: Micros) -> Option<Moved> {
        SpeechFollower::tick(self, now)
    }
}
