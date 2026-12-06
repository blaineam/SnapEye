//! The fonts bundled for titles (see `assets/fonts/README.md` for sources and licences). A title
//! names a family (`font-family: Oswald`); the HTML renderer asks here before it falls back to Noto
//! Sans. Each family is a stack of WOFF subsets (Latin, Latin Extended, Cyrillic where the family
//! has one), turned into fonts the first time the family is used; a letter missing from the first
//! subset comes from the next, then from the bundled Noto Sans, then from a system font
//! ([`system_glyph_font`], for CJK and anything else the platform has).

use std::collections::HashMap;
use std::sync::OnceLock;

use fontdue::{Font, FontSettings};

macro_rules! face {
    ($($f:tt)*) => {
        include_bytes!(concat!("../assets/fonts/", $($f)*, ".woff")) as &[u8]
    };
}

/// One bundled family: the name a title writes, the regular files and the bold files (if any), each
/// a stack of subsets in the order they are tried.
pub type Family = (
    &'static str,
    &'static [&'static [u8]],
    Option<&'static [&'static [u8]]>,
);

macro_rules! family {
    ($name:literal, $slug:literal, regular: [$($r:literal),*], bold: [$($b:literal),*]) => {
        ($name, &[$(face!(concat!($slug, $r))),*] as &[&[u8]],
         Some(&[$(face!(concat!($slug, $b))),*] as &[&[u8]]))
    };
    ($name:literal, $slug:literal, regular: [$($r:literal),*]) => {
        ($name, &[$(face!(concat!($slug, $r))),*] as &[&[u8]], None)
    };
}

pub const FILES: [Family; 8] = [
    family!("Inter", "inter",
        regular: ["-400", "-latin-ext-400", "-cyrillic-400"],
        bold: ["-700", "-latin-ext-700", "-cyrillic-700"]),
    family!("Montserrat", "montserrat",
        regular: ["-400", "-latin-ext-400", "-cyrillic-400"],
        bold: ["-700", "-latin-ext-700", "-cyrillic-700"]),
    family!("Oswald", "oswald",
        regular: ["-400", "-latin-ext-400", "-cyrillic-400"],
        bold: ["-700", "-latin-ext-700", "-cyrillic-700"]),
    family!("Bebas Neue", "bebas-neue", regular: ["-400", "-latin-ext-400"]),
    family!("Playfair Display", "playfair-display",
        regular: ["-400", "-latin-ext-400", "-cyrillic-400"],
        bold: ["-700", "-latin-ext-700", "-cyrillic-700"]),
    family!("Lora", "lora",
        regular: ["-400", "-latin-ext-400", "-cyrillic-400"],
        bold: ["-700", "-latin-ext-700", "-cyrillic-700"]),
    family!("JetBrains Mono", "jetbrains-mono",
        regular: ["-400", "-latin-ext-400", "-cyrillic-400"],
        bold: ["-700", "-latin-ext-700", "-cyrillic-700"]),
    family!("Pacifico", "pacifico", regular: ["-400", "-latin-ext-400", "-cyrillic-400"]),
];

/// The fonts of one weight of a family, in the order they are tried.
pub type Stack = Vec<&'static Font>;

fn load(bytes: &[u8]) -> Option<&'static Font> {
    let ttf = crate::htmltitle::font_file(bytes.to_vec())?;
    Font::from_bytes(ttf, FontSettings::default())
        .ok()
        .map(|f| &*Box::leak(Box::new(f)))
}

fn stack(files: &[&[u8]]) -> Stack {
    files.iter().filter_map(|b| load(b)).collect()
}

fn table() -> &'static HashMap<String, (Stack, Stack)> {
    static T: OnceLock<HashMap<String, (Stack, Stack)>> = OnceLock::new();
    T.get_or_init(|| {
        FILES
            .iter()
            .map(|(name, regular, bold)| {
                (
                    name.to_lowercase(),
                    (stack(regular), bold.map(stack).unwrap_or_default()),
                )
            })
            .collect()
    })
}

/// The bundled stack for `family` (any case), bold when asked and there is one (otherwise regular).
pub fn stack_for(family: &str, bold: bool) -> Option<&'static Stack> {
    let (regular, bolder) = table().get(&family.trim().trim_matches(['"', '\'']).to_lowercase())?;
    Some(if bold && !bolder.is_empty() {
        bolder
    } else {
        regular
    })
}

/// The first bundled font for `family` (its Latin subset).
pub fn lookup(family: &str, bold: bool) -> Option<&'static Font> {
    stack_for(family, bold).and_then(|s| s.first().copied())
}

/// Where each platform keeps a font with the East Asian (and wide Unicode) letters.
const SYSTEM_FALLBACKS: &[(&str, u32)] = &[
    // macOS
    ("/System/Library/Fonts/PingFang.ttc", 0),
    ("/System/Library/Fonts/Hiragino Sans GB.ttc", 0),
    ("/System/Library/Fonts/Supplemental/Arial Unicode.ttf", 0),
    // Windows
    ("C:\\Windows\\Fonts\\msyh.ttc", 0),
    ("C:\\Windows\\Fonts\\YuGothR.ttc", 0),
    ("C:\\Windows\\Fonts\\malgun.ttf", 0),
    ("C:\\Windows\\Fonts\\arialuni.ttf", 0),
    // Android and iOS (where the engine runs there)
    ("/system/fonts/NotoSansCJK-Regular.ttc", 0),
    ("/system/fonts/DroidSansFallback.ttf", 0),
    ("/System/Library/Fonts/Core/PingFang.ttc", 0),
    // Linux
    ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
    ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0),
    ("/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc", 0),
    (
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        0,
    ),
    ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc", 0),
    (
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        0,
    ),
];

fn system_fonts() -> &'static Vec<&'static Font> {
    static S: OnceLock<Vec<&'static Font>> = OnceLock::new();
    S.get_or_init(|| {
        let mut out = Vec::new();
        for (path, index) in SYSTEM_FALLBACKS {
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            let settings = FontSettings {
                collection_index: *index,
                ..FontSettings::default()
            };
            if let Ok(f) = Font::from_bytes(bytes, settings) {
                out.push(&*Box::leak(Box::new(f)));
            }
        }
        out
    })
}

/// A font the platform has that draws `ch` (CJK and other letters the bundled fonts lack), if any.
pub fn system_glyph_font(ch: char) -> Option<&'static Font> {
    system_fonts()
        .iter()
        .copied()
        .find(|f| f.lookup_glyph_index(ch) != 0)
}
