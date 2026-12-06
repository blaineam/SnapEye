//! The words the desktop shell shows outside the web pages: the tray menu, notifications, message
//! boxes, window titles. The tables are the same JSON files the web pages use
//! (`ui/studio/i18n/<lang>.json`, keyed by the English text), embedded in the program.
//!
//! `t("English text")` gives the text in the person's language; `tf("... {1} ... {2}", &[a, b])`
//! fills the placeholders, which a translation may reorder. An unknown key is shown as it is
//! (English), so a missing entry never hides a message.
//!
//! Language: `SNAPEYE_LANG`, else `LC_ALL`, `LC_MESSAGES`, `LANG` (Linux), else the Windows user
//! locale. The mapping is the one `pickLanguage` in `ui/studio/i18n/i18n.js` uses.
#![cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]

use std::collections::HashMap;
use std::sync::OnceLock;

/// The nine languages; English is the source and has no table.
pub const LANGUAGES: [&str; 9] = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"];

/// The table text of a language (empty for English).
fn source(lang: &str) -> &'static str {
    match lang {
        "de" => include_str!("../ui/studio/i18n/de.json"),
        "es" => include_str!("../ui/studio/i18n/es.json"),
        "fr" => include_str!("../ui/studio/i18n/fr.json"),
        "it" => include_str!("../ui/studio/i18n/it.json"),
        "ja" => include_str!("../ui/studio/i18n/ja.json"),
        "ko" => include_str!("../ui/studio/i18n/ko.json"),
        "pt-BR" => include_str!("../ui/studio/i18n/pt-BR.json"),
        "zh-Hans" => include_str!("../ui/studio/i18n/zh-Hans.json"),
        _ => "",
    }
}

/// One language's table, parsed. A table that does not parse is empty (English shows instead).
fn parse(lang: &str) -> HashMap<String, String> {
    serde_json::from_str(source(lang)).unwrap_or_default()
}

/// A locale name ("de_DE.UTF-8", "pt-BR", "zh_TW", "en") as one of the nine languages.
pub fn pick_language(want: &str) -> &'static str {
    let w = want.trim().to_lowercase();
    if w.starts_with("zh") {
        return "zh-Hans";
    }
    if w.starts_with("pt") {
        return "pt-BR";
    }
    let base = w
        .split(['.', '@', '_', '-'])
        .next()
        .unwrap_or_default()
        .to_string();
    LANGUAGES
        .iter()
        .copied()
        .find(|l| l.to_lowercase() == base)
        .unwrap_or("en")
}

/// The language from environment-style values: `SNAPEYE_LANG` first, then the POSIX locale
/// variables in their order of precedence. "C", "POSIX" and empty values say nothing.
pub fn language_from(get: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
    ["SNAPEYE_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| get(k))
        .map(|v| v.trim().to_string())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX")
        .map(|v| pick_language(&v))
}

/// The Windows user's display locale name ("de-DE"), if it can be read.
#[cfg(windows)]
fn windows_locale() -> Option<String> {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: the buffer is the documented LOCALE_NAME_MAX_LENGTH wide.
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..(n as usize - 1)]))
}

#[cfg(not(windows))]
fn windows_locale() -> Option<String> {
    None
}

/// The language this run shows, chosen once.
pub fn language() -> &'static str {
    static LANG: OnceLock<&'static str> = OnceLock::new();
    LANG.get_or_init(|| {
        let env = language_from(|k| std::env::var(k).ok());
        // The environment wins only where it names a language of its own (SNAPEYE_LANG on any
        // system, the POSIX variables on Linux); Windows otherwise asks the system.
        match env {
            Some(l) if cfg!(not(windows)) || std::env::var_os("SNAPEYE_LANG").is_some() => l,
            _ => windows_locale().map_or(env.unwrap_or("en"), |n| pick_language(&n)),
        }
    })
}

fn table() -> &'static HashMap<String, String> {
    static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();
    TABLE.get_or_init(|| parse(language()))
}

fn lookup(table: &HashMap<String, String>, key: &str) -> String {
    table.get(key).cloned().unwrap_or_else(|| key.to_string())
}

/// Fill {1} {2} ... from `args` in one pass (an argument that itself holds "{1}" stays as it is).
pub fn fill(text: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close)
                if !after[..close].is_empty()
                    && after[..close].bytes().all(|b| b.is_ascii_digit()) =>
            {
                let n: usize = after[..close].parse().unwrap_or(0);
                match n.checked_sub(1).and_then(|i| args.get(i)) {
                    Some(a) => out.push_str(a),
                    None => out.push_str(&rest[open..open + close + 2]),
                }
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text for `key` (the English text) in the person's language.
pub fn t(key: &str) -> String {
    lookup(table(), key)
}

/// Like `t`, then {1} {2} ... filled from `args`.
pub fn tf(key: &str, args: &[&str]) -> String {
    fill(&t(key), args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn locale_names_map_to_the_nine_languages() {
        for (want, lang) in [
            ("de_DE.UTF-8", "de"),
            ("de", "de"),
            ("es-MX", "es"),
            ("fr_CA.UTF-8", "fr"),
            ("it_IT@euro", "it"),
            ("ja-JP", "ja"),
            ("ko_KR.eucKR", "ko"),
            ("pt_PT", "pt-BR"),
            ("pt-BR", "pt-BR"),
            ("zh_CN.UTF-8", "zh-Hans"),
            ("zh-TW", "zh-Hans"),
            ("en_US.UTF-8", "en"),
            ("sv_SE", "en"),
            ("C", "en"),
            ("", "en"),
        ] {
            assert_eq!(pick_language(want), lang, "{want}");
        }
    }

    #[test]
    fn the_environment_picks_in_order_and_skips_c() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(language_from(env(&[])), None);
        assert_eq!(language_from(env(&[("LANG", "fr_FR.UTF-8")])), Some("fr"));
        assert_eq!(
            language_from(env(&[("LANG", "fr_FR"), ("LC_ALL", "ja_JP")])),
            Some("ja")
        );
        assert_eq!(
            language_from(env(&[("LC_ALL", "C"), ("LANG", "ko_KR")])),
            Some("ko")
        );
        assert_eq!(
            language_from(env(&[("SNAPEYE_LANG", "de"), ("LC_ALL", "ja_JP")])),
            Some("de")
        );
        assert_eq!(language_from(env(&[("LANG", "POSIX")])), None);
    }

    #[test]
    fn placeholders_are_filled_in_the_translations_order() {
        assert_eq!(fill("{2} before {1}", &["a", "b"]), "b before a");
        assert_eq!(fill("no placeholders", &["a"]), "no placeholders");
        assert_eq!(fill("{1}, {1}", &["x"]), "x, x");
        // A missing argument and a stray brace stay as written; an argument is never re-read.
        assert_eq!(fill("{3} { {x} {1}", &["{2}", "b"]), "{3} { {x} {2}");
        assert_eq!(fill("end {", &[]), "end {");
        assert_eq!(
            fill("Saved to {1}.", &["C:\\a {1}\\b"]),
            "Saved to C:\\a {1}\\b."
        );
    }

    #[test]
    fn an_unknown_key_is_its_own_text() {
        let de = parse("de");
        assert_eq!(
            lookup(&de, "No such text, ever {1}"),
            "No such text, ever {1}"
        );
        assert!(!de.is_empty(), "the German table is embedded and parses");
    }

    #[test]
    fn every_table_translates_the_shell_texts_with_the_same_placeholders() {
        let keys = source_keys();
        assert!(!keys.is_empty(), "the sources hold no t(\"...\") calls");
        let ph = |s: &str| {
            let mut v: Vec<String> = s
                .match_indices('{')
                .filter_map(|(i, _)| {
                    let e = s[i..].find('}')?;
                    let inner = &s[i + 1..i + e];
                    (!inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit()))
                        .then(|| inner.to_string())
                })
                .collect();
            v.sort();
            v
        };
        for lang in &LANGUAGES[1..] {
            let table = parse(lang);
            for (key, file) in &keys {
                let Some(text) = table.get(key) else {
                    panic!("{lang}: no entry for {key:?} (used in {file})");
                };
                assert!(!text.trim().is_empty(), "{lang}: {key:?} is empty");
                assert_eq!(ph(text), ph(key), "{lang}: placeholders of {key:?}");
            }
        }
    }

    /// Every literal key of a `t("...")` or `tf("...", ...)` call in this crate's sources.
    fn source_keys() -> Vec<(String, String)> {
        let mut out = Vec::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.ends_with(".rs") || name == "i18n.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for key in keys_in(&text) {
                out.push((key, name.clone()));
            }
        }
        out
    }

    fn keys_in(text: &str) -> Vec<String> {
        let b = text.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let n = if b[i..].starts_with(b"tf(") {
                3
            } else if b[i..].starts_with(b"t(") {
                2
            } else {
                i += 1;
                continue;
            };
            let word_before =
                i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'.');
            let mut j = i + n;
            i += n;
            if word_before {
                continue;
            }
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j >= b.len() || b[j] != b'"' {
                continue;
            }
            let mut key = Vec::new();
            j += 1;
            while j < b.len() && b[j] != b'"' {
                if b[j] == b'\\' && j + 1 < b.len() {
                    j += 1;
                    key.push(match b[j] {
                        b'n' => b'\n',
                        b't' => b'\t',
                        other => other,
                    });
                } else {
                    key.push(b[j]);
                }
                j += 1;
            }
            out.push(String::from_utf8(key).unwrap());
        }
        out
    }

    #[test]
    fn the_key_scanner_reads_literals() {
        let src =
            "let a = t(\"One\"); x.set(\"no\"); tf(\n \"Two {1}\\\"q\", &[a]); format!(\"t(x)\");";
        assert_eq!(keys_in(src), vec!["One", "Two {1}\"q"]);
    }
}
