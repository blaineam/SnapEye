//! Finding and naming the media a presentation refers to. Media is only ever resolved inside the
//! bundle or the library folder being imported: a document that names `/etc/passwd` or
//! `../../secret` gets nothing, so a hostile file cannot make the importer read outside what the
//! user chose.

use crate::ir::{MediaItem, MediaKind};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub fn kind_of(name: &str) -> MediaKind {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "webp" | "pdf" => {
            MediaKind::Image
        }
        "mov" | "mp4" | "m4v" | "avi" | "mkv" | "wmv" | "webm" | "mpg" | "mpeg" => MediaKind::Video,
        "mp3" | "wav" | "aif" | "aiff" | "m4a" | "aac" | "flac" | "ogg" => MediaKind::Audio,
        _ => MediaKind::Other,
    }
}

/// Last path component of a path written on either platform.
pub fn basename(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A URL or path string from a document, as a plain path (`file://` and percent-escapes removed).
pub fn clean_path(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix("file://").unwrap_or(s);
    let s = s.strip_prefix("localhost").unwrap_or(s);
    percent_decode(s)
}

/// Where media bytes can come from.
#[derive(Default, Clone)]
pub struct MediaSource {
    /// Files inside a bundle or playlist archive, by lowercase basename.
    pub archive: HashMap<String, Arc<Vec<u8>>>,
    /// Archive files by lowercase full entry path (no leading slash).
    pub archive_full: HashMap<String, Arc<Vec<u8>>>,
    /// Library folders to look in (the folder being imported).
    pub dirs: Vec<PathBuf>,
}

const MAX_MEDIA: u64 = 1 << 30;

impl MediaSource {
    pub fn find(&self, original: &str) -> Option<Vec<u8>> {
        let p = clean_path(original);
        let rel = p.trim_start_matches(['/', '\\']).replace('\\', "/");
        if let Some(b) = self.archive_full.get(&rel.to_ascii_lowercase()) {
            return Some((**b).clone());
        }
        let base = basename(&p).to_ascii_lowercase();
        if base.is_empty() {
            return None;
        }
        if let Some(b) = self.archive.get(&base) {
            return Some((**b).clone());
        }
        for d in &self.dirs {
            // Only the file name is used, searched in the library folder and its Media subfolder,
            // never an absolute or parent-relative path from the document.
            for sub in ["", "Media", "media"] {
                let cand = if sub.is_empty() {
                    d.join(basename(&p))
                } else {
                    d.join(sub).join(basename(&p))
                };
                if let Ok(md) = std::fs::metadata(&cand) {
                    if md.is_file() && md.len() <= MAX_MEDIA {
                        if let Ok(b) = std::fs::read(&cand) {
                            return Some(b);
                        }
                    }
                }
            }
        }
        None
    }
}

/// Collects a presentation's media references with unique project file names.
pub struct MediaBuilder<'a> {
    pub items: Vec<MediaItem>,
    src: &'a MediaSource,
}

impl<'a> MediaBuilder<'a> {
    pub fn new(src: &'a MediaSource) -> Self {
        MediaBuilder {
            items: Vec::new(),
            src,
        }
    }
    /// Index of the media for `original`, adding it when new. Returns the index and whether the
    /// bytes were found.
    pub fn add(&mut self, original: &str) -> (usize, bool) {
        if let Some(i) = self.items.iter().position(|m| m.original == original) {
            return (i, self.items[i].bytes.is_some());
        }
        let base = basename(&clean_path(original)).to_owned();
        let mut name: String = base
            .chars()
            .map(|c| {
                if c.is_control() || "/\\:*?\"<>|".contains(c) {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        if name.is_empty() || name == "." || name == ".." {
            name = "media".into();
        }
        let mut unique = name.clone();
        let mut n = 2;
        while self.items.iter().any(|m| m.file_name == unique) {
            let (stem, ext) = match name.rfind('.') {
                Some(d) if d > 0 => (&name[..d], &name[d..]),
                _ => (name.as_str(), ""),
            };
            unique = format!("{stem}-{n}{ext}");
            n += 1;
        }
        let bytes = self.src.find(original);
        let found = bytes.is_some();
        self.items.push(MediaItem {
            original: original.to_owned(),
            kind: kind_of(&unique),
            file_name: unique,
            bytes,
        });
        (self.items.len() - 1, found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_cleaned_and_confined() {
        assert_eq!(
            clean_path("file:///Users/me/My%20Pics/a.png"),
            "/Users/me/My Pics/a.png"
        );
        assert_eq!(basename("C:\\x\\y\\z.mp4"), "z.mp4");
        let src = MediaSource::default();
        assert!(src.find("/etc/passwd").is_none());
        assert!(src.find("../../etc/passwd").is_none());
    }

    #[test]
    fn unique_names() {
        let src = MediaSource::default();
        let mut b = MediaBuilder::new(&src);
        let (a, _) = b.add("/a/bg.png");
        let (c, _) = b.add("/b/bg.png");
        assert_ne!(a, c);
        assert_eq!(b.items[c].file_name, "bg-2.png");
        assert_eq!(b.add("/a/bg.png").0, a);
    }
}
