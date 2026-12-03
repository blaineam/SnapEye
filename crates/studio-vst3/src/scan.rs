//! Finding installed VST3 plugins.

use std::path::{Path, PathBuf};

pub fn class_id_hex(cid: &[u8; 16]) -> String {
    cid.iter().map(|b| format!("{b:02X}")).collect()
}

pub fn parse_class_id(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// The folders VST3 plugins are installed to by default.
pub fn default_folders() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    #[cfg(target_os = "windows")]
    {
        for var in ["CommonProgramFiles", "CommonProgramW6432"] {
            if let Some(p) = std::env::var_os(var) {
                v.push(PathBuf::from(p).join("VST3"));
            }
        }
        if let Some(p) = std::env::var_os("LOCALAPPDATA") {
            v.push(
                PathBuf::from(p)
                    .join("Programs")
                    .join("Common")
                    .join("VST3"),
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        v.push("/Library/Audio/Plug-Ins/VST3".into());
        if let Some(h) = std::env::var_os("HOME") {
            v.push(PathBuf::from(h).join("Library/Audio/Plug-Ins/VST3"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        v.push("/usr/lib/vst3".into());
        v.push("/usr/local/lib/vst3".into());
        if let Some(h) = std::env::var_os("HOME") {
            v.push(PathBuf::from(h).join(".vst3"));
        }
    }
    v.dedup();
    v
}

/// `.vst3` files and bundles in or below `dir`.
pub fn find_plugins(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "vst3") {
            out.push(p);
        } else if p.is_dir() {
            out.extend(find_plugins(&p));
        }
    }
    out.sort();
    out
}

/// The loadable binary for a `.vst3` path: the file itself, or the binary inside a bundle.
pub fn binary_in_bundle(p: &Path) -> Option<PathBuf> {
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    let stem = p.file_stem()?.to_str()?;
    #[cfg(target_os = "windows")]
    let rel = format!("Contents/x86_64-win/{stem}.vst3");
    #[cfg(target_os = "macos")]
    let rel = format!("Contents/MacOS/{stem}");
    #[cfg(target_os = "linux")]
    let rel = format!("Contents/x86_64-linux/{stem}.so");
    let b = p.join(rel);
    b.is_file().then_some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_ids_round_trip_through_hex() {
        let id: [u8; 16] = std::array::from_fn(|i| (i * 17) as u8);
        assert_eq!(parse_class_id(&class_id_hex(&id)), Some(id));
        assert_eq!(parse_class_id("zz"), None);
        assert_eq!(parse_class_id(&"é".repeat(16)), None);
    }

    #[test]
    fn plugins_are_found_by_extension_below_a_folder() {
        let d = std::env::temp_dir().join(format!("scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Vendor/A.vst3/Contents")).unwrap();
        std::fs::write(d.join("B.vst3"), b"x").unwrap();
        std::fs::write(d.join("note.txt"), b"x").unwrap();
        let found = find_plugins(&d);
        assert_eq!(found.len(), 2);
        assert_eq!(binary_in_bundle(&d.join("B.vst3")), Some(d.join("B.vst3")));
        assert_eq!(binary_in_bundle(&d.join("Vendor/A.vst3")), None);
        let _ = std::fs::remove_dir_all(d);
    }
}
