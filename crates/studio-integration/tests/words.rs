//! No venue-specific words in what the engine shows or documents (design/STUDIO-UX.md, "Words").

use std::path::Path;

const FORBIDDEN: [&str; 10] = [
    "pulpit",
    "choir",
    "sanctuary",
    "sermon",
    "pastor",
    "scripture",
    "hymn",
    "congregation",
    "ccli",
    "church",
];

fn scan(dir: &Path, hits: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name()
                .is_some_and(|n| n == "target" || n == "fixtures")
            {
                continue;
            }
            scan(&p, hits);
        } else if p
            .extension()
            .is_some_and(|x| ["rs", "md", "json", "txt"].contains(&x.to_str().unwrap_or("")))
        {
            if p.file_name().is_some_and(|n| n == "words.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&p)
                .unwrap_or_default()
                .to_lowercase();
            for w in FORBIDDEN {
                if text.contains(w) {
                    hits.push(format!("{}: {w}", p.display()));
                }
            }
        }
    }
}

#[test]
fn the_engine_crates_and_the_protocol_doc_use_neutral_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut hits = vec![];
    for c in [
        "studio-core",
        "studio-auto",
        "studio-audio",
        "studio-integration",
    ] {
        scan(&root.join(c), &mut hits);
    }
    let doc = std::fs::read_to_string(root.join("../design/STUDIO-PROTOCOL.md"))
        .unwrap()
        .to_lowercase();
    for w in FORBIDDEN {
        if doc.contains(w) {
            hits.push(format!("design/STUDIO-PROTOCOL.md: {w}"));
        }
    }
    assert!(hits.is_empty(), "venue-specific words: {hits:?}");
}
