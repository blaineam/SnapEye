//! Scripture references from speech and from slide text: "turn to John chapter three verse
//! sixteen", "first Corinthians thirteen four through seven", "Psalm 23", "Romans 8:28-30".
//! Only references are parsed here; no scripture text is bundled anywhere.

use serde::{Deserialize, Serialize};

/// Canonical name, chapters in the book, spoken aliases (lower case). Numbered books list their
/// aliases without the number; a prefix (1, first, i ...) is parsed separately.
const BOOKS: [(&str, u32, &[&str]); 66] = [
    ("Genesis", 50, &["genesis", "gen"]),
    ("Exodus", 40, &["exodus", "exo", "ex"]),
    ("Leviticus", 27, &["leviticus", "lev"]),
    ("Numbers", 36, &["numbers", "num"]),
    ("Deuteronomy", 34, &["deuteronomy", "deut"]),
    ("Joshua", 24, &["joshua", "josh"]),
    ("Judges", 21, &["judges", "judg"]),
    ("Ruth", 4, &["ruth"]),
    ("1 Samuel", 31, &["samuel", "sam"]),
    ("2 Samuel", 24, &["samuel", "sam"]),
    ("1 Kings", 22, &["kings", "kgs"]),
    ("2 Kings", 25, &["kings", "kgs"]),
    ("1 Chronicles", 29, &["chronicles", "chron"]),
    ("2 Chronicles", 36, &["chronicles", "chron"]),
    ("Ezra", 10, &["ezra"]),
    ("Nehemiah", 13, &["nehemiah", "neh"]),
    ("Esther", 10, &["esther", "est"]),
    ("Job", 42, &["job"]),
    ("Psalms", 150, &["psalms", "psalm", "psa", "ps"]),
    ("Proverbs", 31, &["proverbs", "proverb", "prov"]),
    ("Ecclesiastes", 12, &["ecclesiastes", "eccl", "ecc"]),
    (
        "Song of Solomon",
        8,
        &[
            "song of solomon",
            "song of songs",
            "songs of solomon",
            "song",
        ],
    ),
    ("Isaiah", 66, &["isaiah", "isa"]),
    ("Jeremiah", 52, &["jeremiah", "jer"]),
    ("Lamentations", 5, &["lamentations", "lam"]),
    ("Ezekiel", 48, &["ezekiel", "ezek"]),
    ("Daniel", 12, &["daniel", "dan"]),
    ("Hosea", 14, &["hosea", "hos"]),
    ("Joel", 3, &["joel"]),
    ("Amos", 9, &["amos"]),
    ("Obadiah", 1, &["obadiah", "obad"]),
    ("Jonah", 4, &["jonah"]),
    ("Micah", 7, &["micah", "mic"]),
    ("Nahum", 3, &["nahum", "nah"]),
    ("Habakkuk", 3, &["habakkuk", "hab"]),
    ("Zephaniah", 3, &["zephaniah", "zeph"]),
    ("Haggai", 2, &["haggai", "hag"]),
    ("Zechariah", 14, &["zechariah", "zech"]),
    ("Malachi", 4, &["malachi", "mal"]),
    ("Matthew", 28, &["matthew", "matt", "mt"]),
    ("Mark", 16, &["mark", "mk"]),
    ("Luke", 24, &["luke", "lk"]),
    ("John", 21, &["john", "jn"]),
    ("Acts", 28, &["acts", "acts of the apostles"]),
    ("Romans", 16, &["romans", "rom"]),
    ("1 Corinthians", 16, &["corinthians", "cor"]),
    ("2 Corinthians", 13, &["corinthians", "cor"]),
    ("Galatians", 6, &["galatians", "gal"]),
    ("Ephesians", 6, &["ephesians", "eph"]),
    ("Philippians", 4, &["philippians", "phil"]),
    ("Colossians", 4, &["colossians", "col"]),
    ("1 Thessalonians", 5, &["thessalonians", "thess"]),
    ("2 Thessalonians", 3, &["thessalonians", "thess"]),
    ("1 Timothy", 6, &["timothy", "tim"]),
    ("2 Timothy", 4, &["timothy", "tim"]),
    ("Titus", 3, &["titus"]),
    ("Philemon", 1, &["philemon", "phlm"]),
    ("Hebrews", 13, &["hebrews", "heb"]),
    ("James", 5, &["james", "jas"]),
    ("1 Peter", 5, &["peter", "pet"]),
    ("2 Peter", 3, &["peter", "pet"]),
    ("1 John", 5, &["john", "jn"]),
    ("2 John", 1, &["john", "jn"]),
    ("3 John", 1, &["john", "jn"]),
    ("Jude", 1, &["jude"]),
    ("Revelation", 22, &["revelation", "revelations", "rev"]),
];

/// A book of the Bible, 1 (Genesis) to 66 (Revelation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Book(pub u8);

impl Book {
    pub fn name(self) -> &'static str {
        BOOKS[self.0 as usize - 1].0
    }
    pub fn chapters(self) -> u32 {
        BOOKS[self.0 as usize - 1].1
    }
    pub fn parse(name: &str) -> Option<Book> {
        let f = find_references(&format!("{name} 1"));
        f.first().and_then(|x| x.reference.book)
    }
}

/// A (possibly partial) reference. `book: None` means "the book we were already in".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Reference {
    pub book: Option<Book>,
    pub chapter: Option<u32>,
    pub verse: Option<u32>,
    pub verse_end: Option<u32>,
}

impl Reference {
    pub fn new(book: u8, chapter: u32, verse: u32, verse_end: Option<u32>) -> Self {
        Reference {
            book: Some(Book(book)),
            chapter: Some(chapter),
            verse: Some(verse),
            verse_end,
        }
    }
    pub fn is_complete(&self) -> bool {
        self.book.is_some() && self.chapter.is_some()
    }
    /// Fill the missing parts from where the speaker already was.
    pub fn resolve(&self, ctx: &Reference) -> Reference {
        let book = self.book.or(ctx.book);
        let chapter = if self.book.is_some() {
            self.chapter
        } else {
            self.chapter.or(ctx.chapter)
        };
        Reference {
            book,
            chapter,
            verse: self.verse,
            verse_end: self.verse_end,
        }
    }
    /// Does this reference (a slide's verse range) cover `other` (a spoken one)?
    pub fn covers(&self, other: &Reference) -> bool {
        if self.book != other.book || self.chapter != other.chapter {
            return false;
        }
        match (self.verse, other.verse) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(a), Some(v)) => {
                let end = self.verse_end.unwrap_or(a);
                let oend = other.verse_end.unwrap_or(v);
                v >= a && oend <= end
            }
        }
    }
    pub fn display(&self) -> String {
        let mut s = self.book.map(|b| b.name().to_string()).unwrap_or_default();
        if let Some(c) = self.chapter {
            s.push_str(&format!(" {c}"));
            if let Some(v) = self.verse {
                s.push_str(&format!(":{v}"));
                if let Some(e) = self.verse_end {
                    s.push_str(&format!("-{e}"));
                }
            }
        }
        s
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tk {
    W(String),
    N(u32),
    Colon,
    Dash,
}

fn lex(text: &str) -> Vec<Tk> {
    let mut out = vec![];
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<Tk>| {
        if cur.is_empty() {
            return;
        }
        if cur.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = cur.parse() {
                out.push(Tk::N(n));
            }
        } else if cur.eq_ignore_ascii_case("colon") {
            out.push(Tk::Colon);
        } else {
            out.push(Tk::W(cur.to_lowercase()));
        }
        cur.clear();
    };
    for c in text.chars() {
        match c {
            ':' => {
                flush(&mut cur, &mut out);
                out.push(Tk::Colon);
            }
            '-' | '–' | '—' => {
                flush(&mut cur, &mut out);
                out.push(Tk::Dash);
            }
            c if c.is_alphanumeric() => cur.push(c),
            _ => flush(&mut cur, &mut out),
        }
    }
    flush(&mut cur, &mut out);
    out
}

fn unit(w: &str) -> Option<u32> {
    Some(match w {
        "zero" => 0,
        "one" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        _ => return None,
    })
}
fn teen(w: &str) -> Option<u32> {
    Some(match w {
        "ten" => 10,
        "eleven" => 11,
        "twelve" => 12,
        "thirteen" => 13,
        "fourteen" => 14,
        "fifteen" => 15,
        "sixteen" => 16,
        "seventeen" => 17,
        "eighteen" => 18,
        "nineteen" => 19,
        _ => return None,
    })
}
fn tens(w: &str) -> Option<u32> {
    Some(match w {
        "twenty" => 20,
        "thirty" => 30,
        "forty" | "fourty" => 40,
        "fifty" => 50,
        "sixty" => 60,
        "seventy" => 70,
        "eighty" => 80,
        "ninety" => 90,
        _ => return None,
    })
}

/// A number starting at `i`: digits, or number words ("one hundred nineteen", "thirty two").
/// Returns the value and how many tokens it used.
fn number(t: &[Tk], i: usize) -> Option<(u32, usize)> {
    if let Some(Tk::N(n)) = t.get(i) {
        return Some((*n, 1));
    }
    let mut cur = 0u32;
    let mut used = 0usize;
    let mut any = false;
    let mut k = i;
    while let Some(Tk::W(w)) = t.get(k) {
        let w = w.as_str();
        if w == "hundred" && any && cur < 10 && cur > 0 {
            cur *= 100;
        } else if w == "oh"
            && any
            && (1..10).contains(&cur)
            && matches!(t.get(k + 1), Some(Tk::W(n)) if unit(n).is_some_and(|u| u > 0))
        {
            // "one oh five" = 105
            cur *= 100;
        } else if w == "and"
            && cur >= 100
            && cur.is_multiple_of(100)
            && matches!(t.get(k + 1), Some(Tk::W(n)) if unit(n).is_some() || teen(n).is_some() || tens(n).is_some())
        {
            k += 1;
            used += 1;
            continue;
        } else if w == "a" && !any && matches!(t.get(k + 1), Some(Tk::W(n)) if n == "hundred") {
            cur = 1;
        } else if let Some(x) = tens(w).filter(|_| cur.is_multiple_of(100)) {
            cur += x;
        } else if let Some(x) = teen(w).filter(|_| cur.is_multiple_of(100)) {
            cur += x;
        } else if let Some(x) = unit(w)
            .filter(|_| cur.is_multiple_of(10) && (cur.is_multiple_of(100) || cur % 100 >= 20))
        {
            if x == 0 && any {
                break;
            }
            cur += x;
        } else {
            break;
        }
        any = true;
        used += 1;
        k += 1;
    }
    any.then_some((cur, used))
}

fn is_word(t: &[Tk], i: usize, set: &[&str]) -> bool {
    matches!(t.get(i), Some(Tk::W(w)) if set.contains(&w.as_str()))
}

fn book_prefix(w: &str) -> Option<u8> {
    match w {
        "1" | "first" | "one" | "1st" => Some(1),
        "2" | "second" | "two" | "2nd" => Some(2),
        "3" | "third" | "three" | "3rd" => Some(3),
        _ => None,
    }
}

/// A book name at `i` (with an optional number before it). Returns the book and tokens used.
fn book_at(t: &[Tk], i: usize) -> Option<(Book, usize)> {
    let mut prefix = None;
    let mut j = i;
    match t.get(i) {
        Some(Tk::N(n)) if (1..=3).contains(n) => {
            prefix = Some(*n as u8);
            j += 1;
        }
        Some(Tk::W(w)) => {
            if let Some(p) = book_prefix(w) {
                // "one john" / "first john": only a prefix if a book follows
                if book_names_at(t, i + 1).is_some() {
                    prefix = Some(p);
                    j += 1;
                }
            }
        }
        _ => {}
    }
    let (idxs, used) = book_names_at(t, j)?;
    let want = prefix;
    let pick = idxs.iter().copied().find(|&bi| {
        let name = BOOKS[bi].0;
        let numbered = name.as_bytes()[0].is_ascii_digit();
        match want {
            Some(p) => numbered && name.as_bytes()[0] - b'0' == p,
            None => !numbered,
        }
    })?;
    Some((Book(pick as u8 + 1), (j - i) + used))
}

/// Books whose alias matches the words at `i` (longest alias wins). Returns indexes and length.
fn book_names_at(t: &[Tk], i: usize) -> Option<(Vec<usize>, usize)> {
    let mut best: Option<(Vec<usize>, usize)> = None;
    for (bi, (_, _, aliases)) in BOOKS.iter().enumerate() {
        for a in aliases.iter() {
            let parts: Vec<&str> = a.split(' ').collect();
            let ok = parts
                .iter()
                .enumerate()
                .all(|(k, p)| matches!(t.get(i + k), Some(Tk::W(w)) if w == p));
            if ok {
                match &mut best {
                    Some((v, l)) if *l == parts.len() => v.push(bi),
                    Some((_, l)) if *l > parts.len() => {}
                    _ => best = Some((vec![bi], parts.len())),
                }
            }
        }
    }
    best
}

/// A reference found in text, with where it sat and whether it was introduced as one
/// ("turn to", "open your Bibles to", "reading from").
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub reference: Reference,
    pub start: usize,
    pub end: usize,
    pub lead_in: bool,
}

/// "... through seven" / "- 7" / "and 5" after verse `v`: the end of the range and the next token.
fn range_end(t: &[Tk], i: usize, v: u32) -> (Option<u32>, usize) {
    if matches!(t.get(i), Some(Tk::Dash))
        || is_word(t, i, &["through", "thru", "to", "until", "and"])
    {
        let mut k = i + 1;
        if is_word(t, k, &["verse", "verses"]) {
            k += 1;
        }
        if let Some((e, u)) = number(t, k) {
            if e > v {
                return (Some(e), k + u);
            }
        }
    }
    (None, i)
}

/// Parse the numbers after a book (or after "chapter"/"verse" words with no book).
fn numbers_after(t: &[Tk], mut i: usize, book: Option<Book>) -> Option<(Reference, usize)> {
    let mut verse = None;
    let mut verse_end = None;
    let mut saw_verse_word = false;
    if is_word(t, i, &["chapter", "chapters"]) {
        i += 1;
    }
    if book.is_some_and(|b| b.chapters() == 1) && is_word(t, i, &["verse", "verses"]) {
        // "Jude verse twenty four"
        let (v, u) = number(t, i + 1)?;
        let (verse_end, next) = range_end(t, i + 1 + u, v);
        return Some((
            Reference {
                book,
                chapter: Some(1),
                verse: Some(v),
                verse_end,
            },
            next,
        ));
    }
    let (c, u) = number(t, i)?;
    i += u;
    let mut chapter = Some(c);
    if matches!(t.get(i), Some(Tk::Colon)) || is_word(t, i, &["verse", "verses", "versus", "vs"]) {
        saw_verse_word = matches!(t.get(i), Some(Tk::W(_)));
        i += 1;
        if let Some((v, u)) = number(t, i) {
            verse = Some(v);
            i += u;
        }
    } else if let Some((v, u)) = number(t, i) {
        // "John three sixteen"
        verse = Some(v);
        i += u;
    }
    if let Some(v) = verse {
        let (e, next) = range_end(t, i, v);
        verse_end = e;
        i = next;
    }
    if let Some(b) = book {
        // single-chapter books are cited by verse only
        if b.chapters() == 1 && verse.is_none() {
            verse = chapter.take();
            if let Some(v) = verse.or(chapter) {
                let (e, next) = range_end(t, i, v);
                verse_end = e;
                i = next;
            }
            chapter = Some(1);
        } else if b.0 == 19 && chapter == Some(1) && !saw_verse_word {
            // "Psalm one nineteen": Psalm 119
            if let Some(v) = verse.filter(|v| (10..=50).contains(v)) {
                chapter = Some(100 + v);
                verse = None;
                verse_end = None;
            }
        }
        if chapter.is_some_and(|c| c == 0 || c > b.chapters()) {
            return None;
        }
    }
    Some((
        Reference {
            book,
            chapter,
            verse,
            verse_end,
        },
        i,
    ))
}

/// Every scripture reference in `text` (spoken or written). Books must be followed by numbers;
/// bare "chapter 3 verse 16" or "verse 16" give partial references with `book: None`.
pub fn find_references(text: &str) -> Vec<Found> {
    let t = lex(text);
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if let Some((book, used)) = book_at(&t, i) {
            if let Some((r, end)) = numbers_after(&t, i + used, Some(book)) {
                let lead_in = i >= 1 && lead_in_at(&t, i);
                out.push(Found {
                    reference: r,
                    start: i,
                    end,
                    lead_in,
                });
                i = end;
                continue;
            }
        } else if is_word(&t, i, &["chapter"]) {
            if let Some((r, end)) = numbers_after(&t, i, None) {
                out.push(Found {
                    reference: r,
                    start: i,
                    end,
                    lead_in: false,
                });
                i = end;
                continue;
            }
        } else if is_word(&t, i, &["verse", "verses"]) {
            if let Some((v, u)) = number(&t, i + 1) {
                let mut end = i + 1 + u;
                let mut verse_end = None;
                if is_word(&t, end, &["through", "thru", "to", "and"])
                    || matches!(t.get(end), Some(Tk::Dash))
                {
                    if let Some((e, u2)) = number(&t, end + 1) {
                        if e > v {
                            verse_end = Some(e);
                            end += 1 + u2;
                        }
                    }
                }
                out.push(Found {
                    reference: Reference {
                        book: None,
                        chapter: None,
                        verse: Some(v),
                        verse_end,
                    },
                    start: i,
                    end,
                    lead_in: false,
                });
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn lead_in_at(t: &[Tk], i: usize) -> bool {
    let back = |k: usize| matches!(i.checked_sub(k).and_then(|x| t.get(x)), Some(Tk::W(w)) if matches!(w.as_str(), "to" | "in" | "at" | "from" | "of" | "read" | "reading" | "open" | "turn" | "with"));
    back(1)
}
