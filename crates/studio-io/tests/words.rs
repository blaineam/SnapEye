//! Owner rule (design/STUDIO-UX.md): no religious or venue-specific words in anything a person
//! sees or in sample data. This reads the shared list (design/forbidden-words.txt) and checks the
//! quoted string literals of this crate's source, tests and examples, and of the host files that
//! present streaming, chat and guests.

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

fn literals(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut cur, mut inside, mut prev) = (String::new(), false, ' ');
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

fn check(path: &Path, words: &[String], bad: &mut Vec<String>) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    for (n, line) in text.lines().enumerate() {
        let t = line.trim_start();
        if t.starts_with("//") {
            continue;
        }
        for p in literals(line) {
            let low = p.to_lowercase();
            if let Some(w) = words.iter().find(|w| low.contains(w.as_str())) {
                bad.push(format!("{}:{}: {w}: {p}", path.display(), n + 1));
            }
        }
    }
}

#[test]
fn strings_and_sample_data_use_neutral_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let words = forbidden();
    let mut bad = Vec::new();
    for dir in [
        "src",
        "tests",
        "examples",
        "../studio-host/src",
        "../studio-host/examples",
    ] {
        let Ok(rd) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let host_file = !dir.contains("studio-host")
                || matches!(
                    name,
                    "stream.rs" | "chat.rs" | "guests.rs" | "phone_host.rs" | "guest_host.rs"
                );
            if p.extension().is_some_and(|x| x == "rs") && name != "words.rs" && host_file {
                check(&p, &words, &mut bad);
            }
        }
    }
    assert!(bad.is_empty(), "forbidden words:\n{}", bad.join("\n"));
}
