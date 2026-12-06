//! A font the platform already has, for the letters the bundled fonts lack (Chinese, Japanese,
//! Korean and whatever else it covers). Titles and slides share it, so both fall back the same way:
//! their own font, then the bundled Noto Sans, then this. Also where lines may break in text that
//! is written without spaces.
//!
//! macOS and iOS ask CoreText; elsewhere a font file at a known place is read, one at a time and
//! only when a letter needs it (a CJK collection is tens of megabytes). On a machine with no such
//! font the letter stays undrawn, and [`lacks_cjk`] lets the app say so.

use fontdue::{Font, LineMetrics, Metrics};

#[cfg(target_vendor = "apple")]
mod coretext;
// Compiled for tests on Apple too, so its search is checked wherever the suite runs.
#[cfg(any(not(target_vendor = "apple"), test))]
#[cfg_attr(target_vendor = "apple", allow(dead_code))]
mod files;

/// A font that can draw a letter: one read by `fontdue`, or one the system draws for us.
#[derive(Clone, Copy)]
pub enum Face {
    File(&'static Font),
    #[cfg(target_vendor = "apple")]
    System(&'static coretext::CtFont),
}

impl From<&'static Font> for Face {
    fn from(f: &'static Font) -> Self {
        Face::File(f)
    }
}

impl Face {
    pub fn lookup_glyph_index(self, ch: char) -> u16 {
        match self {
            Face::File(f) => f.lookup_glyph_index(ch),
            #[cfg(target_vendor = "apple")]
            Face::System(f) => f.glyph(ch),
        }
    }

    pub fn metrics(self, ch: char, px: f32) -> Metrics {
        match self {
            Face::File(f) => f.metrics(ch, px),
            #[cfg(target_vendor = "apple")]
            Face::System(f) => f.metrics(ch, px),
        }
    }

    /// Coverage, one byte a pixel, top row first.
    pub fn rasterize(self, ch: char, px: f32) -> (Metrics, Vec<u8>) {
        match self {
            Face::File(f) => f.rasterize(ch, px),
            #[cfg(target_vendor = "apple")]
            Face::System(f) => f.rasterize(ch, px),
        }
    }

    pub fn horizontal_line_metrics(self, px: f32) -> Option<LineMetrics> {
        match self {
            Face::File(f) => f.horizontal_line_metrics(px),
            #[cfg(target_vendor = "apple")]
            Face::System(f) => Some(f.line_metrics(px)),
        }
    }

    /// Kerning between two letters of the same face (system faces are used for scripts that do not
    /// kern).
    pub fn horizontal_kern(self, a: char, b: char, px: f32) -> Option<f32> {
        match self {
            Face::File(f) => f.horizontal_kern(a, b, px),
            #[cfg(target_vendor = "apple")]
            Face::System(_) => None,
        }
    }

    pub fn same(self, other: Face) -> bool {
        match (self, other) {
            (Face::File(a), Face::File(b)) => std::ptr::eq(a, b),
            #[cfg(target_vendor = "apple")]
            (Face::System(a), Face::System(b)) => std::ptr::eq(a, b),
            #[cfg(target_vendor = "apple")]
            _ => false,
        }
    }
}

/// A platform font that draws `ch`, if there is one.
pub fn glyph_font(ch: char) -> Option<Face> {
    // Control characters and spaces never justify looking for a font.
    if ch.is_control() || ch.is_whitespace() {
        return None;
    }
    #[cfg(target_vendor = "apple")]
    return coretext::font_for(ch).map(Face::System);
    #[cfg(not(target_vendor = "apple"))]
    return files::font_for(ch).map(Face::File);
}

/// Chinese, Japanese or Korean writing.
fn is_cjk(ch: char) -> bool {
    matches!(u32::from(ch),
        0x1100..=0x11FF | 0x3040..=0x30FF | 0x3130..=0x318F | 0x31F0..=0x31FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF
        | 0xFF66..=0xFF9F | 0x20000..=0x3FFFF)
}

/// Does `text` hold Chinese, Japanese or Korean letters that no font on this machine draws?
pub fn lacks_cjk(text: &str) -> bool {
    text.chars().any(|c| is_cjk(c) && glyph_font(c).is_none())
}

/// Chinese characters, Japanese kana and full-width forms: lines break between them without a space.
/// (Korean is written with spaces and wraps at them.)
fn wide(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        | 0xFF00..=0xFF60 | 0x20000..=0x3FFFF)
}

/// May a line end between `a` and `b`, with no space there? Closing marks never start a line,
/// opening ones never end one.
pub fn may_break(a: char, b: char) -> bool {
    const NEVER_FIRST: &str =
        "、。，．・：；？！）〕］｝〉》」』】ー々ぁぃぅぇぉっゃゅょァィゥェォッャュョ,.:;?!)]}”’%";
    const NEVER_LAST: &str = "（〔［｛〈《「『【([{“‘";
    (wide(a) || wide(b)) && !NEVER_FIRST.contains(b) && !NEVER_LAST.contains(a)
}

/// A word with no spaces in it, cut where a line may break.
pub fn segments(word: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut from, mut prev) = (0, None);
    for (i, ch) in word.char_indices() {
        if prev.is_some_and(|p| may_break(p, ch)) {
            out.push(&word[from..i]);
            from = i;
        }
        prev = Some(ch);
    }
    if from < word.len() {
        out.push(&word[from..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(ch: char) -> Option<(Metrics, Vec<u8>)> {
        glyph_font(ch).map(|f| f.rasterize(ch, 40.0))
    }

    #[test]
    fn chinese_japanese_and_korean_letters_have_ink_and_their_own_shapes() {
        for ch in ['中', '欢', 'あ', '한', '니', '，'] {
            let Some((m, bmp)) = picture(ch) else {
                // Every Mac, iPhone and Windows machine has these; a bare Linux box may not.
                if cfg!(any(target_vendor = "apple", windows)) {
                    panic!("no system font drew {ch}");
                }
                eprintln!("skipped: no platform font has {ch}");
                continue;
            };
            assert!(
                bmp.iter().filter(|v| **v > 128).count() > 10,
                "{ch} is blank"
            );
            assert!(m.advance_width > 10.0 && m.height < 80, "{ch}: {m:?}");
        }
        // A Korean syllable once came out as an unrelated Chinese character on macOS.
        if let (Some((_, a)), Some((_, b))) = (picture('니'), picture('踩')) {
            assert_ne!(a, b);
        }
        assert!(glyph_font(' ').is_none());
        assert!(glyph_font('\u{10FFFD}').is_none(), "no placeholder boxes");
    }

    #[test]
    fn unspaced_text_is_cut_between_letters_but_not_before_closing_marks() {
        assert_eq!(segments("本日は。"), ["本", "日", "は。"]);
        assert_eq!(segments("「はい」"), ["「は", "い」"]);
        assert_eq!(segments("hello,world"), ["hello,world"]);
        assert_eq!(segments("환영합니다"), ["환영합니다"]);
    }

    /// CI sets `SNAPEYE_REQUIRE_CJK` where it installs the font, so the CJK tests cannot all skip.
    #[test]
    fn the_font_is_there_where_it_was_installed() {
        if std::env::var_os("SNAPEYE_REQUIRE_CJK").is_some() {
            assert!(
                !lacks_cjk("中あ한欢"),
                "no font draws Chinese, Japanese and Korean"
            );
        }
    }

    #[test]
    fn only_cjk_letters_can_be_reported_missing() {
        assert!(!lacks_cjk("Plain words, Ünïcode and ™"));
        assert_eq!(lacks_cjk("中"), glyph_font('中').is_none());
    }
}
