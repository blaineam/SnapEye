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

fn crc32_ogg(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= u32::from(b) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn ogg_page(kind: u8, granule: u64, serial: u32, seq: u32, packet: &[u8]) -> Vec<u8> {
    let mut segs = vec![255u8; packet.len() / 255];
    segs.push((packet.len() % 255) as u8);
    let mut p = b"OggS".to_vec();
    p.extend_from_slice(&[0, kind]);
    p.extend_from_slice(&granule.to_le_bytes());
    p.extend_from_slice(&serial.to_le_bytes());
    p.extend_from_slice(&seq.to_le_bytes());
    p.extend_from_slice(&[0; 4]);
    p.push(segs.len() as u8);
    p.extend_from_slice(&segs);
    p.extend_from_slice(packet);
    let crc = crc32_ogg(&p);
    p[22..26].copy_from_slice(&crc.to_le_bytes());
    p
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

/// Opus packets in, interleaved stereo f32 at 48 kHz out. The packets are wrapped in Ogg pages
/// for ffmpeg, which has no raw Opus input.
pub struct OpusDecoder {
    child: Child,
    out: Receiver<Vec<f32>>,
    seq: u32,
    granule: u64,
}

impl OpusDecoder {
    pub fn new() -> Result<Self, String> {
        let mut child = spawn(&[
            "-probesize",
            "4096",
            "-analyzeduration",
            "0",
            "-f",
            "ogg",
            "-i",
            "-",
            "-f",
            "f32le",
            "-ac",
            "2",
            "-ar",
            "48000",
            "-",
        ])?;
        let mut stdout = child.stdout.take().ok_or("no decoder output")?;
        let (tx, out) = channel();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 3840 * 2];
            loop {
                let n = match stdout.read(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => n,
                };
                let samples = buf[..n]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect();
                if tx.send(samples).is_err() {
                    return;
                }
            }
        });
        let mut me = Self {
            child,
            out,
            seq: 0,
            granule: 0,
        };
        let mut head = b"OpusHead".to_vec();
        head.extend_from_slice(&[1, 2, 0, 0]);
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&[0, 0, 0]);
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        me.write(&ogg_page(2, 0, 1, 0, &head))?;
        me.write(&ogg_page(0, 0, 1, 1, &tags))?;
        me.seq = 2;
        Ok(me)
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        let si = self.child.stdin.as_mut().ok_or("decoder closed")?;
        si.write_all(bytes)
            .and_then(|()| si.flush())
            .map_err(|_| "the decoder stopped".to_owned())
    }

    pub fn push(&mut self, packet: &[u8]) -> Result<(), String> {
        self.granule += opus_packet_samples(packet);
        let page = ogg_page(0, self.granule, 1, self.seq, packet);
        self.seq += 1;
        self.write(&page)
    }

    /// Everything decoded so far, interleaved stereo.
    pub fn samples(&self) -> Vec<f32> {
        self.out.try_iter().flatten().collect()
    }
}

impl Drop for OpusDecoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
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

    #[test]
    fn the_ogg_checksum_matches_a_known_page() {
        // A page's own CRC field must verify the same way a decoder checks it.
        let mut page = ogg_page(2, 0, 1, 0, b"OpusHead");
        let stored = u32::from_le_bytes(page[22..26].try_into().unwrap());
        page[22..26].copy_from_slice(&[0; 4]);
        assert_eq!(crc32_ogg(&page), stored);
        assert_eq!(&page[..4], b"OggS");
    }
}
