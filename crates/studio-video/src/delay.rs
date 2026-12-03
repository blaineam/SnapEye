//! The program delay buffer: hold the program picture for a set time (5 to 30 seconds) so the
//! auto-director can look ahead of what the audience sees.
//!
//! Frames are kept as compressed segments through a [`SegmentCodec`] (a hardware H.264 encoder on
//! a real machine; the software codecs below elsewhere), and the whole buffer is held to a byte
//! budget. When the budget is reached the *oldest* frames are dropped and the delay shortens,
//! never the memory use growing, and an event says so.

use std::collections::VecDeque;

use studio_core::time::Micros;

use crate::frame::Frame;

#[derive(Debug, thiserror::Error)]
pub enum DelayError {
    #[error("the segment codec failed: {0}")]
    Codec(String),
    #[error("frames must arrive in time order ({0} µs came after {1} µs)")]
    OutOfOrder(Micros, Micros),
}

/// Compresses a short run of frames into bytes and back.
pub trait SegmentCodec: Send {
    fn name(&self) -> &str;
    fn encode(&mut self, frames: &[Frame]) -> Result<Vec<u8>, DelayError>;
    fn decode(&mut self, data: &[u8]) -> Result<Vec<Frame>, DelayError>;
}

/// No compression. Only for tests of the buffer's own bookkeeping.
pub struct RawCodec;

fn put_u32(v: &mut Vec<u8>, n: u32) {
    v.extend_from_slice(&n.to_le_bytes());
}
fn get_u32(d: &[u8], at: &mut usize) -> Result<u32, DelayError> {
    let b = d
        .get(*at..*at + 4)
        .ok_or_else(|| DelayError::Codec("truncated".into()))?;
    *at += 4;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn put_u64(v: &mut Vec<u8>, n: u64) {
    v.extend_from_slice(&n.to_le_bytes());
}
fn get_u64(d: &[u8], at: &mut usize) -> Result<u64, DelayError> {
    let lo = u64::from(get_u32(d, at)?);
    let hi = u64::from(get_u32(d, at)?);
    Ok(lo | hi << 32)
}

impl SegmentCodec for RawCodec {
    fn name(&self) -> &str {
        "raw"
    }
    fn encode(&mut self, frames: &[Frame]) -> Result<Vec<u8>, DelayError> {
        let mut v = Vec::new();
        put_u32(&mut v, frames.len() as u32);
        for f in frames {
            put_u32(&mut v, f.width);
            put_u32(&mut v, f.height);
            put_u64(&mut v, f.pts);
            v.extend_from_slice(&f.rgba);
        }
        Ok(v)
    }
    fn decode(&mut self, d: &[u8]) -> Result<Vec<Frame>, DelayError> {
        let mut at = 0;
        let n = get_u32(d, &mut at)?;
        let mut out = Vec::new();
        for _ in 0..n {
            let (w, h) = (get_u32(d, &mut at)?, get_u32(d, &mut at)?);
            let pts = get_u64(d, &mut at)?;
            let len = w as usize * h as usize * 4;
            let px = d
                .get(at..at + len)
                .ok_or_else(|| DelayError::Codec("truncated".into()))?;
            at += len;
            out.push(Frame::new(w, h, px.to_vec(), pts));
        }
        Ok(out)
    }
}

/// A lossless software codec: each frame is stored as the difference from the one before it,
/// run-length coded. Flat colours, slides and still scenes shrink to almost nothing; noisy camera
/// pictures do not shrink, which is what the hardware codec is for. It exists so the delay works
/// (within a budget) on a machine with no hardware encoder, and as the reference for tests.
pub struct DeltaRleCodec;

impl SegmentCodec for DeltaRleCodec {
    fn name(&self) -> &str {
        "delta-rle"
    }
    fn encode(&mut self, frames: &[Frame]) -> Result<Vec<u8>, DelayError> {
        let mut v = Vec::new();
        put_u32(&mut v, frames.len() as u32);
        let mut prev: Option<&Frame> = None;
        for f in frames {
            put_u32(&mut v, f.width);
            put_u32(&mut v, f.height);
            put_u64(&mut v, f.pts);
            let same = prev.filter(|p| (p.width, p.height) == (f.width, f.height));
            // Runs of (count, 4 bytes) over the byte difference to the previous frame.
            let mut i = 0;
            let px = f.rgba.as_chunks::<4>().0;
            let diff = |i: usize| -> [u8; 4] {
                let cur = px[i];
                match same {
                    Some(p) => {
                        let q = p.rgba.as_chunks::<4>().0[i];
                        [
                            cur[0].wrapping_sub(q[0]),
                            cur[1].wrapping_sub(q[1]),
                            cur[2].wrapping_sub(q[2]),
                            cur[3].wrapping_sub(q[3]),
                        ]
                    }
                    None => cur,
                }
            };
            let mut runs = Vec::new();
            while i < px.len() {
                let d = diff(i);
                let mut n = 1usize;
                while i + n < px.len() && n < u32::MAX as usize && diff(i + n) == d {
                    n += 1;
                }
                put_u32(&mut runs, n as u32);
                runs.extend_from_slice(&d);
                i += n;
            }
            put_u32(&mut v, runs.len() as u32);
            v.extend_from_slice(&runs);
            prev = Some(f);
        }
        Ok(v)
    }
    fn decode(&mut self, d: &[u8]) -> Result<Vec<Frame>, DelayError> {
        let mut at = 0;
        let n = get_u32(d, &mut at)?;
        let mut out: Vec<Frame> = Vec::new();
        for _ in 0..n {
            let (w, h) = (get_u32(d, &mut at)?, get_u32(d, &mut at)?);
            let pts = get_u64(d, &mut at)?;
            let rl = get_u32(d, &mut at)? as usize;
            let runs = d
                .get(at..at + rl)
                .ok_or_else(|| DelayError::Codec("truncated".into()))?;
            at += rl;
            let total = w as usize * h as usize;
            let prev = out.last().filter(|p| (p.width, p.height) == (w, h));
            let mut rgba = Vec::with_capacity(total * 4);
            let mut r = 0;
            while r < runs.len() {
                let cnt = get_u32(runs, &mut r)? as usize;
                let dv = runs
                    .get(r..r + 4)
                    .ok_or_else(|| DelayError::Codec("truncated".into()))?;
                r += 4;
                for _ in 0..cnt {
                    let i = rgba.len() / 4;
                    match prev {
                        Some(p) => {
                            let q = p.rgba.as_chunks::<4>().0[i];
                            rgba.extend_from_slice(&[
                                q[0].wrapping_add(dv[0]),
                                q[1].wrapping_add(dv[1]),
                                q[2].wrapping_add(dv[2]),
                                q[3].wrapping_add(dv[3]),
                            ]);
                        }
                        None => rgba.extend_from_slice(dv),
                    }
                }
            }
            if rgba.len() != total * 4 {
                return Err(DelayError::Codec("wrong picture size".into()));
            }
            out.push(Frame::new(w, h, rgba, pts));
        }
        Ok(out)
    }
}

struct Segment {
    first_pts: Micros,
    frames: usize,
    data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DelayEvent {
    /// The byte budget was reached; the oldest picture was dropped and the delay is now this.
    Shrunk { effective_delay_us: Micros },
}

pub struct DelayBuffer {
    delay_us: Micros,
    budget: usize,
    group: usize,
    codec: Box<dyn SegmentCodec>,
    open: Vec<Frame>,
    segments: VecDeque<Segment>,
    play: VecDeque<Frame>,
    last_pts: Option<Micros>,
    /// Pictures at or before this time were dropped to stay in budget.
    floor_pts: Micros,
    last_out: Option<Micros>,
    events: Vec<DelayEvent>,
}

/// The longest delay the buffer accepts.
pub const MAX_DELAY_US: Micros = 30_000_000;

impl DelayBuffer {
    /// `group` is how many frames are collected raw before being compressed as one segment.
    pub fn new(
        delay_us: Micros,
        budget_bytes: usize,
        group: usize,
        codec: Box<dyn SegmentCodec>,
    ) -> Self {
        DelayBuffer {
            delay_us: delay_us.min(MAX_DELAY_US),
            budget: budget_bytes,
            group: group.max(1),
            codec,
            open: Vec::new(),
            segments: VecDeque::new(),
            play: VecDeque::new(),
            last_pts: None,
            floor_pts: 0,
            last_out: None,
            events: Vec::new(),
        }
    }

    pub fn delay_us(&self) -> Micros {
        self.delay_us
    }

    pub fn set_delay(&mut self, us: Micros) {
        self.delay_us = us.min(MAX_DELAY_US);
    }

    pub fn codec_name(&self) -> &str {
        self.codec.name()
    }

    /// Memory held right now: compressed segments plus the raw frames waiting to be compressed
    /// or just decoded for playback.
    pub fn bytes_used(&self) -> usize {
        self.segments.iter().map(|s| s.data.len()).sum::<usize>()
            + self.open.iter().map(|f| f.rgba.len()).sum::<usize>()
            + self.play.iter().map(|f| f.rgba.len()).sum::<usize>()
    }

    pub fn take_events(&mut self) -> Vec<DelayEvent> {
        std::mem::take(&mut self.events)
    }

    /// The span of time currently held (newest minus oldest picture).
    pub fn held_span_us(&self) -> Micros {
        let oldest = self
            .play
            .front()
            .map(|f| f.pts)
            .or(self.segments.front().map(|s| s.first_pts))
            .or(self.open.first().map(|f| f.pts));
        match (oldest, self.last_pts) {
            (Some(o), Some(n)) => n.saturating_sub(o),
            _ => 0,
        }
    }

    pub fn push(&mut self, f: Frame) -> Result<(), DelayError> {
        if let Some(last) = self.last_pts {
            if f.pts < last {
                return Err(DelayError::OutOfOrder(f.pts, last));
            }
        }
        self.last_pts = Some(f.pts);
        self.open.push(f);
        if self.open.len() >= self.group {
            let seg = std::mem::take(&mut self.open);
            let data = self.codec.encode(&seg)?;
            self.segments.push_back(Segment {
                first_pts: seg[0].pts,
                frames: seg.len(),
                data,
            });
        }
        self.enforce_budget();
        Ok(())
    }

    fn enforce_budget(&mut self) {
        let mut shrunk = false;
        while self.bytes_used() > self.budget {
            if let Some(f) = self.play.pop_front() {
                self.floor_pts = self.floor_pts.max(f.pts);
            } else if let Some(s) = self.segments.pop_front() {
                // Everything in the segment is gone; the next one starts after it.
                let next = self
                    .segments
                    .front()
                    .map(|n| n.first_pts)
                    .or(self.open.first().map(|f| f.pts))
                    .unwrap_or(s.first_pts);
                self.floor_pts = self.floor_pts.max(next.saturating_sub(1));
                let _ = s.frames;
            } else if self.open.len() > 1 {
                let f = self.open.remove(0);
                self.floor_pts = self.floor_pts.max(f.pts);
            } else {
                break; // one picture alone is over budget: nothing more can be dropped
            }
            shrunk = true;
        }
        if shrunk {
            self.events.push(DelayEvent::Shrunk {
                effective_delay_us: self.held_span_us().min(self.delay_us),
            });
        }
    }

    fn fill_play(&mut self, target: Micros) -> Result<(), DelayError> {
        while self.play.back().is_none_or(|f| f.pts < target) {
            if let Some(seg) = self.segments.pop_front() {
                for f in self.codec.decode(&seg.data)? {
                    self.play.push_back(f);
                }
            } else if !self.open.is_empty() {
                // Not yet compressed: due frames come straight out of the raw queue.
                for f in self.open.drain(..) {
                    self.play.push_back(f);
                }
            } else {
                break;
            }
        }
        Ok(())
    }

    /// The picture the audience should see at `now`: the newest one stamped at or before
    /// `now - delay`. `None` until the delay has elapsed, and `None` when nothing new is due.
    pub fn pop(&mut self, now: Micros) -> Result<Option<Frame>, DelayError> {
        let Some(target) = now.checked_sub(self.delay_us) else {
            return Ok(None);
        };
        self.fill_play(target)?;
        let mut out = None;
        while self.play.front().is_some_and(|f| f.pts <= target) {
            out = self.play.pop_front();
        }
        match out {
            Some(f) if self.last_out.is_none_or(|l| f.pts > l) => {
                self.last_out = Some(f.pts);
                Ok(Some(f))
            }
            _ => Ok(None),
        }
    }
}
