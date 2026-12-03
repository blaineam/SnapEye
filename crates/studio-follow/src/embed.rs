//! Sentence embeddings for key-point matching. A real model (a small sentence-embedding model
//! run through ONNX Runtime, downloaded by the user, never bundled) plugs in behind [`Embedder`];
//! the deterministic [`HashEmbedder`] is what tests and the no-model default use.

pub trait Embedder: Send {
    /// An L2-normalised vector for `text`.
    fn embed(&self, text: &str) -> Vec<f32>;
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Hashed bag of word stems and character trigrams. No model, fully deterministic; a stand-in for
/// CI and a weak fallback (it knows word overlap, not meaning).
#[derive(Clone, Debug)]
pub struct HashEmbedder {
    pub dims: usize,
}

impl Default for HashEmbedder {
    fn default() -> Self {
        HashEmbedder { dims: 384 }
    }
}

fn fnv(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl Embedder for HashEmbedder {
    fn embed(&self, text: &str) -> Vec<f32> {
        let mut v = vec![0f32; self.dims];
        for t in crate::text::tokens(text) {
            if crate::text::is_stopword(&t.norm) || t.filler {
                continue;
            }
            let st = crate::text::stem(&t.norm);
            v[(fnv(st) % self.dims as u64) as usize] += 1.0;
        }
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if n > 0.0 {
            v.iter_mut().for_each(|x| *x /= n);
        }
        v
    }
}
