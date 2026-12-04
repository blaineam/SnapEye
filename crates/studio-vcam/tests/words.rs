//! Owner rule (design/STUDIO-UX.md): no religious or venue-specific words anywhere in the virtual
//! camera and microphone: code, tests, scripts and docs. The list is design/forbidden-words.txt.
//! This crate, the studio-vcam-mf and studio-vcam-ffi crates, the macOS camera extension, the vcam CI
//! scripts and workflow and the design doc are all scanned in full (comments too).

use std::path::{Path, PathBuf};

fn forbidden() -> Vec<String> {
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/forbidden-words.txt");
    std::fs::read_to_string(f)
        .expect("design/forbidden-words.txt")
        .lines()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

#[test]
fn virtual_camera_and_microphone_use_neutral_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let words = forbidden();
    let mut all = Vec::new();
    for d in [
        "crates/studio-vcam",
        "crates/studio-vcam-mf",
        "crates/studio-vcam-ffi",
        "apple/macOS/CameraExtension",
    ] {
        files(&root.join(d), &mut all);
    }
    for f in std::fs::read_dir(root.join("scripts/ci"))
        .unwrap()
        .flatten()
    {
        if f.file_name().to_string_lossy().starts_with("vcam") {
            all.push(f.path());
        }
    }
    all.push(root.join("design/STUDIO-VCAM.md"));
    all.push(root.join(".github/workflows/vcam.yml"));
    let mut bad = Vec::new();
    for p in all {
        // this file mentions no listed word itself, but skip it so the list can never trip on it
        if p.ends_with("tests/words.rs") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue; // binary
        };
        for (n, line) in text.lines().enumerate() {
            let low = line.to_lowercase();
            if let Some(w) = words.iter().find(|w| low.contains(w.as_str())) {
                bad.push(format!("{}:{}: {w}", p.display(), n + 1));
            }
        }
    }
    assert!(bad.is_empty(), "forbidden words:\n{}", bad.join("\n"));
}
