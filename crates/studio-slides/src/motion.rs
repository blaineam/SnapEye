//! Motion backgrounds: a looping animation behind the text. The model only names a source; a
//! [`MotionSource`] turns "ms since the slide appeared" into a picture. Animated GIF and APNG decode here
//! (pure Rust); a video file is played by the platform's decoder through an adapter that implements the
//! same trait (see `studio-slides-out`).

use crate::frame::Frame;
use std::sync::Arc;

#[derive(Debug, thiserror::Error)]
pub enum MotionError {
    #[error("not a GIF or animated PNG: {0}")]
    NotAnimated(String),
    #[error("the animation has no pictures")]
    Empty,
    #[error("{0} needs the platform's video player, which the host app provides")]
    NeedsVideoPlayer(String),
}

pub trait MotionSource: Send + Sync {
    /// The picture to show `ms` after the slide appeared; the source loops.
    fn frame_at(&self, ms: i64) -> Option<Arc<Frame>>;
    /// One pass, in ms (0 when unknown).
    fn duration_ms(&self) -> i64;
}

/// A short animation held in memory.
pub struct MotionClip {
    frames: Vec<(Arc<Frame>, i64)>,
    total: i64,
}

impl MotionClip {
    /// Frames and how long each stays up (a zero or tiny delay is raised to 20 ms, as browsers do).
    pub fn from_frames(frames: Vec<(Frame, u32)>) -> Result<MotionClip, MotionError> {
        if frames.is_empty() {
            return Err(MotionError::Empty);
        }
        let frames: Vec<(Arc<Frame>, i64)> = frames
            .into_iter()
            .map(|(f, ms)| (Arc::new(f), (ms.max(20)) as i64))
            .collect();
        let total = frames.iter().map(|f| f.1).sum();
        Ok(MotionClip { frames, total })
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

impl MotionSource for MotionClip {
    fn frame_at(&self, ms: i64) -> Option<Arc<Frame>> {
        let mut t = ms.max(0) % self.total.max(1);
        for (f, d) in &self.frames {
            if t < *d {
                return Some(f.clone());
            }
            t -= d;
        }
        self.frames.last().map(|f| f.0.clone())
    }
    fn duration_ms(&self) -> i64 {
        self.total
    }
}

fn from_decoded(frames: image::Frames<'_>) -> Result<MotionClip, MotionError> {
    let mut out = Vec::new();
    for f in frames {
        let f = f.map_err(|e| MotionError::NotAnimated(e.to_string()))?;
        let (num, den) = f.delay().numer_denom_ms();
        let ms = (num as f64 / den.max(1) as f64).round() as u32;
        let img = f.into_buffer();
        out.push((
            Frame {
                width: img.width(),
                height: img.height(),
                rgba: img.into_raw(),
            },
            ms,
        ));
    }
    MotionClip::from_frames(out)
}

/// Decode an animated GIF or APNG. Anything else is an error (a still picture is a normal image
/// background; a video goes through the platform player).
pub fn decode_animation(bytes: &[u8]) -> Result<MotionClip, MotionError> {
    use image::AnimationDecoder;
    if bytes.starts_with(b"GIF8") {
        let dec = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes))
            .map_err(|e| MotionError::NotAnimated(e.to_string()))?;
        return from_decoded(dec.into_frames());
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let dec = image::codecs::png::PngDecoder::new(std::io::Cursor::new(bytes))
            .map_err(|e| MotionError::NotAnimated(e.to_string()))?;
        if !dec.is_apng().unwrap_or(false) {
            return Err(MotionError::NotAnimated("a still PNG".into()));
        }
        let apng = dec
            .apng()
            .map_err(|e| MotionError::NotAnimated(e.to_string()))?;
        return from_decoded(apng.into_frames());
    }
    Err(MotionError::NotAnimated("unknown format".into()))
}

/// Load the animation a `Background::Motion { source }` names, from a file. Video formats are for the
/// host's player and say so.
pub fn load_motion_file(path: &std::path::Path) -> Result<MotionClip, MotionError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "gif" | "png" | "apng" => {
            let bytes = std::fs::read(path).map_err(|e| MotionError::NotAnimated(e.to_string()))?;
            decode_animation(&bytes)
        }
        "mp4" | "m4v" | "mov" | "webm" | "mkv" => Err(MotionError::NeedsVideoPlayer(ext)),
        other => Err(MotionError::NotAnimated(format!(".{other}"))),
    }
}
