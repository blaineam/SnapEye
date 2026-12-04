//! Wording lint for the audio crates: no word from `design/forbidden-words.txt` in any source,
//! test, fixture or CI clip script (sample phrases and transcripts are things a person reads).

use std::path::{Path, PathBuf};

const CRATES: &[&str] = &[
    "studio-speech",
    "studio-audio",
    "studio-audio-rt",
    "studio-vst3",
    "studio-vst3-testplugin",
    "studio-au",
    "studio-plugin-window",
    "studio-captions",
];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            walk(&p, out);
        } else if matches!(
            p.extension().and_then(|x| x.to_str()),
            Some("rs" | "sh" | "ps1" | "vtt" | "srt" | "md" | "toml" | "yml" | "txt" | "json")
        ) {
            out.push(p);
        }
    }
}

#[test]
fn none_of_the_forbidden_words_appear_in_the_audio_crates() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let list = std::fs::read_to_string(root.join("design/forbidden-words.txt")).unwrap();
    let words: Vec<String> = list
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_lowercase)
        .collect();
    assert!(words.len() >= 5, "the word list was not read");
    let mut files = vec![];
    for c in CRATES {
        walk(&root.join("crates").join(c), &mut files);
    }
    for f in ["scripts/ci/speech-clips.sh", "scripts/ci/speech-clips.ps1"] {
        files.push(root.join(f));
    }
    let mut found = vec![];
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else {
            continue;
        };
        for (n, line) in text.lines().enumerate() {
            let l = line.to_lowercase();
            for w in &words {
                if l.contains(w) {
                    found.push(format!("{}:{}: {w}", f.display(), n + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "forbidden words:\n{}", found.join("\n"));
}
