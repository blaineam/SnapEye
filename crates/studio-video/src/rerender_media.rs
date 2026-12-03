//! Media clips in a re-render: a video file played on a cue shows in the program from the clip's
//! own file, not from the recording's ISO files, so a re-render decodes it again and follows the
//! clip events the edit list kept (`EditList::media_at`: play, pause, seek, stop, ended).
//! The clip's sound is already in the recorded program audio.

use std::path::Path;

use studio_core::edit::EditList;
use studio_core::media::OnEnd;
use studio_core::project::Project;
use studio_core::scene::SourceKind;
use studio_core::time::Micros;

use crate::clip::VideoDecoder;
use crate::frame::Frame;

/// Opens a clip's pictures: the platform's decoder, or a test's.
pub type OpenMedia = Box<dyn Fn(&Path) -> Option<(Box<dyn VideoDecoder>, Micros)> + Send + Sync>;

/// The platform's decoder; the file's duration comes with it.
pub fn platform_media() -> OpenMedia {
    Box::new(|p| {
        let parts = crate::clip::open_parts(p).ok()?;
        let d = parts.info.duration_us;
        parts.video.map(|v| (v, d))
    })
}

/// One media source being re-rendered.
pub struct MediaReel {
    id: String,
    looped: bool,
    from: Micros,
    to: Micros,
    black_at_end: bool,
    dec: Box<dyn VideoDecoder>,
    /// The picture at or before the last position asked for, and the one after it.
    cur: Option<Frame>,
    ahead: Option<Frame>,
    done: bool,
    black: Option<Frame>,
}

impl MediaReel {
    /// A reel for every media source of the project whose file opens (one that does not is left
    /// out: the program shows what it shows, there is no picture to bring back).
    pub fn for_project(project: &Project, open: &OpenMedia) -> Vec<MediaReel> {
        let mut out = Vec::new();
        for s in &project.sources {
            let SourceKind::Media {
                path,
                looped,
                start_at_us,
                end_at_us,
                on_end,
                ..
            } = &s.kind
            else {
                continue;
            };
            let Some((dec, file_len)) = open(Path::new(path)) else {
                continue;
            };
            let to = end_at_us.unwrap_or(file_len).min(file_len.max(1));
            out.push(MediaReel {
                id: s.id.clone(),
                looped: *looped,
                from: *start_at_us,
                to: to.max(*start_at_us + 1),
                black_at_end: *on_end == OnEnd::Black,
                dec,
                cur: None,
                ahead: None,
                done: false,
                black: None,
            });
        }
        out
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The picture this clip shows in the program at program time `t`, or `None` when it shows
    /// nothing new (it never played by then, or is stopped).
    pub fn picture_at(&mut self, edit: &EditList, t: Micros) -> Option<Frame> {
        let (state, pos, _vol) = edit.media_at(&self.id, t)?;
        if state == "idle" {
            return None;
        }
        let span = self.to - self.from;
        let p = if self.looped {
            self.from + (pos.saturating_sub(self.from)) % span
        } else {
            pos.clamp(self.from, self.to.saturating_sub(1))
        };
        let f = self.frame_at(p)?;
        if state == "ended" && self.black_at_end {
            let b = self.black.get_or_insert_with(|| {
                Frame::new(
                    f.width,
                    f.height,
                    [0u8, 0, 0, 255].repeat((f.width * f.height) as usize),
                    0,
                )
            });
            let mut b = b.clone();
            b.pts = f.pts;
            return Some(b);
        }
        Some(f)
    }

    /// The picture at clip position `p`: decode forward when it is ahead, restart there when it
    /// went back.
    fn frame_at(&mut self, p: Micros) -> Option<Frame> {
        if self.cur.as_ref().is_some_and(|c| c.pts > p) || (self.cur.is_none() && !self.done) {
            if self.cur.is_some() || self.ahead.is_some() {
                self.dec.seek(p);
                self.cur = None;
                self.ahead = None;
                self.done = false;
            } else if p > 0 {
                self.dec.seek(p);
            }
        }
        // A jump far past what is decoded is cheaper as a seek than as decoding every picture.
        if let Some(c) = &self.cur {
            if p > c.pts + 2_000_000 {
                self.dec.seek(p);
                self.cur = None;
                self.ahead = None;
                self.done = false;
            }
        }
        loop {
            if self.ahead.is_none() && !self.done {
                self.ahead = self.dec.next();
                self.done = self.ahead.is_none();
            }
            match self.ahead.take() {
                Some(f) if f.pts <= p => self.cur = Some(f),
                Some(f) => {
                    self.ahead = Some(f);
                    break;
                }
                None => break,
            }
        }
        if self.cur.is_none() {
            self.cur = self.ahead.clone();
        }
        self.cur.clone()
    }
}
