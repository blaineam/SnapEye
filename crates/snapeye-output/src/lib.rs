//! Turns a captured [`Frame`] into what the user asked for: an image file on
//! the Desktop or in a folder, or pixels on the clipboard.

use image::{ExtendedColorType, ImageEncoder};
use snapeye_core::{
    naming::{self, Stamp},
    settings::{Destination, ImageFormat},
    Error, Frame, Result, Settings,
};
use std::path::{Path, PathBuf};

/// Where a capture ended up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivered {
    File(PathBuf),
    Clipboard,
}

pub fn extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
    }
}

/// Encode a frame. JPEG drops alpha (it has none); PNG and WebP are lossless.
pub fn encode(frame: &Frame, format: ImageFormat) -> Result<Vec<u8>> {
    let rgba = frame.to_rgba();
    let mut out = Vec::new();
    let fail = |e: image::ImageError| Error::Backend(format!("could not encode image: {e}"));
    match format {
        ImageFormat::Png => image::codecs::png::PngEncoder::new(&mut out)
            .write_image(&rgba, frame.width, frame.height, ExtendedColorType::Rgba8)
            .map_err(fail)?,
        ImageFormat::Webp => image::codecs::webp::WebPEncoder::new_lossless(&mut out)
            .write_image(&rgba, frame.width, frame.height, ExtendedColorType::Rgba8)
            .map_err(fail)?,
        ImageFormat::Jpeg => {
            let rgb: Vec<u8> = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]])
                .collect();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)
                .write_image(&rgb, frame.width, frame.height, ExtendedColorType::Rgb8)
                .map_err(fail)?
        }
    }
    Ok(out)
}

pub fn stamp_now() -> Stamp {
    let n = jiff::ZonedDateTime::now();
    Stamp {
        year: i32::from(n.year()),
        month: n.month() as u32,
        day: n.day() as u32,
        hour: n.hour() as u32,
        minute: n.minute() as u32,
        second: n.second() as u32,
    }
}

/// The folder captures are saved into for these settings.
pub fn target_dir(settings: &Settings) -> Result<PathBuf> {
    match settings.destination {
        Destination::Folder => settings
            .folder
            .clone()
            .ok_or_else(|| Error::Backend("no save folder is set".into())),
        // Linux accounts without a configured Desktop (a minimal install, a kiosk) get ~/Desktop.
        _ => dirs::desktop_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join("Desktop")))
            .ok_or_else(|| Error::Backend("this account has no Desktop folder".into())),
    }
}

/// A fresh, never-before-used path for a new file of kind `ext` (for example a video),
/// named like Apple's, in the folder the settings point at. Nothing is created.
pub fn new_file_path(settings: &Settings, ext: &str) -> Result<PathBuf> {
    let dir = target_dir(settings)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| Error::Backend(format!("could not create {}: {e}", dir.display())))?;
    let name = naming::file_name("SnapEye", stamp_now(), ext);
    Ok(naming::unique_path(&dir, &name, |p| p.exists()))
}

/// Where the app keeps its settings: `<config dir>/SnapEye/settings.json`.
pub fn settings_path() -> Result<PathBuf> {
    // A portable copy (or a test) keeps its settings in a folder of its own choosing.
    if let Some(dir) = std::env::var_os("SNAPEYE_DATA_DIR") {
        return Ok(PathBuf::from(dir).join("settings.json"));
    }
    dirs::config_dir()
        .map(|d| d.join("SnapEye").join("settings.json"))
        .ok_or_else(|| Error::Backend("this account has no settings folder".into()))
}

/// Lay `over` on top of `base`, key by key, so a settings file written by an older version (with
/// fewer keys) still loads, and unknown keys from a newer one are ignored.
fn merge(base: &mut serde_json::Value, over: serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(b), serde_json::Value::Object(o)) => {
            for (k, v) in o {
                if let Some(slot) = b.get_mut(&k) {
                    merge(slot, v);
                }
            }
        }
        (slot, v) if std::mem::discriminant(slot) == std::mem::discriminant(&v) => *slot = v,
        // A different kind of value (say a number where a string belongs): keep the default.
        _ => {}
    }
}

/// Load settings from `path`. A missing file gives the defaults; a corrupt one is set aside as
/// `settings.json.bad` (so nothing the user wrote is lost) and the defaults are used.
pub fn load_settings_from(path: &Path) -> Settings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Settings::default();
    };
    let mut merged = serde_json::to_value(Settings::default()).expect("defaults serialise");
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(user) => merge(&mut merged, user),
        Err(_) => {
            let _ = std::fs::rename(path, path.with_extension("json.bad"));
            return Settings::default();
        }
    }
    // A value of the right kind but not a valid one (an unknown format name) falls back whole.
    serde_json::from_value(merged).unwrap_or_default()
}

pub fn load_settings() -> Settings {
    settings_path()
        .map(|p| load_settings_from(&p))
        .unwrap_or_default()
}

/// Save settings atomically: write a temporary file, then rename it into place.
pub fn save_settings_to(path: &Path, settings: &Settings) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| Error::Backend(format!("could not create {}: {e}", dir.display())))?;
    }
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| Error::Backend(format!("could not save settings: {e}")))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            Error::Backend(format!(
                "could not save settings to {}: {e}",
                path.display()
            ))
        })
}

pub fn save_settings(settings: &Settings) -> Result<()> {
    save_settings_to(&settings_path()?, settings)
}

/// Write `frame` into `dir` with the Apple-style name, never overwriting.
pub fn save_in(dir: &Path, frame: &Frame, format: ImageFormat, stamp: Stamp) -> Result<PathBuf> {
    let bytes = encode(frame, format)?;
    std::fs::create_dir_all(dir)
        .map_err(|e| Error::Backend(format!("could not create {}: {e}", dir.display())))?;
    let name = naming::file_name("SnapEye", stamp, extension(format));
    // create_new makes the check-and-create atomic, so two captures in the
    // same second can't clobber each other.
    for attempt in 0..1000u32 {
        let path = if attempt == 0 {
            dir.join(&name)
        } else {
            naming::unique_path(dir, &name, |p| p.exists())
        };
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(&bytes).map_err(|e| {
                    Error::Backend(format!("could not write {}: {e}", path.display()))
                })?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(Error::Backend(format!(
                    "could not create {}: {e}",
                    path.display()
                )))
            }
        }
    }
    Err(Error::Backend("could not find a free file name".into()))
}

/// On Linux a clipboard only lives as long as the program that owns it, so a short-lived command
/// hands the picture to `wl-copy` or `xclip`, which stay behind to serve it. Returns false if
/// neither is installed or both failed, so the caller can fall back to owning it directly.
#[cfg(target_os = "linux")]
fn copy_with_helper(frame: &Frame) -> bool {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let Ok(png) = encode(frame, snapeye_core::settings::ImageFormat::Png) else {
        return false;
    };
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    let mut helpers: Vec<(&str, &[&str])> = Vec::new();
    if set("WAYLAND_DISPLAY") {
        helpers.push(("wl-copy", &["--type", "image/png"]));
    }
    if set("DISPLAY") {
        helpers.push((
            "xclip",
            &["-selection", "clipboard", "-t", "image/png", "-i"],
        ));
    }
    for (cmd, args) in helpers {
        let Ok(mut child) = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        let wrote = child
            .stdin
            .take()
            .is_some_and(|mut i| i.write_all(&png).is_ok());
        if wrote && child.wait().is_ok_and(|s| s.success()) {
            return true;
        }
    }
    false
}

pub fn copy_to_clipboard(frame: &Frame) -> Result<()> {
    #[cfg(target_os = "linux")]
    if copy_with_helper(frame) {
        return Ok(());
    }
    let mut clipboard = arboard::Clipboard::new()
        .map_err(|e| Error::Backend(format!("clipboard unavailable: {e}")))?;
    clipboard
        .set_image(arboard::ImageData {
            width: frame.width as usize,
            height: frame.height as usize,
            bytes: frame.to_rgba().into(),
        })
        .map_err(|e| Error::Backend(format!("could not copy to the clipboard: {e}")))
}

/// Read an image file (PNG, JPEG or WebP) as a frame.
pub fn load_image(path: &Path) -> Result<Frame> {
    let img = image::open(path)
        .map_err(|e| Error::Backend(format!("could not open {}: {e}", path.display())))?
        .to_rgba8();
    let (width, height) = img.dimensions();
    Ok(Frame {
        width,
        height,
        format: snapeye_core::PixelFormat::Rgba8,
        stride: width as usize * 4,
        data: img.into_raw(),
        pts_us: 0,
    })
}

/// Save an edited copy of `original` next to it, named `<name><suffix>.<ext>` and never
/// overwriting a file. `dir` is used when the original is not a file (a capture that only went
/// to the clipboard).
pub fn save_edited(
    original: Option<&Path>,
    dir: &Path,
    suffix: &str,
    frame: &Frame,
    format: ImageFormat,
) -> Result<PathBuf> {
    let (folder, base) = match original.and_then(|p| Some((p.parent()?, p.file_name()?))) {
        Some((d, n)) => (d.to_path_buf(), n.to_string_lossy().into_owned()),
        None => (
            dir.to_path_buf(),
            naming::file_name("SnapEye", stamp_now(), extension(format)),
        ),
    };
    let wanted = format!(
        "{}.{}",
        base.rsplit_once('.').map_or(base.as_str(), |(s, _)| s),
        extension(format)
    );
    std::fs::create_dir_all(&folder)
        .map_err(|e| Error::Backend(format!("could not create {}: {e}", folder.display())))?;
    let bytes = encode(frame, format)?;
    let name = naming::suffixed_name(&wanted, suffix, |n| folder.join(n).exists());
    let path = folder.join(name);
    std::fs::write(&path, bytes)
        .map_err(|e| Error::Backend(format!("could not write {}: {e}", path.display())))?;
    Ok(path)
}

/// Do what the settings say with a finished capture.
pub fn deliver(frame: &Frame, settings: &Settings) -> Result<Delivered> {
    match settings.destination {
        Destination::Clipboard => {
            copy_to_clipboard(frame)?;
            Ok(Delivered::Clipboard)
        }
        Destination::Desktop | Destination::Folder => {
            let dir = target_dir(settings)?;
            save_in(&dir, frame, settings.image_format, stamp_now()).map(Delivered::File)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapeye_core::PixelFormat;

    fn frame() -> Frame {
        let mut f = Frame::black(3, 2, PixelFormat::Bgra8, 0);
        // Pixel (0,0): BGRA blue=10, green=20, red=30.
        f.data[0..4].copy_from_slice(&[10, 20, 30, 255]);
        f
    }

    fn stamp() -> Stamp {
        Stamp {
            year: 2026,
            month: 12,
            day: 2,
            hour: 14,
            minute: 3,
            second: 9,
        }
    }

    #[test]
    fn png_roundtrips_with_correct_colours() {
        let bytes = encode(&frame(), ImageFormat::Png).unwrap();
        let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!(img.dimensions(), (3, 2));
        assert_eq!(img.get_pixel(0, 0).0, [30, 20, 10, 255], "BGRA became RGBA");
    }

    #[test]
    fn jpeg_and_webp_encode() {
        for fmt in [ImageFormat::Jpeg, ImageFormat::Webp] {
            let bytes = encode(&frame(), fmt).unwrap();
            assert!(bytes.len() > 20, "{fmt:?}");
        }
    }

    #[test]
    fn saves_with_apple_style_name_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let a = save_in(dir.path(), &frame(), ImageFormat::Png, stamp()).unwrap();
        let b = save_in(dir.path(), &frame(), ImageFormat::Png, stamp()).unwrap();
        assert_eq!(a.file_name().unwrap(), "SnapEye 2026-12-02 at 14.03.09.png");
        assert_ne!(a, b);
        assert!(a.exists() && b.exists());
    }

    #[test]
    fn settings_round_trip_and_survive_upgrades() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(load_settings_from(&path).video.fps, 60, "no file: defaults");

        let mut s = Settings::default();
        s.video.fps = 30;
        s.destination = Destination::Clipboard;
        save_settings_to(&path, &s).unwrap();
        let back = load_settings_from(&path);
        assert_eq!(
            (back.video.fps, back.destination),
            (30, Destination::Clipboard)
        );

        // An older file with fewer keys, and a key from the future, both still load.
        std::fs::write(
            &path,
            r#"{"video": {"fps": 24}, "from_the_future": {"x": 1}}"#,
        )
        .unwrap();
        let old = load_settings_from(&path);
        assert_eq!(old.video.fps, 24);
        assert_eq!(
            old.hotkeys.region.to_string(),
            "Ctrl+Shift+4",
            "missing keys keep defaults"
        );
        // A wrong kind of value for one key falls back for that key only.
        std::fs::write(&path, r#"{"video": {"fps": "fast", "show_cursor": false}}"#).unwrap();
        let odd = load_settings_from(&path);
        assert_eq!(odd.video.fps, 60);
        assert!(!odd.video.show_cursor);
    }

    #[test]
    fn a_corrupt_settings_file_is_set_aside_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{ this is not json").unwrap();
        assert_eq!(load_settings_from(&path).video.fps, 60);
        assert!(!path.exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("settings.json.bad")).unwrap(),
            "{ this is not json"
        );
    }

    #[test]
    fn folder_destination_requires_a_folder() {
        let none = Settings {
            destination: Destination::Folder,
            ..Settings::default()
        };
        assert!(target_dir(&none).is_err());
        let some = Settings {
            folder: Some(PathBuf::from("/x")),
            ..none
        };
        assert_eq!(target_dir(&some).unwrap(), PathBuf::from("/x"));
    }

    #[test]
    fn edited_copies_sit_next_to_the_original_and_never_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let orig = dir.path().join("Shot.png");
        let f = frame();
        std::fs::write(&orig, encode(&f, ImageFormat::Png).unwrap()).unwrap();
        let a = save_edited(Some(&orig), dir.path(), " markup", &f, ImageFormat::Png).unwrap();
        assert_eq!(a.file_name().unwrap(), "Shot markup.png");
        let b = save_edited(Some(&orig), dir.path(), " markup", &f, ImageFormat::Png).unwrap();
        assert_eq!(b.file_name().unwrap(), "Shot markup 2.png");
        let c = save_edited(Some(&a), dir.path(), " markup", &f, ImageFormat::Jpeg).unwrap();
        assert_eq!(
            c.file_name().unwrap(),
            "Shot markup.jpg",
            "a different format is a different name"
        );
        let d = save_edited(None, dir.path(), " markup", &f, ImageFormat::Png).unwrap();
        assert!(d
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("SnapEye "));
        assert!(d
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with(" markup.png"));
    }

    #[test]
    fn images_load_with_the_right_colours() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.png");
        std::fs::write(&p, encode(&frame(), ImageFormat::Png).unwrap()).unwrap();
        let g = load_image(&p).unwrap();
        assert_eq!((g.width, g.height), (3, 2));
        assert_eq!(g.to_rgba()[0..4], [30, 20, 10, 255]);
        assert!(load_image(&dir.path().join("missing.png")).is_err());
    }
}
