//! Structure found in the user's own slides, for the autopilot and the stage display. SnapEye ships
//! no songs or scripture (owner decision 2026-12-02), so everything is read from what the user
//! imported: song section labels (Verse 1, Chorus, Bridge...), slides repeated word for word (a
//! chorus shown again), scripture references with their verse text, and notes.

use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::scripture::{book_code, book_name};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionKind {
    Verse,
    Chorus,
    Bridge,
    PreChorus,
    Intro,
    Outro,
    Tag,
    Scripture,
    /// Words that are not sung or read from the Bible: announcements, sermon points.
    Text,
    Blank,
}

impl SectionKind {
    pub fn is_song(self) -> bool {
        matches!(
            self,
            SectionKind::Verse
                | SectionKind::Chorus
                | SectionKind::Bridge
                | SectionKind::PreChorus
                | SectionKind::Intro
                | SectionKind::Outro
                | SectionKind::Tag
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DetectedSection {
    pub slide_id: String,
    pub slide_index: usize,
    pub kind: SectionKind,
    /// "Verse 2", "Chorus", "John 3:16"; empty when nothing said.
    pub label: String,
    /// The text lines without the label line.
    pub lines: Vec<String>,
    /// Songs found in a row share a group number; each scripture or text slide has its own.
    pub group: u32,
    /// Set when this slide repeats an earlier one word for word.
    pub repeat_of: Option<usize>,
    /// Scripture reference text as written, e.g. "John 3:16-18".
    pub reference: Option<String>,
    pub notes: String,
    /// True when the kind was guessed from repetition rather than read from a label.
    pub guessed: bool,
}

/// All the text lines of a slide in reading order (text boxes and text inside shapes).
pub fn slide_lines(s: &Slide) -> Vec<String> {
    let mut out = Vec::new();
    let mut take = |t: &TextBox| {
        for p in &t.paragraphs {
            for l in p.text().split('\n') {
                let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
                if !l.is_empty() {
                    out.push(l);
                }
            }
        }
    };
    for e in &s.elements {
        match e {
            Element::Text(t) => take(t),
            Element::Shape(sh) => {
                if let Some(t) = &sh.text {
                    take(t)
                }
            }
            Element::Picture(_) => {}
        }
    }
    out
}

fn label_kind(line: &str) -> Option<(SectionKind, String)> {
    let l = line
        .trim()
        .trim_matches(|c| c == '[' || c == ']' || c == ':' || c == '(' || c == ')')
        .trim();
    let low = l.to_lowercase();
    let (word, rest) = low
        .split_once(|c: char| c.is_whitespace())
        .unwrap_or((low.as_str(), ""));
    let rest_ok = rest.trim().chars().all(|c| {
        c.is_ascii_digit()
            || c == 'x'
            || c == ' '
            || c.is_ascii_alphabetic() && rest.trim().len() <= 2
    });
    let kind = match word.trim_end_matches(':') {
        "verse" | "v" => SectionKind::Verse,
        "chorus" | "refrain" | "c" => SectionKind::Chorus,
        "bridge" | "b" => SectionKind::Bridge,
        "pre-chorus" | "prechorus" | "pre" => SectionKind::PreChorus,
        "intro" => SectionKind::Intro,
        "outro" | "ending" | "end" => SectionKind::Outro,
        "tag" | "turnaround" => SectionKind::Tag,
        _ => return None,
    };
    if !rest_ok || l.len() > 24 {
        return None;
    }
    Some((
        kind,
        l.chars()
            .next()
            .map(|c| c.to_uppercase().collect::<String>() + &l[c.len_utf8()..])
            .unwrap_or_default(),
    ))
}

/// Find scripture references such as "John 3:16", "1 Cor 13:4-7", "Ps. 23:1–6" in a line.
pub fn find_references(text: &str) -> Vec<String> {
    let toks: Vec<&str> = text.split_whitespace().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let mut matched = false;
        // a book is 1 to 4 words ("Song of Solomon", "1 Corinthians"), then chapter:verse
        for len in (1..=4).rev() {
            if i + len >= toks.len() {
                continue;
            }
            let book = toks[i..i + len].join(" ");
            let book = book
                .trim_matches(|c: char| !c.is_alphanumeric() && c != '.')
                .trim_end_matches('.');
            let Some(cv) = toks.get(i + len) else {
                continue;
            };
            let cv = cv.trim_matches(|c: char| matches!(c, ',' | ';' | ')' | '(' | '.'));
            let (ch, vs) = match cv.split_once(':') {
                Some(x) => x,
                None => continue,
            };
            let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
            let vs_ok = vs
                .split(|c| c == ',' || c == '-' || c == '\u{2013}')
                .all(digits);
            if digits(ch) && vs_ok && book_code(book).is_some() {
                out.push(format!("{book} {cv}"));
                i += len + 1;
                matched = true;
                break;
            }
        }
        if !matched {
            i += 1;
        }
    }
    out
}

fn norm(lines: &[String]) -> String {
    lines
        .iter()
        .map(|l| {
            l.to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == ' ')
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("|")
}

/// Read the structure out of a deck.
pub fn detect(deck: &Deck) -> Vec<DetectedSection> {
    let mut out: Vec<DetectedSection> = Vec::new();
    let mut group = 0u32;
    let mut in_song = false;
    for (idx, s) in deck.slides.iter().enumerate() {
        let mut lines = slide_lines(s);
        let mut kind = SectionKind::Text;
        let mut label = String::new();
        let mut guessed = false;
        let mut reference = None;
        // a label on the slide itself (its name or group), else a label line at the top
        let named = [s.group.as_str(), s.label.as_str()]
            .iter()
            .find_map(|n| label_kind(n));
        if let Some((k, l)) = named {
            kind = k;
            label = l;
        } else if let Some((k, l)) = lines.first().and_then(|f| label_kind(f)) {
            kind = k;
            label = l;
            lines.remove(0);
        }
        if !kind.is_song() {
            if let Some(r) = lines.iter().flat_map(|l| find_references(l)).next() {
                reference = Some(r.clone());
                kind = SectionKind::Scripture;
                label = r;
            }
        }
        if lines.is_empty() && !kind.is_song() {
            kind = SectionKind::Blank;
        }
        let key = norm(&lines);
        let repeat_of = if lines.is_empty() {
            None
        } else {
            out.iter()
                .position(|o| norm(&o.lines) == key && o.kind != SectionKind::Blank)
        };
        if let (SectionKind::Text, Some(r)) = (kind, repeat_of) {
            if out[r].kind.is_song() {
                // the earlier showing was labelled: this one is the same part again
                kind = out[r].kind;
                label = out[r].label.clone();
            } else if (2..=8).contains(&lines.len()) {
                // an unlabelled slide shown twice is almost always a chorus
                kind = SectionKind::Chorus;
                label = "Chorus".into();
                guessed = true;
                out[r].kind = SectionKind::Chorus;
                out[r].label = "Chorus".into();
                out[r].guessed = true;
            }
        }
        if kind.is_song() {
            if !in_song
                || (matches!(kind, SectionKind::Verse)
                    && label.ends_with('1')
                    && out
                        .last()
                        .map(|l| l.label.ends_with('1') && l.kind == SectionKind::Verse)
                        .unwrap_or(false))
            {
                group += 1;
            }
            in_song = true;
        } else {
            in_song = false;
            group += 1;
        }
        out.push(DetectedSection {
            slide_id: s.id.clone(),
            slide_index: idx,
            kind,
            label,
            lines,
            group,
            repeat_of,
            reference,
            notes: s.notes.clone(),
            guessed,
        });
    }
    out
}

/// What the autopilot follows for songs: one entry per slide in show order (a repeated chorus
/// is a repeated entry).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FollowSection {
    pub id: String,
    pub kind: SectionKind,
    pub lines: Vec<String>,
    pub group: u32,
}

/// What the autopilot follows for speech.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeechSlide {
    pub id: String,
    pub text: String,
    pub notes: String,
    pub reference: Option<String>,
}

pub fn follow_sections(d: &[DetectedSection]) -> Vec<FollowSection> {
    d.iter()
        .filter(|s| s.kind.is_song())
        .map(|s| FollowSection {
            id: s.slide_id.clone(),
            kind: s.kind,
            lines: s.lines.clone(),
            group: s.group,
        })
        .collect()
}

pub fn speech_slides(deck: &Deck, d: &[DetectedSection]) -> Vec<SpeechSlide> {
    d.iter()
        .map(|s| SpeechSlide {
            id: s.slide_id.clone(),
            text: slide_lines(&deck.slides[s.slide_index]).join(" "),
            notes: s.notes.clone(),
            reference: s.reference.clone(),
        })
        .collect()
}

/// "John 3:16" -> "Gospel of John"? No: just the book's English name, for display.
pub fn pretty_reference(r: &str) -> String {
    let words: Vec<&str> = r.split_whitespace().collect();
    for len in (1..words.len()).rev() {
        if let Some(code) = book_code(&words[..len].join(" ")) {
            return format!(
                "{} {}",
                book_name(code).unwrap_or(&words[..len].join(" ")),
                words[len..].join(" ")
            );
        }
    }
    r.to_owned()
}
