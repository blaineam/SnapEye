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

/// Open the file with the engine's own media reader (GStreamer, Media Foundation or the Apple
/// callbacks), so nothing else needs to be installed. Plain-words error when it isn't media.
pub fn probe(path: &Path) -> Result<Probe, String> {
    let not_media = || "That isn't a video or sound file SnapEye can play".to_string();
    let info = studio_video::clip::probe(path).map_err(|_| not_media())?;
    if info.duration_us == 0 || (!info.has_video && !info.has_audio) {
        return Err(not_media());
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

fn base64(data: &[u8]) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_known_answers() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
