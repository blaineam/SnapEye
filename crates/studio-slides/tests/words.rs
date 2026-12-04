//! Owner rule (design/STUDIO-UX.md): no religious or venue-specific words in anything a person sees
//! or any sample data. Internal identifiers may keep their names; this checks quoted string literals
//! in the source (labels, errors, notices), the fixture generator and the fixture expectations.

use std::path::Path;

fn forbidden() -> Vec<String> {
    let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/forbidden-words.txt");
    std::fs::read_to_string(f)
        .expect("design/forbidden-words.txt")
        .lines()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Literals that are file-format keys or accepted input prefixes, not words shown to anyone.
const ALLOWED: &[&str] = &["ccli:", "ccliNo", "scripture"];

fn literals(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut inside = false;
    let mut prev = ' ';
    for c in line.chars() {
        if c == '"' && prev != '\\' {
            if inside {
                out.push(std::mem::take(&mut cur));
            }
            inside = !inside;
        } else if inside {
            cur.push(c);
        }
        prev = c;
    }
    out
}

fn check(path: &Path, quoted_only: bool, bad: &mut Vec<String>) {
    let words = forbidden();
    let text = std::fs::read_to_string(path).unwrap_or_default();
    for (n, line) in text.lines().enumerate() {
        let t = line.trim_start();
        // doc and line comments are read by developers, not shown; the rule is for shown words
        if quoted_only && (t.starts_with("//") || t.starts_with('#')) {
            continue;
        }
        let parts: Vec<String> = if quoted_only {
            literals(line)
        } else {
            vec![line.to_owned()]
        };
        for p in parts {
            if ALLOWED.iter().any(|a| p == *a) {
                continue;
            }
            let low = p.to_lowercase();
            if let Some(w) = words.iter().find(|w| low.contains(w.as_str())) {
                bad.push(format!("{}:{}: {w}: {p}", path.display(), n + 1));
            }
        }
    }
}

#[test]
fn visible_strings_and_fixtures_use_neutral_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut bad = Vec::new();
    for dir in ["src", "src/import"] {
        for e in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "rs") {
                check(&p, true, &mut bad);
            }
        }
    }
    check(
        &root.join("../../scripts/slides/make_fixtures.py"),
        true,
        &mut bad,
    );
    check(&root.join("tests/decks/expectations.json"), false, &mut bad);
    assert!(bad.is_empty(), "forbidden words:\n{}", bad.join("\n"));
}

#[test]
fn kind_labels_are_neutral_and_cover_every_playlist_kind() {
    use studio_slides::output::StageRole;
    use studio_slides::*;
    let words = forbidden();
    for (id, label) in KIND_LABELS {
        assert!(
            !words
                .iter()
                .any(|w| label.to_lowercase().contains(w.as_str())),
            "{id}"
        );
    }
    assert_eq!(kind_label("scripture"), "Reference");
    let item = PlaylistItem::Scripture {
        reference: "x".into(),
        translation: "y".into(),
    };
    assert_eq!((item.kind(), item.kind_label()), ("scripture", "Reference"));
    assert_eq!(
        PlaylistItem::Message { text: "t".into() }.kind_label(),
        "Announcement"
    );
    for r in [
        StageRole::WorshipLeader,
        StageRole::Preacher,
        StageRole::Band,
        StageRole::Tech,
    ] {
        assert!(!words
            .iter()
            .any(|w| r.label().to_lowercase().contains(w.as_str())));
    }
}
