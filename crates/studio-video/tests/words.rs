//! Owner rule (design/STUDIO-UX.md): no religious or venue-specific words in anything a person
//! sees or in sample data. Internal identifiers keep their names; this checks every quoted string
//! literal and every comment in this crate's sources and tests, against the shared list.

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

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Words that are identifiers of the public API (the output role every host names), not shown.
const IDENTIFIERS: &[&str] = &["sanctuary"];

#[test]
fn no_forbidden_words_in_strings_or_comments() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for d in [
        root.join("src"),
        root.join("tests"),
        root.join("../snapeye-platform/src"),
    ] {
        walk(&d, &mut files);
    }
    let words = forbidden();
    let mut bad = Vec::new();
    for f in files {
        if f.ends_with("words.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        for (n, line) in text.lines().enumerate() {
            // A line's shown text: its comment, and anything inside quotes. Code is exempt.
            let t = line.trim_start();
            let mut parts: Vec<&str> = Vec::new();
            if t.starts_with("//") {
                parts.push(t);
            } else {
                let mut it = line.split('"');
                it.next();
                parts.extend(it.step_by(2));
                if let Some(i) = line.find("//") {
                    parts.push(&line[i..]);
                }
            }
            for p in parts {
                let low = p.to_lowercase();
                for w in &words {
                    if IDENTIFIERS.contains(&w.as_str()) {
                        continue;
                    }
                    if low.contains(w.as_str()) {
                        bad.push(format!("{}:{}: {w}: {t}", f.display(), n + 1));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "forbidden words:\n{}", bad.join("\n"));
}
