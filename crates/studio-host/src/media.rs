//! Reading a media file for the pool: how long it is, how big, whether it has sound, a small
//! picture of it. The engine's pool wants these facts from the host (it never opens files
//! itself), and they come from `ffprobe` and `ffmpeg`, the same programs the phone bridge uses.

use std::path::Path;
use std::process::{Command, Stdio};

/// What the pool records about a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub duration_us: u64,
    pub size_bytes: u64,
    pub has_audio: bool,
    pub width: u32,
    pub height: u32,
}

/// Ask `ffprobe`. Plain-words errors: no ffprobe, not a media file.
pub fn probe(path: &Path) -> Result<Probe, String> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_entries",
            "format=duration,size:stream=codec_type,width,height",
        ])
        .arg(path)
        .stderr(Stdio::null())
        .output()
        .map_err(|_| {
            "SnapEye needs ffprobe (part of ffmpeg) to read media files, and it isn't installed"
                .to_string()
        })?;
    let not_media = || "That isn't a video or sound file SnapEye can play".to_string();
    if !out.status.success() {
        return Err(not_media());
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| not_media())?;
    let secs: f64 = v["format"]["duration"]
        .as_str()
        .and_then(|d| d.parse().ok())
        .unwrap_or(0.0);
    if secs <= 0.0 {
        return Err(not_media());
    }
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let video = streams.iter().find(|s| s["codec_type"] == "video");
    let has_audio = streams.iter().any(|s| s["codec_type"] == "audio");
    if video.is_none() && !has_audio {
        return Err(not_media());
    }
    Ok(Probe {
        duration_us: (secs * 1_000_000.0) as u64,
        size_bytes: v["format"]["size"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        has_audio,
        width: video.and_then(|s| s["width"].as_u64()).unwrap_or(0) as u32,
        height: video.and_then(|s| s["height"].as_u64()).unwrap_or(0) as u32,
    })
}

/// A small JPEG of the file as a `data:` URI; empty when there is no picture to take.
pub fn thumbnail(path: &Path, duration_us: u64) -> String {
    let at = format!("{:.2}", (duration_us as f64 / 1e6 * 0.1).min(2.0));
    let Ok(out) = Command::new("ffmpeg")
        .args(["-v", "error", "-ss", &at, "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=192:-2",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "pipe:1",
        ])
        .stderr(Stdio::null())
        .output()
    else {
        return String::new();
    };
    if !out.status.success() || out.stdout.is_empty() {
        return String::new();
    }
    format!("data:image/jpeg;base64,{}", base64(&out.stdout))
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

/// An id for a file in the pool: its name, lower case and plain, made unique among `taken`.
pub fn pool_id(path: &Path, taken: &[String]) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("clip")
        .to_lowercase();
    let plain: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let base = format!("m-{}", plain.trim_matches('-'));
    let mut id = base.clone();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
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

    #[test]
    fn pool_ids_are_plain_and_unique() {
        let p = Path::new("/videos/My Intro (final).mp4");
        assert_eq!(pool_id(p, &[]), "m-my-intro--final");
        assert_eq!(
            pool_id(p, &["m-my-intro--final".into()]),
            "m-my-intro--final-2"
        );
    }
}
