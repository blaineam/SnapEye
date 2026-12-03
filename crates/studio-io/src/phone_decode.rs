//! Decoding what a phone or browser sends: H.264 pictures and Opus sound, through the `ffmpeg`
//! program on the machine (never bundled, found the same way the software encoder is). Each decoder
//! is one ffmpeg process fed on standard input and read on standard output by a thread, so a
//! slow decode never blocks the network side. Without ffmpeg there is a plain-words error.

use crate::encode::find_ffmpeg;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};

pub const NO_DECODER: &str = "Phone and browser pictures need the free ffmpeg program to be installed on this computer. Install it and try again.";

fn spawn(args: &[&str]) -> Result<Child, String> {
    let ff = find_ffmpeg().ok_or(NO_DECODER)?;
    Command::new(ff)
        .args([
            "-v",
            "error",
            "-nostdin",
            "-flags",
            "low_delay",
            "-threads",
            "1",
        ])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("ffmpeg could not start: {e}"))
}

/// A decoded picture: top-down BGRA.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// H.264 (Annex B access units in, BGRA pictures out) at one fixed size; a new size needs a new
/// decoder ([`crate::phone_source`] does that).
pub struct H264Decoder {
    child: Child,
    width: u32,
    height: u32,
    out: Receiver<Vec<u8>>,
}

impl H264Decoder {
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        let mut child = spawn(&[
            "-probesize",
            "1500",
            "-analyzeduration",
            "0",
            "-f",
            "h264",
            "-i",
            "-",
            "-f",
            "rawvideo",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "bgra",
            "-",
        ])?;
        let mut stdout = child.stdout.take().ok_or("no decoder output")?;
        let (tx, out) = channel();
        let size = width as usize * height as usize * 4;
        std::thread::spawn(move || loop {
            let mut buf = vec![0u8; size];
            if stdout.read_exact(&mut buf).is_err() || tx.send(buf).is_err() {
                return;
            }
        });
        Ok(Self {
            child,
            width,
            height,
            out,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn push(&mut self, annexb: &[u8]) -> Result<(), String> {
        let si = self.child.stdin.as_mut().ok_or("decoder closed")?;
        si.write_all(annexb)
            .and_then(|()| si.flush())
            .map_err(|_| "the decoder stopped".to_owned())
    }

    /// Every picture decoded so far.
    pub fn pictures(&self) -> Vec<Picture> {
        self.out
            .try_iter()
            .map(|bgra| Picture {
                width: self.width,
                height: self.height,
                bgra,
            })
            .collect()
    }
}

impl Drop for H264Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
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
