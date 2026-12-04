//! Owner rule (design/STUDIO-UX.md): no religious or venue-specific words in anything a person sees
//! or any sample data. Reads the shared list design/forbidden-words.txt and checks the crate's source
//! and tests (quoted strings only) and its design doc (every line).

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

fn rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn shown_words_and_docs_are_neutral() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let words = forbidden();
    let mut bad = Vec::new();
    let mut files = Vec::new();
    rs_files(&root.join("src"), &mut files);
    rs_files(&root.join("tests"), &mut files);
    for p in files {
        // whole lines, comments included: nothing in these crates needs those words
        for (n, line) in std::fs::read_to_string(&p)
            .unwrap_or_default()
            .lines()
            .enumerate()
        {
            let low = line.to_lowercase();
            if let Some(w) = words.iter().find(|w| low.contains(w.as_str())) {
                bad.push(format!("{}:{}: {w}", p.display(), n + 1));
            }
        }
    }
    let doc = root.join("../../design/STUDIO-CAMERA.md");
    for (n, line) in std::fs::read_to_string(&doc)
        .unwrap_or_default()
        .lines()
        .enumerate()
    {
        let low = line.to_lowercase();
        if let Some(w) = words.iter().find(|w| low.contains(w.as_str())) {
            bad.push(format!("{}:{}: {w}", doc.display(), n + 1));
        }
    }
    assert!(bad.is_empty(), "forbidden words:\n{}", bad.join("\n"));
}
