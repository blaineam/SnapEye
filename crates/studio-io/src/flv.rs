//! A crash-tolerant local backup: the program written as an FLV file (H.264 + AAC). FLV is
//! append-only with no index to finish, so a file from a computer that lost power still plays up
//! to the last frame, and it carries exactly the packets sent to the stream (so the two agree).

use crate::stream::Packet;
use std::io::{self, Write};

pub struct FlvWriter<W: Write> {
    w: W,
}

impl<W: Write> FlvWriter<W> {
    pub fn new(mut w: W) -> io::Result<Self> {
        w.write_all(&[b'F', b'L', b'V', 1, 0b0000_0101, 0, 0, 0, 9, 0, 0, 0, 0])?;
        Ok(Self { w })
    }

    fn tag(&mut self, kind: u8, ts: u32, body: &[u8]) -> io::Result<()> {
        let mut h = Vec::with_capacity(11 + body.len() + 4);
        h.push(kind);
        h.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        h.extend_from_slice(&ts.to_be_bytes()[1..]);
        h.push((ts >> 24) as u8);
        h.extend_from_slice(&[0, 0, 0]);
        h.extend_from_slice(body);
        h.extend_from_slice(&(11 + body.len() as u32).to_be_bytes());
        self.w.write_all(&h)
    }

    pub fn write_packet(&mut self, p: &Packet) -> io::Result<()> {
        match p {
            Packet::VideoConfig { sps, pps } => {
                let mut b = vec![0x17, 0, 0, 0, 0];
                b.extend_from_slice(&crate::avc::avc_config(sps, pps));
                self.tag(9, 0, &b)
            }
            Packet::Video { pts_ms, key, avcc } => {
                let mut b = vec![if *key { 0x17 } else { 0x27 }, 1, 0, 0, 0];
                b.extend_from_slice(avcc);
                self.tag(9, *pts_ms, &b)
            }
            Packet::AudioConfig { asc } => {
                let mut b = vec![0xAF, 0];
                b.extend_from_slice(asc);
                self.tag(8, 0, &b)
            }
            Packet::Audio { pts_ms, aac } => {
                let mut b = vec![0xAF, 1];
                b.extend_from_slice(aac);
                self.tag(8, *pts_ms, &b)
            }
        }
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.w.flush()
    }
}

/// Count and describe the tags of an FLV file (used by tests and by the "is the backup sane"
/// check shown after a stream).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FlvSummary {
    pub video_frames: usize,
    pub keyframes: usize,
    pub audio_frames: usize,
    pub video_timestamps: Vec<u32>,
    pub has_video_config: bool,
    pub has_audio_config: bool,
}

pub fn summarize(data: &[u8]) -> Option<FlvSummary> {
    if data.get(..3)? != b"FLV" {
        return None;
    }
    let mut pos = 9 + 4;
    let mut s = FlvSummary::default();
    while pos + 11 <= data.len() {
        let kind = data[pos];
        let len = u32::from_be_bytes([0, data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let ts = u32::from_be_bytes([data[pos + 7], data[pos + 4], data[pos + 5], data[pos + 6]]);
        let body = data.get(pos + 11..pos + 11 + len)?;
        match kind {
            9 if body.len() > 1 => {
                if body[1] == 0 {
                    s.has_video_config = true;
                } else {
                    s.video_frames += 1;
                    s.keyframes += (body[0] >> 4 == 1) as usize;
                    s.video_timestamps.push(ts);
                }
            }
            8 if body.len() > 1 => {
                if body[1] == 0 {
                    s.has_audio_config = true;
                } else {
                    s.audio_frames += 1;
                }
            }
            _ => {}
        }
        pos += 11 + len + 4;
    }
    Some(s)
}

/// The access units (AVCC data after the 5-byte tag header) of the video frames in an FLV file, in order.
pub fn video_payloads(data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = vec![];
    let mut pos = 13;
    while pos + 11 <= data.len() {
        let kind = data[pos];
        let len = u32::from_be_bytes([0, data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let Some(body) = data.get(pos + 11..pos + 11 + len) else {
            break;
        };
        if kind == 9 && body.len() > 5 && body[1] == 1 {
            out.push(body[5..].to_vec());
        }
        pos += 11 + len + 4;
    }
    out
}
