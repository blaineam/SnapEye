//! Windows, Linux and Android: the wide-coverage font files at their usual places.

use std::sync::OnceLock;

use fontdue::{Font, FontSettings};
use ttf_parser::Face;

/// Where each platform keeps its wide-coverage fonts, in the order they are tried.
const PATHS: &[&str] = &[
    // Windows
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\YuGothR.ttc",
    "C:\\Windows\\Fonts\\malgun.ttf",
    "C:\\Windows\\Fonts\\arialuni.ttf",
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

/// A font file here that draws `ch`.
pub fn font_for(ch: char) -> Option<&'static Font> {
    PATHS
        .iter()
        .zip(LOADED.iter())
        .filter_map(|(path, slot)| slot.get_or_init(|| load(path)).as_ref())
        .find(|s| s.draws(ch))
        .map(|s| &s.font)
}
