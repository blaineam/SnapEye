//! No venue-specific words in what the engine shows or documents (design/STUDIO-UX.md, "Words").
//! The word list is shared (`design/forbidden-words.txt`); identifiers written in `code` in the
//! protocol document are exempt, labels are not, and so are the wire ids in [`WIRE_IDS`].

use std::path::Path;

/// Ids a client sends, never shown to anyone, that the engine has to name (the phone allow-list).
const WIRE_IDS: &[&str] = &["pres_scripture_add"];

fn words(root: &Path) -> Vec<String> {
    std::fs::read_to_string(root.join("../design/forbidden-words.txt"))
        .unwrap()
        .lines()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

fn scan(dir: &Path, list: &[String], hits: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name()
                .is_some_and(|n| n == "target" || n == "fixtures")
            {
                continue;
            }
            scan(&p, list, hits);
        } else if p
            .extension()
            .is_some_and(|x| ["rs", "md", "json", "txt"].contains(&x.to_str().unwrap_or("")))
        {
            if p.file_name().is_some_and(|n| n == "words.rs") {
                continue;
            }
            let mut text = std::fs::read_to_string(&p)
                .unwrap_or_default()
                .to_lowercase();
            for id in WIRE_IDS {
                text = text.replace(&format!("\"{id}\""), "\"\"");
            }
            for w in list {
                if text.contains(w.as_str()) {
                    hits.push(format!("{}: {w}", p.display()));
                }
            }
        }
    }
}

#[test]
fn the_engine_crates_and_the_protocol_doc_use_neutral_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let list = words(&root);
    assert!(list.len() >= 10, "the shared word list was not read");
    let mut hits = vec![];
    for c in [
        "studio-core",
        "studio-auto",
        "studio-audio",
        "studio-integration",
    ] {
        scan(&root.join(c), &list, &mut hits);
    }
    // the document: prose only, not the `identifiers` in code spans
    let doc = std::fs::read_to_string(root.join("../design/STUDIO-PROTOCOL.md"))
        .unwrap()
        .to_lowercase();
    let prose: String = doc.split('`').step_by(2).collect::<Vec<_>>().join(" ");
    for w in &list {
        if prose.contains(w.as_str()) {
            hits.push(format!("design/STUDIO-PROTOCOL.md: {w}"));
        }
    }
    assert!(hits.is_empty(), "venue-specific words: {hits:?}");
}
