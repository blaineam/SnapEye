//! Word normalisation, a small phonetic code and word similarity. All matching in this crate
//! (lyrics, references, key points) goes through here so a recogniser's homophones and near misses
//! still count as a match.

/// A word prepared for matching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tok {
    pub norm: String,
    pub phon: String,
    pub filler: bool,
}

impl Tok {
    pub fn new(word: &str) -> Option<Tok> {
        let norm = normalise(word);
        if norm.is_empty() {
            return None;
        }
        Some(Tok {
            phon: phonetic(&norm),
            filler: is_filler(&norm),
            norm,
        })
    }
}

/// Lower-case letters and digits only (apostrophes dropped: "don't" -> "dont").
pub fn normalise(w: &str) -> String {
    w.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Split text into tokens (hyphens and punctuation separate words).
pub fn tokens(text: &str) -> Vec<Tok> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter_map(Tok::new)
        .collect()
}

/// Normalised words only.
pub fn words(text: &str) -> Vec<String> {
    tokens(text).into_iter().map(|t| t.norm).collect()
}

/// Vocalisations that carry no lyric information.
pub fn is_filler(n: &str) -> bool {
    matches!(
        n,
        "oh" | "ooh"
            | "oooh"
            | "ah"
            | "aah"
            | "uh"
            | "um"
            | "umm"
            | "hm"
            | "hmm"
            | "mm"
            | "mmm"
            | "yeah"
            | "yea"
            | "whoa"
            | "woah"
            | "woo"
            | "ha"
            | "huh"
            | "eh"
            | "ay"
            | "ahh"
            | "ohh"
            | "uhh"
            | "la"
            | "na"
            | "oo"
            | "ow"
    )
}

/// Common function words: weak evidence on their own.
pub fn is_stopword(n: &str) -> bool {
    matches!(
        n,
        "a" | "an"
            | "the"
            | "and"
            | "or"
            | "but"
            | "of"
            | "to"
            | "in"
            | "on"
            | "at"
            | "for"
            | "with"
            | "is"
            | "are"
            | "was"
            | "were"
            | "be"
            | "been"
            | "am"
            | "it"
            | "its"
            | "this"
            | "that"
            | "i"
            | "you"
            | "he"
            | "she"
            | "we"
            | "they"
            | "me"
            | "my"
            | "your"
            | "our"
            | "his"
            | "her"
            | "them"
            | "us"
            | "so"
            | "as"
            | "if"
            | "not"
            | "do"
            | "did"
            | "have"
            | "has"
            | "had"
            | "will"
            | "would"
            | "can"
            | "could"
            | "all"
            | "from"
            | "by"
            | "up"
            | "out"
            | "just"
            | "like"
            | "there"
            | "then"
            | "than"
            | "what"
            | "when"
            | "who"
            | "which"
            | "about"
            | "into"
            | "no"
            | "now"
            | "one"
            | "also"
            | "very"
            | "really"
            | "going"
            | "get"
            | "got"
            | "know"
            | "see"
            | "say"
            | "said"
            | "think"
            | "right"
            | "well"
    )
}

/// A compact consonant skeleton (a Metaphone-like code): "knight" and "night", "phone" and "fone"
/// agree. Vowels are dropped except a leading one.
pub fn phonetic(n: &str) -> String {
    let mut s: Vec<char> = n.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    if s.is_empty() {
        return n.to_string();
    }
    let starts = |s: &[char], p: &str| s.iter().take(p.len()).copied().eq(p.chars());
    for (from, drop) in [("kn", 1), ("gn", 1), ("pn", 1), ("wr", 1), ("ps", 1)] {
        if starts(&s, from) {
            s.drain(..drop);
            break;
        }
    }
    if starts(&s, "wh") {
        s.remove(1);
    }
    let mut out = String::new();
    let len = s.len();
    let at = |i: isize| -> char {
        if i < 0 || i as usize >= len {
            '\0'
        } else {
            s[i as usize]
        }
    };
    let mut i = 0isize;
    while (i as usize) < len {
        let c = at(i);
        let nx = at(i + 1);
        if c == nx && c != 'c' {
            i += 1;
            continue;
        }
        let code: Option<&str> = match c {
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' if i == 0 => Some("a"),
            'a' | 'e' | 'i' | 'o' | 'u' => None,
            'y' => {
                if matches!(at(i + 1), 'a' | 'e' | 'i' | 'o' | 'u') {
                    Some("y")
                } else {
                    None
                }
            }
            'h' => {
                if matches!(at(i - 1), 'c' | 's' | 't' | 'p' | 'g')
                    || !matches!(nx, 'a' | 'e' | 'i' | 'o' | 'u')
                {
                    None
                } else {
                    Some("h")
                }
            }
            'w' => {
                if matches!(nx, 'a' | 'e' | 'i' | 'o' | 'u') {
                    Some("w")
                } else {
                    None
                }
            }
            'b' => {
                if at(i - 1) == 'm' && i as usize == len - 1 {
                    None
                } else {
                    Some("b")
                }
            }
            'c' => {
                if nx == 'h' {
                    i += 1;
                    Some("x")
                } else if nx == 'k' {
                    i += 1;
                    Some("k")
                } else if matches!(nx, 'e' | 'i' | 'y') {
                    Some("s")
                } else {
                    Some("k")
                }
            }
            'd' => {
                if nx == 'g' && matches!(at(i + 2), 'e' | 'i' | 'y') {
                    i += 1;
                    Some("j")
                } else {
                    Some("t")
                }
            }
            'g' => {
                if nx == 'h' {
                    i += 1;
                    None
                } else if matches!(nx, 'e' | 'i' | 'y') {
                    Some("j")
                } else {
                    Some("k")
                }
            }
            'p' => {
                if nx == 'h' {
                    i += 1;
                    Some("f")
                } else {
                    Some("p")
                }
            }
            'q' => Some("k"),
            's' => {
                if nx == 'h' {
                    i += 1;
                    Some("x")
                } else {
                    Some("s")
                }
            }
            't' => {
                if nx == 'h' {
                    i += 1;
                    Some("0")
                } else if nx == 'c' && at(i + 2) == 'h' {
                    Some("")
                } else {
                    Some("t")
                }
            }
            'v' => Some("f"),
            'x' => Some("ks"),
            'z' => Some("s"),
            'k' | 'j' | 'l' | 'm' | 'n' | 'r' | 'f' => {
                out.push(c);
                None
            }
            _ => None,
        };
        if let Some(code) = code {
            out.push_str(code);
        }
        i += 1;
    }
    if out.is_empty() {
        n.to_string()
    } else {
        out
    }
}

pub fn stem(n: &str) -> &str {
    for suf in ["ing", "ed", "es", "s"] {
        if let Some(b) = n.strip_suffix(suf) {
            if b.len() >= 3 {
                return b.trim_end_matches('e');
            }
        }
    }
    n.trim_end_matches('e')
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            cur[j] = (prev[j - 1] + usize::from(a[i - 1] != b[j - 1]))
                .min(prev[j] + 1)
                .min(cur[j - 1] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// How alike two words are, 0.0 (nothing) to 1.0 (the same word).
pub fn sim(a: &Tok, b: &Tok) -> f32 {
    if a.norm == b.norm {
        return 1.0;
    }
    if stem(&a.norm) == stem(&b.norm) {
        return 0.9;
    }
    if a.phon == b.phon && a.phon.len() >= 2 {
        return 0.75;
    }
    let max = a.norm.len().max(b.norm.len());
    if max >= 4 {
        let r = 1.0 - levenshtein(&a.norm, &b.norm) as f32 / max as f32;
        if r >= 0.7 {
            return r * 0.8;
        }
        let pmax = a.phon.len().max(b.phon.len());
        if pmax >= 3 {
            let pr = 1.0 - levenshtein(&a.phon, &b.phon) as f32 / pmax as f32;
            if pr >= 0.75 {
                return pr * 0.6;
            }
        }
    }
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(w: &str) -> Tok {
        Tok::new(w).unwrap()
    }

    #[test]
    fn homophones_and_near_misses_match() {
        assert!(sim(&t("night"), &t("knight")) > 0.7);
        assert!(sim(&t("grace"), &t("graces")) >= 0.9);
        assert!(sim(&t("praise"), &t("prays")) > 0.5);
        assert!(sim(&t("amazing"), &t("amazin")) > 0.5);
        assert_eq!(sim(&t("holy"), &t("mountain")), 0.0);
        assert_eq!(sim(&t("Holy,"), &t("holy")), 1.0);
    }

    #[test]
    fn tokenises_punctuation_and_contractions() {
        let w = words("Don't you -- hold back, (hold on)!");
        assert_eq!(w, ["dont", "you", "hold", "back", "hold", "on"]);
    }

    #[test]
    fn fillers_flagged() {
        assert!(t("Oh").filler && t("yeah").filler && !t("lord").filler);
    }
}
