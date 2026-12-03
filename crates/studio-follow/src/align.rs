//! Smith-Waterman local alignment over words, with fuzzy word matching. Finds where a short
//! stretch of speech best lines up inside a longer text, tolerating dropped, added and
//! substituted words.

use crate::text::{sim, Tok};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alignment {
    pub score: f32,
    /// Query words that matched a target word.
    pub matched: usize,
    pub q_end: usize,
    pub t_start: usize,
    pub t_end: usize,
}

pub fn local_align(q: &[Tok], t: &[Tok]) -> Alignment {
    let (n, m) = (q.len(), t.len());
    if n == 0 || m == 0 {
        return Alignment::default();
    }
    let w = m + 1;
    let mut h = vec![0f32; (n + 1) * w];
    // (matched count, target start) carried along the best path
    let mut meta = vec![(0usize, 0usize); (n + 1) * w];
    let mut best = Alignment::default();
    for i in 1..=n {
        for j in 1..=m {
            let s = sim(&q[i - 1], &t[j - 1]);
            let sub = if s >= 0.6 { 2.0 * s } else { -1.0 };
            let diag = h[(i - 1) * w + j - 1] + sub;
            let up = h[(i - 1) * w + j] - 1.0;
            let left = h[i * w + j - 1] - 1.0;
            let v = diag.max(up).max(left).max(0.0);
            h[i * w + j] = v;
            meta[i * w + j] = if v == 0.0 {
                (0, j)
            } else if v == diag {
                let (mc, ts) = meta[(i - 1) * w + j - 1];
                let ts = if h[(i - 1) * w + j - 1] == 0.0 {
                    j - 1
                } else {
                    ts
                };
                (mc + usize::from(s >= 0.6), ts)
            } else if v == up {
                meta[(i - 1) * w + j]
            } else {
                meta[i * w + j - 1]
            };
            if v > best.score {
                best = Alignment {
                    score: v,
                    matched: meta[i * w + j].0,
                    q_end: i,
                    t_start: meta[i * w + j].1,
                    t_end: j,
                };
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::tokens;

    #[test]
    fn finds_a_phrase_with_errors() {
        let q = tokens("the lord is my shepherd i shall not want");
        let t = tokens(
            "psalm twenty three the lord is my sheperd i will not want he makes me lie down",
        );
        let a = local_align(&q, &t);
        assert!(a.matched >= 6, "{a:?}");
        let none = local_align(&tokens("completely unrelated words here"), &t);
        assert!(none.matched <= 1);
    }
}
