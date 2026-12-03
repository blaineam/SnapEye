//! A BERT-style WordPiece tokenizer (lower-cased vocabulary such as all-MiniLM-L6-v2's), so a
//! sentence-embedding model can be fed without any tokenizer dependency.

use std::collections::HashMap;

pub struct WordPiece {
    vocab: HashMap<String, i64>,
    cls: i64,
    sep: i64,
    unk: i64,
    max_len: usize,
}

impl WordPiece {
    /// `vocab` is the model's `vocab.txt`: one token per line, the line number is its id.
    pub fn from_vocab(vocab: &str, max_len: usize) -> Option<WordPiece> {
        let map: HashMap<String, i64> = vocab
            .lines()
            .enumerate()
            .map(|(i, t)| (t.trim().to_string(), i as i64))
            .collect();
        Some(WordPiece {
            cls: *map.get("[CLS]")?,
            sep: *map.get("[SEP]")?,
            unk: *map.get("[UNK]")?,
            vocab: map,
            max_len: max_len.max(3),
        })
    }

    fn basic(text: &str) -> Vec<String> {
        let mut out = vec![];
        let mut cur = String::new();
        for c in text.chars() {
            if c.is_alphanumeric() {
                cur.extend(c.to_lowercase());
            } else {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                if !c.is_whitespace() && !c.is_control() {
                    out.push(c.to_string());
                }
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    fn word(&self, w: &str, out: &mut Vec<i64>) {
        let chars: Vec<char> = w.chars().collect();
        let mut start = 0;
        let mut pieces = vec![];
        while start < chars.len() {
            let mut end = chars.len();
            let mut found = None;
            while end > start {
                let s: String = chars[start..end].iter().collect();
                let key = if start > 0 { format!("##{s}") } else { s };
                if let Some(&id) = self.vocab.get(&key) {
                    found = Some(id);
                    break;
                }
                end -= 1;
            }
            match found {
                Some(id) => {
                    pieces.push(id);
                    start = end;
                }
                None => {
                    out.push(self.unk);
                    return;
                }
            }
        }
        out.extend(pieces);
    }

    /// `[CLS] pieces... [SEP]`, truncated to the maximum length.
    pub fn encode(&self, text: &str) -> Vec<i64> {
        let mut ids = vec![self.cls];
        for w in Self::basic(text) {
            self.word(&w, &mut ids);
            if ids.len() >= self.max_len - 1 {
                ids.truncate(self.max_len - 1);
                break;
            }
        }
        ids.push(self.sep);
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_into_word_pieces_and_adds_markers() {
        let vocab = "[PAD]\n[UNK]\n[CLS]\n[SEP]\nhospital\n##ity\nopen\ndoor\n##s\n,";
        let t = WordPiece::from_vocab(vocab, 16).unwrap();
        assert_eq!(
            t.encode("Hospitality, open doors"),
            vec![2, 4, 5, 9, 6, 7, 8, 3]
        );
        assert_eq!(t.encode("zzz"), vec![2, 1, 3]);
        let short = WordPiece::from_vocab(vocab, 4).unwrap();
        assert_eq!(short.encode("open door open door").len(), 4);
    }
}
