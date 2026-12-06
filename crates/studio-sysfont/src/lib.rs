//! A font the platform already has, for the letters the bundled fonts lack (Chinese, Japanese,
//! Korean and whatever else it covers). Titles and slides share it, so both fall back the same way:
//! their own font, then the bundled Noto Sans, then this.
//!
//! Fonts are read one at a time, only when a letter needs them (a CJK collection is tens of
//! megabytes). On a machine with no such font the letter stays undrawn.

use std::sync::OnceLock;

use fontdue::{Font, FontSettings};
use ttf_parser::Face;

/// Where each platform keeps its wide-coverage fonts, in the order they are tried.
const PATHS: &[&str] = &[
    // macOS: Chinese and Japanese, then Korean, then everything
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
    "/System/Library/Fonts/AppleSDGothicNeo.ttc",
    "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
    // Windows
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\YuGothR.ttc",
    "C:\\Windows\\Fonts\\malgun.ttf",
    "C:\\Windows\\Fonts\\arialuni.ttf",
    // iOS
    "/System/Library/Fonts/Core/PingFang.ttc",
    "/System/Library/Fonts/LanguageSupport/PingFang.ttc",
    "/System/Library/Fonts/Core/AppleSDGothicNeo.ttc",
    "/System/Library/Fonts/CoreAddition/AppleSDGothicNeo.ttc",
    // Android
    "/system/fonts/NotoSansCJK-Regular.ttc",
    "/system/fonts/DroidSansFallback.ttf",
    // Linux
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
];

struct System {
    font: Font,
    /// The same file read for its Unicode table alone (see [`System::draws`]).
    face: Face<'static>,
}

impl System {
    /// Does this font really draw `ch`? The rasterizer reads every character table in a file,
    /// including old national encodings whose numbers collide with Unicode (a Chinese font then
    /// "has" a Korean syllable and draws an unrelated character), so its answer must agree with the
    /// Unicode table.
    fn draws(&self, ch: char) -> bool {
        self.face
            .glyph_index(ch)
            .is_some_and(|g| g.0 != 0 && g.0 == self.font.lookup_glyph_index(ch))
    }
}

static LOADED: [OnceLock<Option<System>>; PATHS.len()] = [const { OnceLock::new() }; PATHS.len()];

fn load(path: &str) -> Option<System> {
    // Kept for the life of the process, like the font made from it; once per file.
    let bytes: &'static [u8] = Box::leak(std::fs::read(path).ok()?.into_boxed_slice());
    let face = Face::parse(bytes, 0).ok()?;
    let font = Font::from_bytes(bytes, FontSettings::default()).ok()?;
    Some(System { font, face })
}

/// A platform font that draws `ch`, if there is one.
pub fn glyph_font(ch: char) -> Option<&'static Font> {
    // Control characters and spaces never justify reading a large font file.
    if ch.is_control() || ch.is_whitespace() {
        return None;
    }
    PATHS
        .iter()
        .zip(LOADED.iter())
        .filter_map(|(path, slot)| slot.get_or_init(|| load(path)).as_ref())
        .find(|s| s.draws(ch))
        .map(|s| &s.font)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_returns_really_has_the_letter() {
        for ch in ['中', 'あ', '한'] {
            match glyph_font(ch) {
                Some(f) => assert_ne!(f.lookup_glyph_index(ch), 0),
                None => eprintln!("no platform font has {ch}"),
            }
        }
        assert!(glyph_font(' ').is_none());
    }

    #[test]
    fn a_korean_syllable_is_never_drawn_as_a_chinese_character() {
        // U+B2C8 and U+8E29 once came out as the same picture on macOS.
        if let Some(f) = glyph_font('니') {
            assert_ne!(f.lookup_glyph_index('니'), f.lookup_glyph_index('踩'));
        }
    }
}
