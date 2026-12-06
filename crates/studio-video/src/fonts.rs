//! The fonts bundled for titles (see `assets/fonts/README.md` for sources and licences). A title
//! names a family (`font-family: Oswald`); the HTML renderer asks here before it falls back to Noto
//! Sans. Files are WOFF and are turned into fonts the first time a family is used.

use std::collections::HashMap;
use std::sync::OnceLock;

use fontdue::{Font, FontSettings};

macro_rules! face {
    ($f:literal) => {
        include_bytes!(concat!("../assets/fonts/", $f, ".woff")) as &[u8]
    };
}

/// One bundled family: its name as a title writes it, its regular file and its bold file if any.
pub type Family = (&'static str, &'static [u8], Option<&'static [u8]>);

pub const FILES: [Family; 8] = [
    ("Inter", face!("inter-400"), Some(face!("inter-700"))),
    (
        "Montserrat",
        face!("montserrat-400"),
        Some(face!("montserrat-700")),
    ),
    ("Oswald", face!("oswald-400"), Some(face!("oswald-700"))),
    ("Bebas Neue", face!("bebas-neue-400"), None),
    (
        "Playfair Display",
        face!("playfair-display-400"),
        Some(face!("playfair-display-700")),
    ),
    ("Lora", face!("lora-400"), Some(face!("lora-700"))),
    (
        "JetBrains Mono",
        face!("jetbrains-mono-400"),
        Some(face!("jetbrains-mono-700")),
    ),
    ("Pacifico", face!("pacifico-400"), None),
];

type Pair = (Option<&'static Font>, Option<&'static Font>);

fn load(bytes: &[u8]) -> Option<&'static Font> {
    let ttf = crate::htmltitle::font_file(bytes.to_vec())?;
    Font::from_bytes(ttf, FontSettings::default())
        .ok()
        .map(|f| &*Box::leak(Box::new(f)))
}

fn table() -> &'static HashMap<String, Pair> {
    static T: OnceLock<HashMap<String, Pair>> = OnceLock::new();
    T.get_or_init(|| {
        FILES
            .iter()
            .map(|(name, regular, bold)| {
                (name.to_lowercase(), (load(regular), bold.and_then(load)))
            })
            .collect()
    })
}

/// The bundled font for `family` (any case), bold when asked and there is one.
pub fn lookup(family: &str, bold: bool) -> Option<&'static Font> {
    let (regular, bolder) = table().get(&family.trim().trim_matches(['"', '\'']).to_lowercase())?;
    if bold {
        bolder.or(*regular)
    } else {
        regular.or(*bolder)
    }
}
