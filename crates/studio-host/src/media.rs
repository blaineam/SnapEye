//! Reading a media file for the pool: how long it is, how big, whether it has sound, a small
//! picture of it. The engine's pool wants these facts from the host (it never opens files
//! itself); they come from the media reader the video engine already ships with, so nothing else
//! has to be installed.

use std::path::Path;

/// What the pool records about a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub duration_us: u64,
    pub size_bytes: u64,
    pub has_audio: bool,
    pub width: u32,
    pub height: u32,
}

/// Why a file could not be taken into the pool.
#[derive(Debug, Clone, PartialEq)]
pub enum ProbeError {
    /// It is not a video or sound file.
    NotMedia(String),
    /// This computer lacks what reads it; the words say what to install.
    Missing(String),
}

impl ProbeError {
    fn from_reader(e: studio_video::sources::SourceError) -> ProbeError {
        match e {
            studio_video::sources::SourceError::Missing(m) => ProbeError::Missing(m),
            _ => ProbeError::not_media(),
        }
    }

    fn not_media() -> ProbeError {
        ProbeError::NotMedia("That isn't a video or sound file SnapEye can play".into())
    }
}

/// Open the file with the engine's own media reader (GStreamer, Media Foundation or the Apple
/// callbacks), so nothing else needs to be installed. Plain-words error when it isn't media.
pub fn probe(path: &Path) -> Result<Probe, ProbeError> {
    let info = studio_video::clip::probe(path).map_err(ProbeError::from_reader)?;
    if info.duration_us == 0 || (!info.has_video && !info.has_audio) {
        return Err(ProbeError::not_media());
    }
    Ok(Probe {
        duration_us: info.duration_us,
        size_bytes: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        has_audio: info.has_audio,
        width: if info.has_video { info.width } else { 0 },
        height: if info.has_video { info.height } else { 0 },
    })
}

/// A small JPEG of the file as a `data:` URI; empty when there is no picture to take.
pub fn thumbnail(path: &Path, duration_us: u64) -> String {
    let at = ((duration_us as f64 * 0.1) as u64).min(2_000_000);
    let Ok(f) = studio_video::clip::thumbnail(path, at, 192) else {
        return String::new();
    };
    let rgb: Vec<u8> = f
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut jpeg = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 70);
    if image::ImageEncoder::write_image(
        enc,
        &rgb,
        f.width,
        f.height,
        image::ExtendedColorType::Rgb8,
    )
    .is_err()
    {
        return String::new();
    }
    format!("data:image/jpeg;base64,{}", base64(&jpeg))
}

pub(crate) fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    s
}

/// A logo picture as a `data:` URI the page can draw (PNG, WebP or SVG up to 300 KB); empty for
/// anything else, or when the file can't be read.
pub fn picture_uri(path: &Path) -> String {
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        _ => return String::new(),
    };
    match std::fs::metadata(path) {
        Ok(m) if m.len() <= 300_000 => {}
        _ => return String::new(),
    }
    match std::fs::read(path) {
        Ok(b) => format!("data:{mime};base64,{}", base64(&b)),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_becomes_a_data_uri_and_other_files_do_not() {
        let dir = std::env::temp_dir().join(format!("snapeye-pic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("a.svg");
        std::fs::write(&svg, "<svg/>").unwrap();
        assert_eq!(picture_uri(&svg), "data:image/svg+xml;base64,PHN2Zy8+");
        let gif = dir.join("a.gif");
        std::fs::write(&gif, "x").unwrap();
        assert_eq!(picture_uri(&gif), "");
        assert_eq!(picture_uri(&dir.join("missing.png")), "");
        let big = dir.join("big.png");
        std::fs::write(&big, vec![0u8; 400_000]).unwrap();
        assert_eq!(picture_uri(&big), "", "too big for the state");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn base64_matches_the_known_answers() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}

#[cfg(test)]
mod probe_error_tests {
    use super::*;
    use studio_video::sources::SourceError;

    #[test]
    fn a_computer_that_cannot_read_a_file_is_told_what_it_lacks() {
        let words = "SnapEye needs GStreamer".to_string();
        assert_eq!(
            ProbeError::from_reader(SourceError::Missing(words.clone())),
            ProbeError::Missing(words)
        );
        assert_eq!(
            ProbeError::from_reader(SourceError::Open("no duration found".into())),
            ProbeError::not_media()
        );
    }
}

#[cfg(test)]
mod demo_clip_tests {
    use super::*;

    /// The sample studio's clip (ordinary H.264 in MP4) imports with the reader each computer
    /// build ships: Media Foundation on Windows, GStreamer on Linux. The Mac app reads it with
    /// AVFoundation through its own callbacks (tested in the app: DemoStudioLoaderTests); this
    /// engine on its own on a Mac is a developer build.
    #[test]
    fn the_demo_clip_imports_with_this_platforms_reader() {
        let clip =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/demo-studio/media/clip.mp4");
        if cfg!(not(windows)) && !studio_video::gstmedia::available() {
            assert!(
                std::env::var_os("STUDIO_REQUIRE_DECODER").is_none(),
                "this run must have the decoder the Linux packages depend on"
            );
            let Err(ProbeError::Missing(words)) = probe(&clip) else {
                panic!("with no reader the file is not called unplayable");
            };
            assert_eq!(
                cfg!(target_os = "linux"),
                words.contains("Debian"),
                "{words}"
            );
            return;
        }
        let p = probe(&clip).expect("the demo clip imports");
        assert_eq!((p.width, p.height, p.has_audio), (1280, 720, false));
        assert!(p.duration_us > 1_000_000, "{p:?}");
        assert!(thumbnail(&clip, p.duration_us).starts_with("data:image/jpeg"));
    }
}
