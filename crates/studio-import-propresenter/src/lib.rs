//! Import ProPresenter libraries into SnapEye Studio.
//!
//! Reads ProPresenter 7 documents (`.pro`), ProPresenter 6 documents (`.pro6`), exported bundles
//! (`.probundle`, `.pro6x`), playlists (`.proplaylist`, `.pro6plx`) and whole library folders, from
//! files the user has. There is no ProPresenter install, network or proprietary code involved;
//! the format definitions are our own, derived from openly licensed community documentation (see
//! `design/STUDIO-PROPRESENTER.md`).
//!
//! The result is an [`ImportOutcome`] in the importer's own intermediate model ([`ir`]) plus an
//! [`ImportReport`] listing what was preserved, approximated and dropped. [`map`] converts it into
//! `studio-slides` decks and songs.

pub mod container;
pub mod fixtures;
pub mod ir;
pub mod map;
pub mod media;
pub mod pb;
pub mod pro6;
pub mod pro7;
pub mod report;
pub mod rtf;
pub mod wire;

use container::{is_zip, read_zip};
use ir::{Playlist, PlaylistEntry, Presentation};
use media::{basename, MediaSource};
use prost::Message;
pub use report::{ImportReport, ReportItem, Severity};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("{0}")]
    Corrupt(String),
    #[error("unsupported file type: {0}")]
    Unsupported(String),
    #[error("could not read {0}: {1}")]
    Io(String, String),
}

/// Progress callback: files done, files total, current file name.
pub type ProgressFn = Arc<dyn Fn(usize, usize, &str) + Send + Sync>;

#[derive(Clone, Default)]
pub struct ImportOptions {
    pub progress: Option<ProgressFn>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportOutcome {
    pub presentations: Vec<Presentation>,
    pub playlists: Vec<Playlist>,
    pub report: ImportReport,
}

impl ImportOutcome {
    /// Write every found media file into `dir` under the names the presentations use
    /// (`Presentation::media[..].file_name`). Returns how many files were written.
    pub fn write_media(&self, dir: &Path) -> std::io::Result<usize> {
        std::fs::create_dir_all(dir)?;
        let mut n = 0;
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (pi, p) in self.presentations.iter().enumerate() {
            for m in &p.media {
                let Some(b) = &m.bytes else { continue };
                // Names are unique inside one presentation; across presentations an identical
                // name with different bytes gets a presentation-index prefix.
                let mut name = m.file_name.clone();
                if let Some(prev) = seen.get(&name) {
                    if *prev != b.len() {
                        name = format!("{pi}-{name}");
                    }
                }
                seen.insert(name.clone(), b.len());
                std::fs::write(dir.join(&name), b)?;
                n += 1;
            }
        }
        Ok(n)
    }
}

enum Raw {
    Pres {
        doc: String,
        arrangement: Option<String>,
        name: String,
    },
    Header(String),
    Other(String),
}

struct RawPlaylist {
    name: String,
    items: Vec<Raw>,
    children: Vec<RawPlaylist>,
}

#[derive(Default)]
struct Acc {
    presentations: Vec<Presentation>,
    playlists: Vec<RawPlaylist>,
    report: ImportReport,
}

fn stem(s: &str) -> String {
    let b = basename(s);
    let b = b.rsplit_once('.').map(|(a, _)| a).unwrap_or(b);
    b.to_ascii_lowercase()
}

impl Acc {
    fn finish(self) -> ImportOutcome {
        let keys: Vec<String> = self.presentations.iter().map(|p| stem(&p.source)).collect();
        let names: Vec<String> = self
            .presentations
            .iter()
            .map(|p| p.name.to_ascii_lowercase())
            .collect();
        let mut report = self.report;
        fn conv(
            r: RawPlaylist,
            keys: &[String],
            names: &[String],
            report: &mut ImportReport,
        ) -> Playlist {
            let mut entries = Vec::new();
            for it in r.items {
                entries.push(match it {
                    Raw::Pres { doc, arrangement, name } => {
                        let k = stem(&doc);
                        let found = keys
                            .iter()
                            .position(|x| *x == k)
                            .or_else(|| names.iter().position(|x| *x == name.to_ascii_lowercase()));
                        match found {
                            Some(index) => PlaylistEntry::Presentation { index, arrangement },
                            None => {
                                report.approximated(
                                    "",
                                    "playlists",
                                    format!("playlist '{}' names '{}' but that file was not part of the import", r.name, name),
                                );
                                PlaylistEntry::MissingPresentation { name }
                            }
                        }
                    }
                    Raw::Header(name) => PlaylistEntry::Header { name },
                    Raw::Other(name) => {
                        report.dropped("", "playlists", format!("playlist item '{name}' (media, cue or planning item) has no Studio equivalent"));
                        PlaylistEntry::Other { name }
                    }
                });
            }
            Playlist {
                name: r.name,
                entries,
                children: r
                    .children
                    .into_iter()
                    .map(|c| conv(c, keys, names, report))
                    .collect(),
            }
        }
        let playlists = self
            .playlists
            .into_iter()
            .map(|p| conv(p, &keys, &names, &mut report))
            .collect();
        ImportOutcome {
            presentations: self.presentations,
            playlists,
            report,
        }
    }
}

/// Import a file or a library folder.
pub fn import_path(path: &Path, opts: &ImportOptions) -> Result<ImportOutcome, ImportError> {
    let md = std::fs::metadata(path)
        .map_err(|e| ImportError::Io(path.display().to_string(), e.to_string()))?;
    let mut acc = Acc::default();
    if md.is_dir() {
        let mut files = Vec::new();
        collect(path, 0, &mut files);
        files.sort();
        let total = files.len();
        let src = MediaSource {
            dirs: vec![path.to_path_buf()],
            ..Default::default()
        };
        for (i, f) in files.iter().enumerate() {
            let rel = f.strip_prefix(path).unwrap_or(f).display().to_string();
            if let Some(p) = &opts.progress {
                p(i, total, &rel);
            }
            match std::fs::read(f) {
                Ok(b) => {
                    let src2 = MediaSource {
                        dirs: {
                            let mut d = vec![path.to_path_buf()];
                            if let Some(par) = f.parent() {
                                d.insert(0, par.to_path_buf());
                            }
                            d
                        },
                        ..src.clone()
                    };
                    import_one(&rel, ext_of(f), &b, &src2, &mut acc);
                }
                Err(e) => acc
                    .report
                    .failed(&rel, "file", format!("could not be read: {e}")),
            }
        }
        if let Some(p) = &opts.progress {
            p(total, total, "");
        }
        if total == 0 {
            acc.report.unknown(
                "",
                "library",
                "no ProPresenter files (.pro, .pro6, .probundle, .proplaylist) found in the folder",
            );
        }
    } else {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let b = std::fs::read(path).map_err(|e| ImportError::Io(name.clone(), e.to_string()))?;
        if let Some(p) = &opts.progress {
            p(0, 1, &name);
        }
        let src = MediaSource {
            dirs: path
                .parent()
                .map(|p| vec![p.to_path_buf()])
                .unwrap_or_default(),
            ..Default::default()
        };
        if !import_one(&name, ext_of(path), &b, &src, &mut acc) {
            return Err(ImportError::Unsupported(name));
        }
        if let Some(p) = &opts.progress {
            p(1, 1, "");
        }
    }
    Ok(acc.finish())
}

/// Import data that is not on disk (a dropped file). `name` is used for the extension and the report.
pub fn import_bytes(
    name: &str,
    bytes: &[u8],
    opts: &ImportOptions,
) -> Result<ImportOutcome, ImportError> {
    let mut acc = Acc::default();
    if let Some(p) = &opts.progress {
        p(0, 1, name);
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !import_one(name, ext, bytes, &MediaSource::default(), &mut acc) {
        return Err(ImportError::Unsupported(name.to_owned()));
    }
    if let Some(p) = &opts.progress {
        p(1, 1, "");
    }
    Ok(acc.finish())
}

fn ext_of(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

const MAX_FILES: usize = 50_000;
const MAX_DEPTH: usize = 16;

fn collect(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH || out.len() >= MAX_FILES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "__MACOSX" {
            continue;
        }
        // Symlinks are not followed: a library cannot point the scan outside its folder.
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            collect(&p, depth + 1, out);
        } else if matches!(
            ext_of(&p).as_str(),
            "pro" | "pro6" | "probundle" | "pro6x" | "proplaylist" | "pro6plx"
        ) {
            out.push(p);
            if out.len() >= MAX_FILES {
                return;
            }
        }
    }
}

/// Returns false if the file type is not one we handle.
fn import_one(name: &str, ext: String, bytes: &[u8], src: &MediaSource, acc: &mut Acc) -> bool {
    acc.report.files_read += 1;
    let kind = match ext.as_str() {
        "pro" | "pro6" | "probundle" | "pro6x" | "proplaylist" | "pro6plx" => ext.clone(),
        _ => {
            if is_zip(bytes) {
                "archive".into()
            } else if bytes.trim_ascii_start().starts_with(b"<") {
                "pro6".into()
            } else if bytes.is_empty() {
                acc.report.failed(name, "file", "the file is empty");
                return true;
            } else {
                return false;
            }
        }
    };
    if bytes.is_empty() {
        acc.report.failed(name, "file", "the file is empty");
        return true;
    }
    match kind.as_str() {
        "pro" => match pro7::parse(bytes, name, src, &mut acc.report) {
            Ok(p) => acc.presentations.push(p),
            Err(e) => acc.report.failed(name, "file", e.to_string()),
        },
        "pro6" => import_pro6(name, bytes, src, acc),
        "pro6plx" => import_pro6_playlist(name, bytes, acc),
        _ => import_archive(name, bytes, acc, src),
    }
    true
}

fn import_pro6(name: &str, bytes: &[u8], src: &MediaSource, acc: &mut Acc) {
    // A `.pro6plx` playlist dropped without its extension.
    if bytes.windows(14).take(4096).any(|w| w == b"RVPlaylistDocu") {
        return import_pro6_playlist(name, bytes, acc);
    }
    match pro6::parse(bytes, name, src, &mut acc.report) {
        Ok(p) => acc.presentations.push(p),
        Err(e) => acc.report.failed(name, "file", e.to_string()),
    }
}

fn import_archive(name: &str, bytes: &[u8], acc: &mut Acc, base: &MediaSource) {
    let entries = match read_zip(bytes) {
        Ok(e) => e,
        Err(e) => {
            acc.report.failed(name, "file", e.to_string());
            return;
        }
    };
    let mut src = base.clone();
    let mut docs = Vec::new();
    let mut data = None;
    for e in &entries {
        let lower = e.name.to_ascii_lowercase();
        let b = basename(&e.name).to_ascii_lowercase();
        if lower.ends_with(".pro") || lower.ends_with(".pro6") {
            docs.push(e);
        } else if e.name == "data" {
            data = Some(e);
        } else {
            let arc = Arc::new(e.data.clone());
            src.archive.insert(b, arc.clone());
            src.archive_full
                .insert(e.name.trim_start_matches('/').to_ascii_lowercase(), arc);
        }
    }
    if docs.is_empty() && data.is_none() {
        acc.report.failed(
            name,
            "file",
            "the archive contains no presentation (.pro / .pro6) or playlist data",
        );
        return;
    }
    for d in docs {
        let inner = format!("{name}/{}", basename(&d.name));
        let r = if d.name.to_ascii_lowercase().ends_with(".pro6") {
            pro6::parse(&d.data, &inner, &src, &mut acc.report)
        } else {
            pro7::parse(&d.data, &inner, &src, &mut acc.report)
        };
        match r {
            Ok(p) => acc.presentations.push(p),
            Err(e) => acc.report.failed(&inner, "file", e.to_string()),
        }
    }
    if let Some(d) = data {
        match decode_playlist_doc(&d.data) {
            Ok(pl) => {
                let tag = name.rsplit_once('.').map(|(a, _)| a).unwrap_or(name);
                let mut list = convert_playlist(&pl);
                // The archive's single root is just a container.
                if list.name.eq_ignore_ascii_case("playlist")
                    && list.items.is_empty()
                    && !list.children.is_empty()
                {
                    for c in list.children.drain(..) {
                        acc.playlists.push(c);
                    }
                } else {
                    if list.name.is_empty() {
                        list.name = tag.to_owned();
                    }
                    acc.playlists.push(list);
                }
                acc.report
                    .preserved(name, "playlists", "playlist structure and order");
            }
            Err(e) => acc.report.failed(name, "playlists", e.to_string()),
        }
    }
}

fn decode_playlist_doc(b: &[u8]) -> Result<pb::Playlist, ImportError> {
    // The archive's `data` is a bare Playlist; some exports wrap it in a PlaylistDocument.
    if let Ok(p) = pb::Playlist::decode(b) {
        if !p.name.is_empty() || p.children_type.is_some() || !p.children.is_empty() {
            return Ok(p);
        }
    }
    if let Ok(d) = pb::PlaylistDocument::decode(b) {
        if let Some(r) = d.root_node {
            return Ok(r);
        }
    }
    Err(ImportError::Corrupt(
        "playlist data is not a ProPresenter 7 playlist".into(),
    ))
}

fn convert_playlist(p: &pb::Playlist) -> RawPlaylist {
    let mut items = Vec::new();
    let mut children: Vec<RawPlaylist> = p.children.iter().map(convert_playlist).collect();
    match &p.children_type {
        Some(pb::playlist::ChildrenType::Playlists(a)) => {
            children.extend(a.playlists.iter().map(convert_playlist));
        }
        Some(pb::playlist::ChildrenType::Items(i)) => {
            for it in &i.items {
                items.push(match &it.kind {
                    Some(pb::playlist_item::Kind::Presentation(pr)) => Raw::Pres {
                        doc: pr
                            .document_path
                            .as_ref()
                            .map(pro7::url_string)
                            .unwrap_or_default(),
                        arrangement: pr
                            .arrangement
                            .as_ref()
                            .map(|u| u.string.clone())
                            .filter(|s| !s.is_empty()),
                        name: it.name.clone(),
                    },
                    Some(pb::playlist_item::Kind::Header(_)) => Raw::Header(it.name.clone()),
                    _ => Raw::Other(it.name.clone()),
                });
            }
        }
        None => {}
    }
    RawPlaylist {
        name: p.name.clone(),
        items,
        children,
    }
}

fn import_pro6_playlist(name: &str, bytes: &[u8], acc: &mut Acc) {
    if !pro6::xml_depth_ok(bytes) {
        acc.report
            .failed(name, "playlists", "XML is nested too deeply");
        return;
    }
    let text = String::from_utf8_lossy(bytes);
    let doc = match roxmltree::Document::parse_with_options(
        &text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 5_000_000,
            entity_resolver: None,
        },
    ) {
        Ok(d) => d,
        Err(e) => {
            acc.report.failed(
                name,
                "playlists",
                format!("not valid ProPresenter 6 playlist XML ({e})"),
            );
            return;
        }
    };
    fn node(n: roxmltree::Node<'_, '_>, depth: usize) -> RawPlaylist {
        let mut pl = RawPlaylist {
            name: n
                .attribute("displayName")
                .or(n.attribute("name"))
                .unwrap_or("")
                .to_owned(),
            items: Vec::new(),
            children: Vec::new(),
        };
        if depth > 32 {
            return pl;
        }
        for d in n.descendants().filter(|d| d.is_element() && *d != n) {
            // Only direct list members of this node: nested nodes are handled by recursion.
            let parent_node = d
                .ancestors()
                .skip(1)
                .find(|a| a.is_element() && a.tag_name().name() == "RVPlaylistNode");
            if parent_node != Some(n)
                && !(n.tag_name().name() != "RVPlaylistNode" && parent_node.is_none())
            {
                continue;
            }
            match d.tag_name().name() {
                "RVPlaylistNode" => pl.children.push(node(d, depth + 1)),
                "RVDocumentCue" => pl.items.push(Raw::Pres {
                    doc: d.attribute("filePath").unwrap_or("").to_owned(),
                    arrangement: d
                        .attribute("selectedArrangementID")
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                    name: d.attribute("displayName").unwrap_or("").to_owned(),
                }),
                "RVHeaderCue" => pl.items.push(Raw::Header(
                    d.attribute("displayName").unwrap_or("").to_owned(),
                )),
                t if t.ends_with("Cue") => pl.items.push(Raw::Other(
                    d.attribute("displayName").unwrap_or(t).to_owned(),
                )),
                _ => {}
            }
        }
        pl
    }
    let root = doc.root_element();
    let mut top = node(root, 0);
    if top.name.is_empty() {
        top.name = name
            .rsplit_once('.')
            .map(|(a, _)| a.to_owned())
            .unwrap_or_else(|| name.to_owned());
    }
    acc.report
        .preserved(name, "playlists", "playlist structure and order");
    acc.playlists.push(top);
}
