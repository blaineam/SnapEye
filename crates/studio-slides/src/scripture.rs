//! Scripture: built-in public-domain translations, reference parsing and lookup, and a clean way
//! for the user to add a licensed translation they own.
//!
//! Built in (all public domain, from eBible.org, canonical 66 books): World English Bible (WEB),
//! King James Version (KJV, 1769 text), American Standard Version (ASV, 1901). Notes: the KJV is
//! public domain everywhere except that the Crown holds letters patent in the United Kingdom;
//! "World English Bible" is a trademark of eBible.org (the text may be freely used, but a changed
//! text may not be called WEB).
//!
//! A user adds a translation from a plain text file with one verse per line,
//! `BOOK chapter:verse text` (the eBible "vpl" layout), via [`Translation::from_vpl`]. SnapEye
//! ships none of the licensed translations and keeps what the user adds only in their project.

use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

use crate::model::*;

const BIBLES_ZIP: &[u8] = include_bytes!("../assets/bibles.zip");

/// eBible's three-letter book codes in canonical order, with the English name and the
/// abbreviations accepted when typing a reference.
const BOOKS: &[(&str, &str, &[&str])] = &[
    ("GEN", "Genesis", &["gen", "ge", "gn"]),
    ("EXO", "Exodus", &["exo", "ex", "exod"]),
    ("LEV", "Leviticus", &["lev", "le", "lv"]),
    ("NUM", "Numbers", &["num", "nu", "nm", "nb"]),
    ("DEU", "Deuteronomy", &["deu", "dt", "deut"]),
    ("JOS", "Joshua", &["jos", "josh", "jsh"]),
    ("JDG", "Judges", &["jdg", "judg", "jg"]),
    ("RUT", "Ruth", &["rut", "ru", "rth"]),
    ("1SA", "1 Samuel", &["1sa", "1sam", "1sm", "1s"]),
    ("2SA", "2 Samuel", &["2sa", "2sam", "2sm", "2s"]),
    ("1KI", "1 Kings", &["1ki", "1kgs", "1k"]),
    ("2KI", "2 Kings", &["2ki", "2kgs", "2k"]),
    ("1CH", "1 Chronicles", &["1ch", "1chr", "1chron"]),
    ("2CH", "2 Chronicles", &["2ch", "2chr", "2chron"]),
    ("EZR", "Ezra", &["ezr"]),
    ("NEH", "Nehemiah", &["neh", "ne"]),
    ("EST", "Esther", &["est", "esth"]),
    ("JOB", "Job", &["job", "jb"]),
    ("PSA", "Psalms", &["psa", "ps", "psalm", "pss", "psm"]),
    ("PRO", "Proverbs", &["pro", "prov", "pr", "prv"]),
    ("ECC", "Ecclesiastes", &["ecc", "eccl", "eccles", "ec"]),
    (
        "SOL",
        "Song of Solomon",
        &["sol", "song", "sos", "songofsongs", "songofsolomon", "sg"],
    ),
    ("ISA", "Isaiah", &["isa", "is"]),
    ("JER", "Jeremiah", &["jer", "je"]),
    ("LAM", "Lamentations", &["lam", "la"]),
    ("EZE", "Ezekiel", &["eze", "ezek", "ezk"]),
    ("DAN", "Daniel", &["dan", "dn", "da"]),
    ("HOS", "Hosea", &["hos", "ho"]),
    ("JOE", "Joel", &["joe", "jl"]),
    ("AMO", "Amos", &["amo", "am"]),
    ("OBA", "Obadiah", &["oba", "ob", "obad"]),
    ("JON", "Jonah", &["jon", "jnh"]),
    ("MIC", "Micah", &["mic", "mi"]),
    ("NAH", "Nahum", &["nah", "na"]),
    ("HAB", "Habakkuk", &["hab", "hb"]),
    ("ZEP", "Zephaniah", &["zep", "zeph", "zp"]),
    ("HAG", "Haggai", &["hag", "hg"]),
    ("ZEC", "Zechariah", &["zec", "zech", "zc"]),
    ("MAL", "Malachi", &["mal", "ml"]),
    ("MAT", "Matthew", &["mat", "matt", "mt"]),
    ("MAR", "Mark", &["mar", "mk", "mrk"]),
    ("LUK", "Luke", &["luk", "lk"]),
    ("JOH", "John", &["joh", "jn", "jhn"]),
    ("ACT", "Acts", &["act", "ac"]),
    ("ROM", "Romans", &["rom", "ro", "rm"]),
    ("1CO", "1 Corinthians", &["1co", "1cor"]),
    ("2CO", "2 Corinthians", &["2co", "2cor"]),
    ("GAL", "Galatians", &["gal", "ga"]),
    ("EPH", "Ephesians", &["eph", "ep"]),
    ("PHI", "Philippians", &["phi", "phil", "php", "pp"]),
    ("COL", "Colossians", &["col"]),
    ("1TH", "1 Thessalonians", &["1th", "1thess", "1thes"]),
    ("2TH", "2 Thessalonians", &["2th", "2thess", "2thes"]),
    ("1TI", "1 Timothy", &["1ti", "1tim", "1tm"]),
    ("2TI", "2 Timothy", &["2ti", "2tim", "2tm"]),
    ("TIT", "Titus", &["tit", "ti"]),
    ("PHM", "Philemon", &["phm", "philem", "phlm"]),
    ("HEB", "Hebrews", &["heb"]),
    ("JAM", "James", &["jam", "jas", "jm"]),
    ("1PE", "1 Peter", &["1pe", "1pet", "1pt", "1p"]),
    ("2PE", "2 Peter", &["2pe", "2pet", "2pt", "2p"]),
    ("1JO", "1 John", &["1jo", "1jn", "1jhn", "1j"]),
    ("2JO", "2 John", &["2jo", "2jn", "2jhn", "2j"]),
    ("3JO", "3 John", &["3jo", "3jn", "3jhn", "3j"]),
    ("JUD", "Jude", &["jud", "jude"]),
    ("REV", "Revelation", &["rev", "re", "rv", "revelations"]),
];

pub fn book_name(code: &str) -> Option<&'static str> {
    BOOKS.iter().find(|b| b.0 == code).map(|b| b.1)
}

/// A book code from what a person typed: "1 cor", "Jn", "song of solomon".
pub fn book_code(input: &str) -> Option<&'static str> {
    let key: String = input
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    BOOKS
        .iter()
        .find(|b| {
            b.0.to_lowercase() == key
                || b.1
                    .to_lowercase()
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
                    == key
                || b.2.contains(&key.as_str())
        })
        .map(|b| b.0)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub book: &'static str,
    pub chapter: u32,
    /// Inclusive verse ranges; empty means the whole chapter.
    pub ranges: Vec<(u32, u32)>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum RefError {
    #[error("I do not know the book \"{0}\"")]
    UnknownBook(String),
    #[error("that is not a chapter and verse: \"{0}\"")]
    Malformed(String),
}

/// Parse "John 3:16", "1 Cor 13", "Gen 1:1-3,5", "Ps 23:1–6".
pub fn parse_reference(s: &str) -> Result<Reference, RefError> {
    let s = s.trim();
    let split = s
        .rfind(|c: char| c.is_alphabetic() || c == '.')
        .map(|i| i + 1)
        .ok_or_else(|| RefError::Malformed(s.into()))?;
    let (book_part, rest) = s.split_at(split);
    let book = book_code(book_part.trim_end_matches('.'))
        .ok_or_else(|| RefError::UnknownBook(book_part.trim().into()))?;
    let rest = rest.trim();
    let (ch, verses) = match rest.split_once(':') {
        Some((c, v)) => (c, Some(v)),
        None => (rest, None),
    };
    let chapter: u32 = ch
        .trim()
        .parse()
        .map_err(|_| RefError::Malformed(s.into()))?;
    let mut ranges = Vec::new();
    if let Some(v) = verses {
        for part in v.split(',') {
            let part = part.trim().replace('\u{2013}', "-");
            let (a, b) = match part.split_once('-') {
                Some((a, b)) => (a.trim(), b.trim()),
                None => (part.as_str(), part.as_str()),
            };
            let (a, b): (u32, u32) = (
                a.parse().map_err(|_| RefError::Malformed(s.into()))?,
                b.parse().map_err(|_| RefError::Malformed(s.into()))?,
            );
            if b < a {
                return Err(RefError::Malformed(s.into()));
            }
            ranges.push((a, b));
        }
    }
    Ok(Reference {
        book,
        chapter,
        ranges,
    })
}

#[derive(Clone, Debug)]
pub struct Translation {
    pub id: String,
    pub name: String,
    /// Licence or rights statement shown in the UI.
    pub rights: String,
    pub builtin: bool,
    verses: Vec<Verse>,
    index: HashMap<(String, u32), Vec<usize>>,
}

#[derive(Debug, Clone, thiserror::Error, PartialEq)]
pub enum ImportError {
    #[error("line {line}: expected \"BOOK chapter:verse text\"")]
    BadLine { line: usize },
    #[error("line {line}: unknown book code \"{code}\" (use the eBible three-letter codes such as GEN, JOH, 1CO)")]
    UnknownBook { line: usize, code: String },
    #[error("the file has no verses")]
    Empty,
}

impl Translation {
    /// Parse the one-verse-per-line layout `GEN 1:1 In the beginning...`. Used for the built-in
    /// translations and for the user's own licensed ones.
    pub fn from_vpl(
        id: &str,
        name: &str,
        rights: &str,
        text: &str,
        builtin: bool,
    ) -> Result<Translation, ImportError> {
        let mut verses = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim_end();
            if line.trim().is_empty() {
                continue;
            }
            let bad = ImportError::BadLine { line: i + 1 };
            let (code, rest) = line.split_once(' ').ok_or_else(|| bad.clone())?;
            let (cv, body) = rest.split_once(' ').unwrap_or((rest, ""));
            let (c, v) = cv.split_once(':').ok_or_else(|| bad.clone())?;
            let (chapter, verse) = (
                c.parse().map_err(|_| bad.clone())?,
                v.parse().map_err(|_| bad.clone())?,
            );
            if book_name(code).is_none() {
                return Err(ImportError::UnknownBook {
                    line: i + 1,
                    code: code.into(),
                });
            }
            // The KJV file carries paragraph marks and bracketed (italic) words; a lyric screen wants neither.
            let body = if builtin {
                body.replace(['\u{b6}', '[', ']'], "")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                body.trim().to_owned()
            };
            verses.push(Verse {
                book: code.into(),
                chapter,
                verse,
                text: body,
            });
        }
        if verses.is_empty() {
            return Err(ImportError::Empty);
        }
        let mut index: HashMap<(String, u32), Vec<usize>> = HashMap::new();
        for (i, v) in verses.iter().enumerate() {
            index
                .entry((v.book.clone(), v.chapter))
                .or_default()
                .push(i);
        }
        Ok(Translation {
            id: id.into(),
            name: name.into(),
            rights: rights.into(),
            builtin,
            verses,
            index,
        })
    }

    pub fn verse_count(&self) -> usize {
        self.verses.len()
    }

    pub fn lookup(&self, r: &Reference) -> Vec<&Verse> {
        let Some(ix) = self.index.get(&(r.book.to_owned(), r.chapter)) else {
            return vec![];
        };
        ix.iter()
            .map(|&i| &self.verses[i])
            .filter(|v| {
                r.ranges.is_empty() || r.ranges.iter().any(|&(a, b)| v.verse >= a && v.verse <= b)
            })
            .collect()
    }

    /// "John 3:16-18" style label for the verses.
    pub fn label(r: &Reference) -> String {
        let name = book_name(r.book).unwrap_or(r.book);
        if r.ranges.is_empty() {
            return format!("{name} {}", r.chapter);
        }
        let parts: Vec<String> = r
            .ranges
            .iter()
            .map(|&(a, b)| {
                if a == b {
                    a.to_string()
                } else {
                    format!("{a}-{b}")
                }
            })
            .collect();
        format!("{name} {}:{}", r.chapter, parts.join(","))
    }

    /// Slides of up to `verses_per_slide` verses, each with a reference line and translation id.
    pub fn to_slides(&self, r: &Reference, look: &Look, verses_per_slide: usize) -> Vec<Slide> {
        let verses = self.lookup(r);
        let m = look.safe_margin;
        let mut out = Vec::new();
        for (i, chunk) in verses.chunks(verses_per_slide.max(1)).enumerate() {
            let text = chunk
                .iter()
                .map(|v| format!("{} {}", v.verse, v.text))
                .collect::<Vec<_>>()
                .join(" ");
            let first = chunk.first().map(|v| v.verse).unwrap_or(0);
            let last = chunk.last().map(|v| v.verse).unwrap_or(0);
            let label = Self::label(&Reference {
                book: r.book,
                chapter: r.chapter,
                ranges: vec![(first, last)],
            });
            let mut body = TextBox::new(
                Rect::new(m, m, 1.0 - 2.0 * m, 1.0 - 2.0 * m - 0.14),
                vec![Paragraph {
                    runs: vec![{
                        let mut run = Run::new(text)
                            .sized(0.06 * look.font_scale)
                            .colored(look.text_color);
                        run.bold = look.bold;
                        run
                    }],
                    ..Default::default()
                }],
            );
            body.autofit = AutoFit::Fill;
            body.outline = look.outline;
            body.shadow = look.shadow;
            let mut reference = TextBox::new(
                Rect::new(m, 1.0 - m - 0.12, 1.0 - 2.0 * m, 0.12),
                vec![Paragraph {
                    runs: vec![Run::new(format!("{label} ({})", self.id.to_uppercase()))
                        .sized(0.05)
                        .colored(look.text_color)],
                    ..Default::default()
                }],
            );
            reference.valign = VAlign::Bottom;
            reference.shadow = look.shadow;
            let mut s = Slide::new(format!("{}-{}-{}", self.id, label.replace(' ', "-"), i));
            s.label = label.clone();
            s.group = "Scripture".into();
            s.background = look.background.clone();
            s.elements = vec![Element::Text(body), Element::Text(reference)];
            out.push(s);
        }
        out
    }
}

fn builtin_meta(id: &str) -> (&'static str, &'static str) {
    match id {
        "web" => ("World English Bible", "Public domain. \"World English Bible\" is a trademark of eBible.org; do not call a changed text WEB."),
        "kjv" => ("King James Version (1769)", "Public domain. In the United Kingdom the Crown holds letters patent over printing."),
        _ => ("American Standard Version (1901)", "Public domain."),
    }
}

/// The translations that ship with SnapEye.
pub fn builtin() -> &'static [Translation] {
    static T: OnceLock<Vec<Translation>> = OnceLock::new();
    T.get_or_init(|| {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(BIBLES_ZIP)).expect("bundled bibles");
        ["web", "kjv", "asv"]
            .iter()
            .map(|id| {
                let mut text = String::new();
                z.by_name(&format!("{id}.txt"))
                    .expect("bundled translation")
                    .read_to_string(&mut text)
                    .expect("utf8");
                let (name, rights) = builtin_meta(id);
                Translation::from_vpl(id, name, rights, &text, true)
                    .expect("bundled translation parses")
            })
            .collect()
    })
}

pub fn find_builtin(id: &str) -> Option<&'static Translation> {
    builtin().iter().find(|t| t.id == id)
}
