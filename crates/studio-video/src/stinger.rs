//! Stinger transitions: a short animation with its own alpha that plays over the switch. The
//! frames come from a numbered PNG sequence (PNG carries alpha; H.264 does not) or from a video
//! with an alpha channel (WebM VP9 with alpha, ProRes 4444), decoded through GStreamer.

use std::path::Path;

use studio_core::time::{Fps, Micros};

use crate::frame::Frame;
use crate::sources::{ImageSource, SourceError, VideoSource};

pub struct Stinger {
    frames: Vec<Frame>,
    pub fps: Fps,
}

impl Stinger {
    pub fn new(frames: Vec<Frame>, fps: Fps) -> Self {
        Stinger { frames, fps }
    }

    /// Load every `.png` in a folder, in file-name order.
    pub fn from_png_folder(dir: &Path, fps: Fps) -> Result<Self, SourceError> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| SourceError::Open(format!("{}: {e}", dir.display())))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")))
            .collect();
        names.sort();
        let mut frames = Vec::new();
        for p in names {
            let mut src = ImageSource::from_file(&p)?;
            frames.extend(src.poll(0));
        }
        if frames.is_empty() {
            return Err(SourceError::Open(format!(
                "no PNG frames in {}",
                dir.display()
            )));
        }
        Ok(Stinger { frames, fps })
    }

    /// Decode a video that carries alpha (WebM VP9 with alpha, ProRes 4444 in a `.mov`) through
    /// GStreamer, to frames with their transparency. `fps` is the stinger's playback rate. A file
    /// with no alpha channel decodes fully opaque; say so to the user when that is not wanted.
    pub fn from_video(path: &Path, fps: Fps) -> Result<Self, SourceError> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("snapeye-stinger-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir)
            .map_err(|e| SourceError::Open(format!("{}: {e}", dir.display())))?;
        let result = crate::gstmedia::decode_to_pngs(path, &dir)
            .map_err(SourceError::Open)
            .and_then(|()| Stinger::from_png_folder(&dir, fps));
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn duration_us(&self) -> Micros {
        self.fps.time_of(self.frames.len() as u64)
    }

    /// The picture `position` after the stinger started (the last one holds if it overruns).
    pub fn frame_at(&self, position: Micros) -> Option<&Frame> {
        let i = (self.fps.frame_at(position) as usize).min(self.frames.len().checked_sub(1)?);
        self.frames.get(i)
    }
}
