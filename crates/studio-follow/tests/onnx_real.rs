//! The real sentence-embedding model (all-MiniLM-L6-v2, Apache-2.0, downloaded by the CI job, never
//! bundled) through ONNX Runtime. Needs `--features onnx` and `STUDIO_ORT_LIB`, `STUDIO_MINILM_MODEL`,
//! `STUDIO_MINILM_VOCAB`; skipped without them unless `STUDIO_REQUIRE_ONNX` is set.
#![cfg(feature = "onnx")]

use std::path::PathBuf;

use studio_follow::embed::{cosine, Embedder};
use studio_follow::onnx::OnnxEmbedder;
use studio_follow::speech::{ReferenceText, SpeechConfig, SpeechFollower, SpeechSlide};
use studio_follow::{Follower, TimedWord};

fn model() -> Option<OnnxEmbedder> {
    let (lib, model, vocab) = (
        std::env::var_os("STUDIO_ORT_LIB"),
        std::env::var_os("STUDIO_MINILM_MODEL"),
        std::env::var_os("STUDIO_MINILM_VOCAB"),
    );
    let (Some(l), Some(m), Some(v)) = (lib, model, vocab) else {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_ONNX").is_none(),
            "ONNX test environment missing"
        );
        eprintln!("skipped: no ONNX Runtime and model configured");
        return None;
    };
    Some(
        OnnxEmbedder::load(&PathBuf::from(l), &PathBuf::from(m), &PathBuf::from(v))
            .expect("model loads"),
    )
}

#[test]
fn paraphrases_are_closer_than_unrelated_text() {
    let Some(m) = model() else { return };
    let pairs = [
        (
            "Forgiveness frees us from resentment",
            "letting go of old grudges sets people free from bitterness",
        ),
        (
            "Make room at your table for a neighbour",
            "invite somebody from down the street over for dinner",
        ),
        (
            "Pray without ceasing",
            "talk to God constantly throughout your day",
        ),
        (
            "Generosity changes the giver",
            "when you give your money away it transforms you",
        ),
    ];
    let other = "the quarterly budget meeting has been moved to thursday afternoon";
    for (a, b) in pairs {
        let (ea, eb, eo) = (m.embed(a), m.embed(b), m.embed(other));
        assert_eq!(ea.len(), 384);
        let n: f32 = ea.iter().map(|x| x * x).sum();
        assert!((n - 1.0).abs() < 1e-3, "not normalised");
        let (close, far) = (cosine(&ea, &eb), cosine(&ea, &eo));
        eprintln!("{a:?}: paraphrase {close:.2}, unrelated {far:.2}");
        assert!(close > far + 0.2, "{a}: {close} vs {far}");
    }
}

#[test]
fn key_points_are_followed_through_paraphrase_that_shares_no_words() {
    let Some(m) = model() else { return };
    let slides = vec![
        SpeechSlide::new("a", "Forgiveness frees us from resentment", ""),
        SpeechSlide::new("b", "Make room at your table for a neighbour", ""),
        SpeechSlide::new("c", "Generosity changes the giver", ""),
    ];
    let mut f = SpeechFollower::new(
        &slides,
        ReferenceText::default(),
        Some(Box::new(m)),
        SpeechConfig::default(),
    );
    f.relocate(0);
    let say = |f: &mut SpeechFollower, text: &str, mut at: u64| {
        let mut to = vec![];
        for w in text.split_whitespace() {
            to.extend(f.push(&TimedWord::new(w, at, at + 280_000, 0.9)));
            at += 330_000;
        }
        (at, to)
    };
    let (at, m1) = say(&mut f, "so invite somebody from down the street over for dinner this week and just open up your home to them", 1_000_000);
    assert_eq!(m1.last().map(|m| m.to), Some(1), "{m1:?}");
    let (_, m2) = say(
        &mut f,
        "when you give your money away it transforms you and it changes who you become",
        at + 2_000_000,
    );
    assert_eq!(m2.last().map(|m| m.to), Some(2), "{m2:?}");
}
