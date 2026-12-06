//! Windows, Linux and Android: the wide-coverage font files at their usual places.
//!
//! Linux has no single place for fonts, so after the usual paths the font folders are searched by
//! file name (Fedora, NixOS and Flatpak all keep theirs somewhere else). `SNAPEYE_FONT_DIRS`
//! (colon separated) adds folders; the Nix package sets it.

use std::path::{Path, PathBuf};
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
    "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto/NotoSansCJK-Regular.ttc",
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

/// How good a font file found by name is for CJK (lower is tried first), or `None` to leave it.
fn rank(name: &str) -> Option<u8> {
    let is_font = [".ttc", ".otf", ".ttf"].iter().any(|e| name.ends_with(e));
    if !is_font {
        None
    } else if name.starts_with("NotoSansCJK") && name.contains("Regular") {
        Some(0)
    } else if name.starts_with("NotoSansCJK-VF") {
        Some(1)
    } else if ["NotoSansJP", "NotoSansKR", "NotoSansSC", "NotoSansTC"]
        .iter()
        .any(|p| name.starts_with(p))
        && (name.contains("Regular") || name.contains('['))
    {
        Some(2)
    } else if name.starts_with("wqy-") || name.starts_with("DroidSansFallback") {
        Some(3)
    } else {
        None
    }
}

/// The CJK font files under `roots`, best first.
fn search(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    // Bounded in depth and count: a font folder is small, but a link could point anywhere.
    let mut todo: Vec<(PathBuf, u8)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut seen = 0u32;
    while let Some((dir, depth)) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > 20_000 {
                break;
            }
            let path = entry.path();
            if path.is_dir() {
                if depth < 4 {
                    todo.push((path, depth + 1));
                }
            } else if let Some(r) = path.file_name().and_then(|n| n.to_str()).and_then(rank) {
                found.push((r, path));
            }
        }
    }
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

fn font_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("SNAPEYE_FONT_DIRS")
        .map(|v| std::env::split_paths(&v).collect())
        .unwrap_or_default();
    if cfg!(all(
        unix,
        not(target_vendor = "apple"),
        not(target_os = "android")
    )) {
        dirs.extend(
            [
                "/usr/share/fonts",
                "/usr/local/share/fonts",
                "/run/host/fonts",
                "/run/host/local-fonts",
                "/run/host/user-fonts",
                "/run/current-system/sw/share/X11/fonts",
            ]
            .map(PathBuf::from),
        );
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(Path::new(&home).join(".local/share/fonts"));
            dirs.push(Path::new(&home).join(".fonts"));
        }
    }
    dirs
}

/// Fonts found by searching, looked for once and only after the usual paths had nothing.
fn found() -> &'static [(PathBuf, OnceLock<Option<System>>)] {
    static FOUND: OnceLock<Vec<(PathBuf, OnceLock<Option<System>>)>> = OnceLock::new();
    FOUND.get_or_init(|| {
        search(&font_dirs())
            .into_iter()
            .map(|p| (p, OnceLock::new()))
            .collect()
    })
}

fn load(path: &Path) -> Option<System> {
    // Kept for the life of the process, like the font made from it; once per file.
    let bytes: &'static [u8] = Box::leak(std::fs::read(path).ok()?.into_boxed_slice());
    let face = Face::parse(bytes, 0).ok()?;
    let font = Font::from_bytes(bytes, FontSettings::default()).ok()?;
    let system = System { font, face };
    // A font whose outlines the rasterizer cannot read lists letters and draws nothing.
    let blank = ['中', 'あ', '한']
        .into_iter()
        .filter(|c| system.draws(*c))
        .any(|c| system.font.rasterize(c, 16.0).1.iter().all(|&a| a == 0));
    (!blank).then_some(system)
}

/// A font file here that draws `ch`.
pub fn font_for(ch: char) -> Option<&'static Font> {
    let usual = PATHS
        .iter()
        .zip(LOADED.iter())
        .filter_map(|(path, slot)| slot.get_or_init(|| load(Path::new(path))).as_ref())
        .find(|s| s.draws(ch));
    usual
        .or_else(|| {
            found()
                .iter()
                .filter_map(|(path, slot)| slot.get_or_init(|| load(path)).as_ref())
                .find(|s| s.draws(ch))
        })
        .map(|s| &s.font)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_finds_cjk_fonts_wherever_the_distribution_put_them() {
        let root = std::env::temp_dir().join(format!("se-fonts-{}", std::process::id()));
        let deep = root.join("opentype/noto-cjk");
        std::fs::create_dir_all(&deep).unwrap();
        for name in [
            "NotoSansCJK-VF.otf.ttc",
            "NotoSansCJK-Regular.ttc",
            "NotoSansCJK-Bold.ttc",
            "DejaVuSans.ttf",
            "wqy-zenhei.ttc",
        ] {
            std::fs::write(deep.join(name), b"not a font").unwrap();
        }
        let names: Vec<String> = search(std::slice::from_ref(&root))
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert!(load(&deep.join("DejaVuSans.ttf")).is_none());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            names,
            [
                "NotoSansCJK-Regular.ttc",
                "NotoSansCJK-VF.otf.ttc",
                "wqy-zenhei.ttc"
            ]
        );
    }
}
