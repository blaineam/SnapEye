//! Clip decoders on Windows: Media Foundation source readers (any file Windows can decode:
//! H.264, HEVC, VP9 with the codec pack, MP4/MOV/WebM...), pictures turned by their metadata.

use std::path::Path;

use snapeye_platform::studio_win as w;

use crate::clip::{AudioDecoder, ClipInfo, ClipParts, VideoDecoder};
use crate::frame::Frame;
use crate::sources::SourceError;
use studio_core::time::Micros;

fn us(t: i64) -> Micros {
    (t.max(0) / 10) as Micros
}

struct WinVideo(w::ClipVideoReader);

impl VideoDecoder for WinVideo {
    fn seek(&mut self, to_us: Micros) {
        let _ = self.0.seek(to_us as i64 * 10);
    }

    fn next(&mut self) -> Option<Frame> {
        let (width, height, mut px, ts) = self.0.read_next().ok()??;
        // Media Foundation gives BGRA; frames are RGBA.
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        Some(Frame::new(width, height, px, us(ts)))
    }
}

struct WinAudio {
    r: w::ClipAudioReader,
    /// Frames to throw away after a seek (the reader lands on a packet before the target).
    skip: u64,
    pending_from: Option<u64>,
}

impl AudioDecoder for WinAudio {
    fn seek(&mut self, frame: u64) {
        let _ = self.r.seek((frame as u128 * 10_000_000 / 48_000) as i64);
        self.skip = 0;
        self.pending_from = Some(frame);
    }

    fn next(&mut self) -> Option<Vec<f32>> {
        loop {
            let (mut s, ts) = self.r.read_next().ok()??;
            if let Some(target) = self.pending_from.take() {
                let at = (ts.max(0) as u128 * 48_000 / 10_000_000) as u64;
                self.skip = target.saturating_sub(at);
            }
            let drop = (self.skip as usize).min(s.len() / 2);
            self.skip -= drop as u64;
            s.drain(..drop * 2);
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
}

/// Said when Windows opens the file but has nothing to decode its picture with. H.264 is built
/// into Windows; the "N" editions get it from the Media Feature Pack.
const NO_DECODER: &str = "Windows has no decoder for the video in this file. H.264 is part of Windows (on an N edition, add the Media Feature Pack in Settings, Apps, Optional features); HEVC, AV1 and VP9 need their video extensions from the Microsoft Store.";

pub fn open(path: &Path) -> Result<ClipParts, SourceError> {
    let f = w::clip_facts(path).map_err(|e| SourceError::Open(e.to_string()))?;
    let info = ClipInfo {
        duration_us: us(f.duration_100ns),
        width: f.width,
        height: f.height,
        fps: f.fps,
        has_video: f.has_video,
        has_audio: f.has_audio,
        rotation: f.rotation,
    };
    let video = if f.has_video {
        let r = w::ClipVideoReader::open(path, f.rotation).map_err(|e| {
            let text = e.to_string();
            if text.contains(w::NO_DECODABLE_VIDEO) {
                SourceError::Missing(NO_DECODER.into())
            } else {
                SourceError::Open(text)
            }
        })?;
        Some(Box::new(WinVideo(r)) as Box<dyn VideoDecoder>)
    } else {
        None
    };
    let audio = if f.has_audio {
        let r = w::ClipAudioReader::open(path).map_err(|e| SourceError::Open(e.to_string()))?;
        Some(Box::new(WinAudio {
            r,
            skip: 0,
            pending_from: None,
        }) as Box<dyn AudioDecoder>)
    } else {
        None
    };
    Ok(ClipParts { info, video, audio })
}

/// One picture of a clip (for the media pool), at most `max_w` wide.
pub fn thumbnail(path: &Path, at_us: Micros, max_w: u32) -> Result<Frame, SourceError> {
    let parts = open(path)?;
    let mut v = parts
        .video
        .ok_or_else(|| SourceError::Open("the clip has no picture".into()))?;
    v.seek(at_us.min(parts.info.duration_us.saturating_sub(1)));
    let f = v
        .next()
        .ok_or_else(|| SourceError::Open("no picture at that time".into()))?;
    Ok(if f.width > max_w {
        let h = (f.height as f32 * max_w as f32 / f.width as f32)
            .round()
            .max(1.0) as u32;
        f.scaled(max_w, h)
    } else {
        f
    })
}
