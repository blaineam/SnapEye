//! Keyword spotting grammar and phrase matching. A recogniser (Vosk, whisper.cpp, ...) turns
//! speech into text with a confidence; this module decides whether that text is one of the
//! configured phrases, spoken to Studio on purpose.
//!
//! Matching is deliberately strict: the attention word must come first ("Studio, cut the feed"),
//! the rest must closely resemble a configured phrase, and the recogniser must be confident.
//! Background talk, a near miss or the phrase said in passing does not match.

use serde::{Deserialize, Serialize};
use studio_core::scene::Id;
use studio_core::time::{secs, Micros};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceAction {
    Standby,
    Resume,
    /// Cancel a pending standby or resume.
    Cancel,
    /// Something the app defines.
    Custom {
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phrase {
    pub id: Id,
    pub text: String,
    pub action: VoiceAction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grammar {
    /// The word (or words) that must open every command.
    pub attention: String,
    pub phrases: Vec<Phrase>,
    /// The recogniser's own confidence must reach this.
    pub min_confidence: f32,
    /// How closely the words must resemble a phrase (1 is exact).
    pub min_similarity: f32,
    /// How long a standby or resume can be cancelled before it takes effect.
    pub cancel_window_us: Micros,
}

impl Default for Grammar {
    fn default() -> Self {
        let p = |id: &str, text: &str, action| Phrase {
            id: id.into(),
            text: text.into(),
            action,
        };
        Grammar {
            attention: "studio".into(),
            phrases: vec![
                p("standby", "cut the feed", VoiceAction::Standby),
                p("standby2", "please stand by", VoiceAction::Standby),
                p("resume", "we're back", VoiceAction::Resume),
                p("cancel", "cancel", VoiceAction::Cancel),
            ],
            min_confidence: 0.7,
            min_similarity: 0.85,
            cancel_window_us: secs(3),
        }
    }
}

impl Grammar {
    /// The strings to hand a grammar-limited recogniser (attention word plus each phrase).
    pub fn recogniser_phrases(&self) -> Vec<String> {
        let a = normalise(&self.attention);
        self.phrases
            .iter()
            .map(|p| format!("{a} {}", normalise(&p.text)))
            .chain(std::iter::once("[unk]".to_string()))
            .collect()
    }

    pub fn problems(&self) -> Vec<String> {
        let mut out = vec![];
        if normalise(&self.attention).is_empty() {
            out.push("the attention word is empty".into());
        }
        for (i, p) in self.phrases.iter().enumerate() {
            if normalise(&p.text).is_empty() {
                out.push(format!("phrase '{}' is empty", p.id));
            }
            for q in &self.phrases[i + 1..] {
                if p.action != q.action
                    && similarity(&normalise(&p.text), &normalise(&q.text)) >= self.min_similarity
                {
                    out.push(format!(
                        "phrases '{}' and '{}' sound too alike for different actions",
                        p.id, q.id
                    ));
                }
            }
        }
        out
    }
}

/// A recogniser's guess at what was said.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hypothesis {
    pub text: String,
    pub confidence: f32,
    pub at: Micros,
}

/// Lower case, punctuation removed (apostrophes kept so "we're" stays one word), single spaces.
pub fn normalise(s: &str) -> String {
    let mut out = String::new();
    for w in s
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .filter(|w| !w.is_empty())
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&w.replace('\u{2019}', "'"));
    }
    out
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur.push(sub.min(prev[j] + 1).min(cur[j - 1] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// 1.0 for identical strings, falling with the edit distance.
pub fn similarity(a: &str, b: &str) -> f32 {
    let n = a.chars().count().max(b.chars().count());
    if n == 0 {
        return 1.0;
    }
    1.0 - edit_distance(a, b) as f32 / n as f32
}

/// Every word must resemble its counterpart, not just the whole line: one letter off in a short
/// phrase ("cut the seed" for "cut the feed") is a different phrase, not a recogniser slip.
fn words_agree(heard: &str, phrase: &str) -> bool {
    let (h, p): (Vec<&str>, Vec<&str>) = (heard.split(' ').collect(), phrase.split(' ').collect());
    h.len() == p.len() && h.iter().zip(&p).all(|(a, b)| similarity(a, b) >= 0.8)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhraseMatch {
    pub phrase: Id,
    pub action: VoiceAction,
    /// Recogniser confidence times similarity.
    pub score: f32,
}

/// Does this hypothesis command Studio? `None` for anything else.
pub fn match_phrase(g: &Grammar, h: &Hypothesis) -> Option<PhraseMatch> {
    if h.confidence < g.min_confidence {
        return None;
    }
    // `[unk]` is the recogniser's mark for noise it could not make into words. Noise before or
    // after the phrase is not talk before the attention word.
    let raw: Vec<&str> = h.text.split_whitespace().collect();
    let from = raw.iter().take_while(|w| **w == "[unk]").count();
    let to = raw.len()
        - raw[from..]
            .iter()
            .rev()
            .take_while(|w| **w == "[unk]")
            .count();
    let text = normalise(&raw[from..to].join(" "));
    let attention = normalise(&g.attention);
    if attention.is_empty() || text.is_empty() {
        return None;
    }
    let words: Vec<&str> = text.split(' ').collect();
    let k = attention.split(' ').count();
    if words.len() <= k {
        return None;
    }
    let head = words[..k].join(" ");
    if similarity(&head, &attention) < g.min_similarity.min(0.8) {
        return None;
    }
    let rest = words[k..].join(" ");
    g.phrases
        .iter()
        .map(|p| (p, similarity(&rest, &normalise(&p.text))))
        .filter(|(p, s)| *s >= g.min_similarity && words_agree(&rest, &normalise(&p.text)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, s)| PhraseMatch {
            phrase: p.id.clone(),
            action: p.action.clone(),
            score: h.confidence * s,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hear(g: &Grammar, text: &str, conf: f32) -> Option<VoiceAction> {
        match_phrase(
            g,
            &Hypothesis {
                text: text.into(),
                confidence: conf,
                at: 0,
            },
        )
        .map(|m| m.action)
    }

    #[test]
    fn normalise_strips_punctuation_and_keeps_contractions() {
        assert_eq!(
            normalise("  Studio,  WE\u{2019}RE back! "),
            "studio we're back"
        );
        assert_eq!(normalise("..."), "");
    }

    #[test]
    fn one_wrong_word_in_a_short_phrase_is_a_near_miss() {
        let g = Grammar::default();
        assert_eq!(hear(&g, "studio cut the seed", 0.95), None);
        assert_eq!(hear(&g, "studio cut the field", 0.95), None);
        assert_eq!(
            hear(&g, "studio were back", 0.95),
            Some(VoiceAction::Resume)
        );
    }

    #[test]
    fn similarity_basics() {
        assert_eq!(similarity("abc", "abc"), 1.0);
        assert_eq!(similarity("", ""), 1.0);
        assert!((similarity("abcd", "abce") - 0.75).abs() < 1e-6);
        assert_eq!(similarity("abc", "xyz"), 0.0);
    }

    #[test]
    fn the_configured_phrases_match() {
        let g = Grammar::default();
        assert_eq!(
            hear(&g, "Studio, cut the feed", 0.9),
            Some(VoiceAction::Standby)
        );
        assert_eq!(
            hear(&g, "studio please stand by", 0.9),
            Some(VoiceAction::Standby)
        );
        assert_eq!(
            hear(&g, "Studio: we're back.", 0.9),
            Some(VoiceAction::Resume)
        );
        assert_eq!(hear(&g, "studio cancel", 0.8), Some(VoiceAction::Cancel));
    }

    #[test]
    fn small_recogniser_slips_are_forgiven() {
        let g = Grammar::default();
        assert_eq!(
            hear(&g, "studios cut the feed", 0.9),
            Some(VoiceAction::Standby)
        );
        assert_eq!(
            hear(&g, "studio cut the feeds", 0.9),
            Some(VoiceAction::Standby)
        );
    }

    #[test]
    fn near_misses_and_background_talk_do_not_match() {
        let g = Grammar::default();
        for t in [
            "cut the feed",                  // no attention word
            "we should cut the feed soon",   // said in passing
            "the studio cut the feed",       // attention not first
            "studio",                        // nothing after it
            "studio cut the lights",         // a different command
            "studio is a great place to be", // chat
            "studio we're backing the plan", // close in sound but not the phrase
            "stew dio cut the feed",         // mangled attention
            "",
        ] {
            assert_eq!(hear(&g, t, 0.95), None, "{t:?}");
        }
    }

    #[test]
    fn noise_marks_around_the_phrase_are_ignored() {
        let g = Grammar::default();
        for t in [
            "[unk] studio cut the feed",
            "[unk] [unk] studio cut the feed [unk]",
            "studio cut the feed [unk]",
        ] {
            assert_eq!(hear(&g, t, 1.0), Some(VoiceAction::Standby), "{t:?}");
        }
        // heard on the Windows runner: still not commands
        for t in [
            "studio cut the seed",
            "[unk] studio cut the seed",
            "[unk] [unk] we're cut the cake [unk]",
            "please [unk]",
            "[unk] [unk] stand by we're the [unk]",
            "[unk] [unk]",
            "[unk]",
            "the [unk] studio cut the feed",
        ] {
            assert_eq!(hear(&g, t, 1.0), None, "{t:?}");
        }
    }

    #[test]
    fn low_confidence_is_refused() {
        let g = Grammar::default();
        assert_eq!(hear(&g, "studio cut the feed", 0.69), None);
        assert!(hear(&g, "studio cut the feed", 0.7).is_some());
    }

    #[test]
    fn score_is_confidence_times_similarity() {
        let g = Grammar::default();
        let m = match_phrase(
            &g,
            &Hypothesis {
                text: "studio cut the feed".into(),
                confidence: 0.8,
                at: 0,
            },
        )
        .unwrap();
        assert!((m.score - 0.8).abs() < 1e-6);
        assert_eq!(m.phrase, "standby");
    }

    #[test]
    fn multi_word_attention() {
        let g = Grammar {
            attention: "hey studio".into(),
            ..Grammar::default()
        };
        assert!(hear(&g, "hey studio cut the feed", 0.9).is_some());
        assert!(hear(&g, "studio cut the feed", 0.9).is_none());
    }

    #[test]
    fn recogniser_gets_the_whole_commands() {
        let p = Grammar::default().recogniser_phrases();
        assert!(
            p.contains(&"studio cut the feed".to_string())
                && p.contains(&"studio we're back".to_string())
        );
        assert_eq!(p.last().unwrap(), "[unk]");
    }

    #[test]
    fn confusable_phrases_are_flagged() {
        assert!(Grammar::default().problems().is_empty());
        let mut g = Grammar::default();
        g.phrases.push(Phrase {
            id: "x".into(),
            text: "cut the feeds".into(),
            action: VoiceAction::Resume,
        });
        assert_eq!(g.problems().len(), 1);
        g.attention = "!!".into();
        assert!(g.problems().iter().any(|p| p.contains("attention")));
    }
}
