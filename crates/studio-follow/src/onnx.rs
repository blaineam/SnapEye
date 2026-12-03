//! A sentence-embedding model through ONNX Runtime (MIT), loaded at run time from files the user
//! downloaded: the runtime library, a model such as all-MiniLM-L6-v2 (Apache-2.0) and its
//! `vocab.txt`. Nothing is bundled.

use std::path::Path;
use std::sync::Mutex;

use ort::session::Session;
use ort::value::Tensor;

use crate::embed::Embedder;
use crate::wordpiece::WordPiece;

pub struct OnnxEmbedder {
    session: Mutex<Session>,
    tokenizer: WordPiece,
}

impl OnnxEmbedder {
    pub fn load(runtime_lib: &Path, model: &Path, vocab: &Path) -> Result<OnnxEmbedder, String> {
        let env = ort::init_from(runtime_lib)
            .map_err(|e| e.to_string())?
            .build()
            .map_err(|e| e.to_string())?;
        let session = Session::builder(&env)
            .map_err(|e| e.to_string())?
            .commit_from_file(model)
            .map_err(|e| e.to_string())?;
        let vocab = std::fs::read_to_string(vocab).map_err(|e| e.to_string())?;
        let tokenizer =
            WordPiece::from_vocab(&vocab, 128).ok_or("vocab.txt lacks [CLS], [SEP] or [UNK]")?;
        Ok(OnnxEmbedder {
            session: Mutex::new(session),
            tokenizer,
        })
    }

    fn run(&self, text: &str) -> Result<Vec<f32>, String> {
        let ids = self.tokenizer.encode(text);
        let n = ids.len();
        let shape = vec![1i64, n as i64];
        let mk = |v: Vec<i64>| Tensor::from_array((shape.clone(), v)).map_err(|e| e.to_string());
        let mut session = self.session.lock().map_err(|e| e.to_string())?;
        let mut inputs = ort::inputs!["input_ids" => mk(ids)?, "attention_mask" => mk(vec![1; n])?];
        if session
            .inputs()
            .iter()
            .any(|i| i.name() == "token_type_ids")
        {
            inputs.push(("token_type_ids".into(), mk(vec![0; n])?.into()));
        }
        let outputs = session.run(inputs).map_err(|e| e.to_string())?;
        let (shape, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        let dims = shape[2] as usize;
        let mut pooled = vec![0f32; dims];
        for t in 0..n {
            for d in 0..dims {
                pooled[d] += data[t * dims + d];
            }
        }
        let norm = pooled.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
        Ok(pooled.into_iter().map(|x| x / norm).collect())
    }
}

impl Embedder for OnnxEmbedder {
    fn embed(&self, text: &str) -> Vec<f32> {
        self.run(text).unwrap_or_default()
    }
}
