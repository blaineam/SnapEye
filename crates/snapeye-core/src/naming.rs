use std::path::{Path, PathBuf};

/// Date/time pieces supplied by the caller so this stays dependency-free
/// and testable.
#[derive(Debug, Clone, Copy)]
pub struct Stamp {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// `SnapEye 2026-12-02 at 14.03.09.png`, matching Apple's convention but
/// with dots in the time so the name is legal on every filesystem.
pub fn file_name(prefix: &str, s: Stamp, ext: &str) -> String {
    format!(
        "{prefix} {:04}-{:02}-{:02} at {:02}.{:02}.{:02}.{ext}",
        s.year, s.month, s.day, s.hour, s.minute, s.second
    )
}

/// Pick a path in `dir` that does not exist yet, appending ` (2)`, ` (3)`...
pub fn unique_path(dir: &Path, name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(name);
    if !exists(&first) {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s, format!(".{e}")),
        None => (name, String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !exists(p))
        .expect("unbounded range")
}

/// `Clip.mp4` + ` trimmed` becomes `Clip trimmed.mp4`, then `Clip trimmed 2.mp4`, and so on while
/// the name is taken (`exists` says whether a file name is used). Editing a file that already ends
/// in the suffix does not stack it (`Clip trimmed.mp4` gives `Clip trimmed 2.mp4`, not `trimmed trimmed`).
pub fn suffixed_name(file_name: &str, suffix: &str, exists: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) => (s, format!(".{e}")),
        None => (file_name, String::new()),
    };
    let stem = stem.strip_suffix(suffix).unwrap_or(stem);
    let first = format!("{stem}{suffix}{ext}");
    if !exists(&first) {
        return first;
    }
    (2..)
        .map(|n| format!("{stem}{suffix} {n}{ext}"))
        .find(|c| !exists(c))
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_name() {
        let s = Stamp {
            year: 2026,
            month: 12,
            day: 2,
            hour: 9,
            minute: 5,
            second: 1,
        };
        assert_eq!(
            file_name("SnapEye", s, "png"),
            "SnapEye 2026-12-02 at 09.05.01.png"
        );
    }

    #[test]
    fn dedupes() {
        let taken = [PathBuf::from("/d/a.png"), PathBuf::from("/d/a (2).png")];
        let p = unique_path(Path::new("/d"), "a.png", |p| taken.iter().any(|t| t == p));
        assert_eq!(p, PathBuf::from("/d/a (3).png"));
    }
}
