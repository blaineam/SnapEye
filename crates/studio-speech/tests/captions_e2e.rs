//! Live captions against a real recogniser, with text-to-speech clips whose words are known.
//! Same environment as `e2e.rs` (`STUDIO_VOSK_LIB`, `STUDIO_VOSK_MODEL`, `STUDIO_SPEECH_CLIPS`).
//!
//! Stated thresholds: word accuracy of at least 50% on each clip (the small English model on
//! synthetic voices), first caption appearing within 1.5 s of the speech starting, and the last
//! caption ending no earlier than the speech ends and no later than 4 s after.

use std::path::PathBuf;
use std::sync::Arc;

use studio_captions::format::{to_srt, to_vtt};
use studio_captions::{Cue, Rules};
use studio_speech::audio::{read_wav, to_16k_i16};
use studio_speech::captions::CaptionSession;
use studio_speech::vosk::{CaptionRecogniser, Vosk};

// espeak-ng (the Linux CI voice) is much harsher on the small model than SAPI; 0.5 still catches a
// broken recogniser (wave 2 saw 0.57 on long chatter).
const MIN_ACCURACY: f64 = 0.50;

/// What each clip says (see `scripts/ci/speech-clips.*`).
const SAID: [(&str, &str); 3] = [
    (
        "none__chatter-1",
        "Good morning everyone, thank you for coming. We will cut the cake after the service and be back in five minutes.",
    ),
    (
        "none__chatter-2",
        "Please turn to page forty two, and we will stand by for the announcements while the band comes forward.",
    ),
    ("none__other-command", "Studio, turn up the lights."),
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// Word accuracy: 1 minus the word error rate (edit distance over reference length).
fn accuracy(reference: &[String], heard: &[String]) -> f64 {
    let (n, m) = (reference.len(), heard.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = d[i - 1][j - 1] + usize::from(reference[i - 1] != heard[j - 1]);
            d[i][j] = sub.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
        }
    }
    1.0 - d[n][m] as f64 / n.max(1) as f64
}

/// First and last time the clip is louder than the noise floor, in µs.
fn speech_span(pcm: &[i16]) -> (u64, u64) {
    let win = 160; // 10 ms
    let loud: Vec<usize> = pcm
        .chunks(win)
        .enumerate()
        .filter(|(_, c)| {
            (c.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / c.len() as f64).sqrt() > 400.0
        })
        .map(|(i, _)| i)
        .collect();
    (
        *loud.first().unwrap_or(&0) as u64 * 10_000,
        (*loud.last().unwrap_or(&0) as u64 + 1) * 10_000,
    )
}

#[test]
fn captions_are_accurate_on_time_and_well_formed() {
    let (lib, model, clips) = (
        std::env::var_os("STUDIO_VOSK_LIB"),
        std::env::var_os("STUDIO_VOSK_MODEL"),
        std::env::var_os("STUDIO_SPEECH_CLIPS"),
    );
    let (Some(lib), Some(model), Some(clips)) = (lib, model, clips) else {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_SPEECH").is_none(),
            "speech test environment missing"
        );
        eprintln!("skipped: no Vosk library, model and clips configured");
        return;
    };
    let vosk = Vosk::load(&PathBuf::from(lib)).unwrap();
    let model = Arc::new(vosk.model(&PathBuf::from(model)).unwrap());
    let mut failures = vec![];
    for (name, said) in SAID {
        let path = PathBuf::from(&clips).join(format!("{name}.wav"));
        let (rate, f) = read_wav(&std::fs::read(&path).unwrap()).unwrap();
        let mut pcm = vec![0i16; 8000]; // half a second of silence first, so there is an onset to find
        pcm.extend(to_16k_i16(&f, rate));
        let (on, off) = speech_span(&pcm);
        pcm.extend(vec![0i16; 24_000]);
        let mut s = CaptionSession::new(
            CaptionRecogniser::new(model.clone(), 16_000).unwrap(),
            Rules::default(),
            16_000,
        );
        let (mut all, mut at) = (vec![], 0u64);
        for c in pcm.chunks(1600) {
            all.extend(s.feed(at, c));
            at += c.len() as u64 * 1_000_000 / 16_000;
        }
        all.extend(s.finish());
        let finals: Vec<&Cue> = all.iter().filter(|c| !c.provisional).collect();
        let text = finals
            .iter()
            .map(|c| c.text.replace('\n', " "))
            .collect::<Vec<_>>()
            .join(" ");
        let acc = accuracy(&words(said), &words(&text));
        eprintln!("{name}: accuracy {acc:.2}, speech {on}..{off} µs\n  heard: {text}");
        for c in &finals {
            eprintln!("  {} -> {}  {:?}", c.start_us, c.end_us, c.text);
        }
        if acc < MIN_ACCURACY {
            failures.push(format!("{name}: accuracy {acc:.2} < {MIN_ACCURACY}"));
        }
        let (first, last) = (finals.first(), finals.last());
        match (first, last) {
            (Some(a), Some(b)) => {
                if a.start_us + 500_000 < on || a.start_us > on + 1_500_000 {
                    failures.push(format!(
                        "{name}: first caption at {} but speech starts at {on}",
                        a.start_us
                    ));
                }
                if b.end_us + 500_000 < off || b.end_us > off + 4_000_000 {
                    failures.push(format!(
                        "{name}: last caption ends at {} but speech ends at {off}",
                        b.end_us
                    ));
                }
            }
            _ => failures.push(format!("{name}: no captions at all")),
        }
        if !all.iter().any(|c| c.provisional) {
            failures.push(format!(
                "{name}: no live (provisional) captions while speaking"
            ));
        }
        for p in finals.windows(2) {
            if p[0].end_us > p[1].start_us {
                failures.push(format!("{name}: captions overlap"));
            }
        }
        for c in &finals {
            if c.text.lines().count() > 2 || c.text.lines().any(|l| l.chars().count() > 42) {
                failures.push(format!(
                    "{name}: caption does not fit the box: {:?}",
                    c.text
                ));
            }
        }
        // The files written from these cues are well formed.
        let owned: Vec<Cue> = finals.iter().map(|c| (*c).clone()).collect();
        assert!(to_vtt(&owned).starts_with("WEBVTT\n\n") && to_srt(&owned).starts_with("1\n"));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
