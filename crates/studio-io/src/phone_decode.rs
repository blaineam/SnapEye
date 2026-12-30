//! Decoding what a phone or browser sends: H.264 pictures through the system's own decoder
//! (`studio-video`'s live decoder) and Opus sound in pure Rust. No program is run and nothing is
//! looked up by name at run time.

use std::time::Instant;
use studio_video::h264live::{DecodeError, H264Decoder as PlatformDecoder};

/// Said when this computer has no way to decode a phone's picture.
pub const NO_DECODER: &str = "This computer cannot show a phone's or browser's picture yet: it needs the system's H.264 decoder (Media Foundation on Windows, GStreamer on Linux and Mac).";

/// A decoded picture: top-down BGRA.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// H.264 (Annex B access units in, the newest BGRA picture out), through the system's own decoder
/// (`studio-video`'s live decoder: nothing is bundled or looked up by name at run time).
pub struct H264Decoder {
    inner: PlatformDecoder,
    started: Instant,
}

impl H264Decoder {
    pub fn new() -> Result<Self, String> {
        if !PlatformDecoder::available() {
            return Err(NO_DECODER.to_owned());
        }
        Ok(Self {
            inner: PlatformDecoder::new(),
            started: Instant::now(),
        })
    }

    pub fn push(&mut self, annexb: &[u8]) -> Result<(), String> {
        let now = self.started.elapsed().as_micros() as u64;
        self.inner.push(annexb, now).map_err(|e| match e {
            DecodeError::Unavailable => NO_DECODER.to_owned(),
            DecodeError::Stopped(m) => format!("the decoder stopped: {m}"),
        })
    }

    /// The newest picture since the last call, if there is one (older ones are dropped, so a
    /// phone's feed never queues).
    pub fn pictures(&mut self) -> Vec<Picture> {
        self.inner
            .latest()
            .map(|f| {
                let mut bgra: Vec<u8> = f.rgba.into();
                for p in bgra.as_chunks_mut::<4>().0 {
                    p.swap(0, 2);
                }
                Picture {
                    width: f.width,
                    height: f.height,
                    bgra,
                }
            })
            .into_iter()
            .collect()
    }
}

/// Samples (at 48 kHz) in one Opus packet, from its table-of-contents byte(s).
pub fn opus_packet_samples(p: &[u8]) -> u64 {
    let Some(&toc) = p.first() else { return 0 };
    let config = toc >> 3;
    let ms10 = match config {
        0..=11 => [100, 200, 400, 600][(config % 4) as usize],
        12..=15 => [100, 200][(config % 2) as usize],
        _ => [25, 50, 100, 200][(config % 4) as usize],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u64::from(p.get(1).map_or(1, |b| b & 0x3f)),
    };
    ms10 * 48 / 10 * frames
}

/// Opus packets in, interleaved stereo f32 at 48 kHz out (a pure-Rust decoder: nothing to
/// install, on any system).
pub struct OpusDecoder {
    dec: opus_pure::OpusDecoder,
    out: Vec<f32>,
}

impl OpusDecoder {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            dec: opus_pure::OpusDecoder::new(48_000, 2).map_err(|e| e.to_string())?,
            out: vec![],
        })
    }

    pub fn push(&mut self, packet: &[u8]) -> Result<(), String> {
        let mut buf = vec![0f32; 5760 * 2];
        let n = self
            .dec
            .decode(packet, 5760, &mut buf)
            .map_err(|e| e.to_string())?;
        self.out.extend_from_slice(&buf[..n * 2]);
        Ok(())
    }

    /// Everything decoded since the last call, interleaved stereo.
    pub fn samples(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opus_packet_lengths_follow_the_toc_byte() {
        // CELT 20 ms one frame; SILK 60 ms; CELT 10 ms in two frames; CELT 5 ms in two; code 3 with 3 frames of 5 ms
        assert_eq!(opus_packet_samples(&[0xfc]), 960);
        assert_eq!(opus_packet_samples(&[0x18]), 2880);
        assert_eq!(opus_packet_samples(&[0xf1]), 960);
        assert_eq!(opus_packet_samples(&[0xe9]), 480);
        assert_eq!(opus_packet_samples(&[0xeb, 3]), 720);
        assert_eq!(opus_packet_samples(&[]), 0);
    }
}
