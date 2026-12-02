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
    let n = jiff::Zoned::now();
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
        _ => dirs::desktop_dir()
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

pub fn copy_to_clipboard(frame: &Frame) -> Result<()> {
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
}
