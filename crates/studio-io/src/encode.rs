//! From the program's pictures and sound to the packets the streamer sends.
//!
//! [`ProgramEncoder`] is the seam: the Studio engine feeds it BGRA frames and float PCM, and it
//! returns H.264 and AAC [`Packet`]s with the configuration packets first. The choice of encoder
//! follows `snapeye_core::encoder` (a hardware encoder when one starts, software otherwise).
//!
//! What exists today:
//! - `FfmpegEncoder` (only with the `ffmpeg-tools` feature, which the product does not turn on):
//!   x264 and AAC through an `ffmpeg` found on the machine. It is a test tool, what CI uses to
//!   make real H.264 and AAC and to check the whole path; the product never runs ffmpeg.
//! - Windows: Media Foundation's own encoders (nothing to install).
//! - The hardware encoders of `snapeye-platform` (Media Foundation on Windows) write to files
//!   through a sink writer and do not yet expose packets; a packet-producing Media Foundation
//!   encoder is the open item in the release gate.

#[cfg(feature = "ffmpeg-tools")]
use crate::avc;
use crate::stream::Packet;
#[cfg(any(windows, feature = "ffmpeg-tools"))]
use snapeye_core::encoder::EncoderInfo;
use snapeye_core::encoder::Selection;
#[cfg(feature = "ffmpeg-tools")]
use snapeye_core::encoder::{select, EncoderProbe};
#[cfg(feature = "ffmpeg-tools")]
use std::io::{Read, Write};
#[cfg(feature = "ffmpeg-tools")]
use std::process::{Child, ChildStdin, Command, Stdio};
#[cfg(feature = "ffmpeg-tools")]
use std::sync::mpsc::{channel, Receiver, Sender};
#[cfg(feature = "ffmpeg-tools")]
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EncoderSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_kbps: u32,
    pub sample_rate: u32,
    pub channels: u8,
    pub audio_kbps: u32,
    /// Seconds between keyframes (players join at keyframes; streaming services want 2).
    pub keyframe_secs: u32,
}

impl Default for EncoderSettings {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            fps: 30,
            video_kbps: 4500,
            sample_rate: 48000,
            channels: 2,
            audio_kbps: 128,
            keyframe_secs: 2,
        }
    }
}

pub trait ProgramEncoder: Send {
    /// One BGRA picture (tightly packed) at `pts_ms`.
    fn push_video(&mut self, bgra: &[u8], pts_ms: u32) -> Result<(), String>;
    /// Interleaved 32-bit float samples.
    fn push_audio(&mut self, interleaved: &[f32]) -> Result<(), String>;
    /// Packets that are ready (configuration first). Never blocks.
    fn poll(&mut self) -> Vec<Packet>;
    /// Flush and return what is left.
    fn finish(self: Box<Self>) -> Vec<Packet>;
}

#[cfg(feature = "ffmpeg-tools")]
/// Where `ffmpeg` is, if it is installed (`SNAPEYE_FFMPEG` overrides the search).
pub fn find_ffmpeg() -> Option<String> {
    let cand = std::env::var("SNAPEYE_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    Command::new(&cand)
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()
        .filter(|s| s.success())
        .map(|_| cand)
}

#[cfg(feature = "ffmpeg-tools")]
struct FfmpegProbe;

#[cfg(feature = "ffmpeg-tools")]
impl EncoderProbe for FfmpegProbe {
    fn encoders(&mut self) -> Vec<EncoderInfo> {
        if find_ffmpeg().is_some() {
            vec![EncoderInfo::software("x264 (ffmpeg)")]
        } else {
            vec![]
        }
    }
    fn try_start(&mut self, _: &EncoderInfo) -> Result<(), String> {
        Ok(())
    }
}

/// Said when no encoder can start on this computer.
pub const NO_ENCODER: &str =
    "This computer has no video encoder SnapEye can stream with yet. Record to a file instead.";

/// Pick and start an encoder, preferring hardware. Today only the software one can produce
/// packets; the selection result says what was chosen so the UI can show it.
pub fn start_best(
    settings: EncoderSettings,
    prefer_hardware: bool,
) -> Result<(Box<dyn ProgramEncoder>, Selection), String> {
    // An encoder the app registered (VideoToolbox on the Apple platforms) comes first.
    if let Some(started) = crate::callback_encoder::CallbackEncoder::start(&settings) {
        let enc = started?;
        return Ok((
            Box::new(enc),
            Selection {
                chosen: snapeye_core::encoder::EncoderInfo::software("The app's own encoder"),
                skipped: vec![],
            },
        ));
    }
    // Windows: Media Foundation's own encoders need nothing installed. (GPU encoders are
    // asynchronous MFTs and are not driven yet, so the choice is the Microsoft software one.)
    #[cfg(windows)]
    if let Ok(enc) = crate::win_encode::MfEncoder::start(settings) {
        let chosen = EncoderInfo::software("Microsoft H.264 Encoder MFT");
        return Ok((
            Box::new(enc),
            Selection {
                chosen,
                skipped: vec![],
            },
        ));
    }
    #[cfg(feature = "ffmpeg-tools")]
    {
        let sel = select(&mut FfmpegProbe, prefer_hardware).map_err(|_| NO_ENCODER.to_owned())?;
        Ok((Box::new(FfmpegEncoder::start(settings)?), sel))
    }
    #[cfg(not(feature = "ffmpeg-tools"))]
    {
        let _ = (settings, prefer_hardware);
        Err(NO_ENCODER.to_owned())
    }
}

#[cfg(feature = "ffmpeg-tools")]
/// x264 and AAC through two `ffmpeg` processes.
pub struct FfmpegEncoder {
    s: EncoderSettings,
    video_in: Option<ChildStdin>,
    audio_in: Option<ChildStdin>,
    children: Vec<Child>,
    rx: Receiver<Packet>,
    pending_pts: Arc<Mutex<std::collections::VecDeque<u32>>>,
    audio_frames_in: u64,
}

#[cfg(feature = "ffmpeg-tools")]
impl FfmpegEncoder {
    pub fn start(s: EncoderSettings) -> Result<Self, String> {
        let ff = find_ffmpeg().ok_or("ffmpeg is not installed")?;
        let gop = s.fps * s.keyframe_secs;
        let mut v = Command::new(&ff)
            .args(["-v", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s"])
            .arg(format!("{}x{}", s.width, s.height))
            .args([
                "-r",
                &s.fps.to_string(),
                "-i",
                "-",
                "-an",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-tune",
                "zerolatency",
                "-profile:v",
                "baseline",
                "-pix_fmt",
                "yuv420p",
            ])
            .args([
                "-b:v",
                &format!("{}k", s.video_kbps),
                "-maxrate",
                &format!("{}k", s.video_kbps),
                "-bufsize",
                &format!("{}k", s.video_kbps),
            ])
            .args([
                "-x264opts",
                &format!("aud=1:keyint={gop}:min-keyint={gop}:scenecut=0"),
                "-f",
                "h264",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("ffmpeg would not start: {e}"))?;
        let mut a = Command::new(&ff)
            .args([
                "-v",
                "error",
                "-f",
                "f32le",
                "-ar",
                &s.sample_rate.to_string(),
                "-ac",
                &s.channels.to_string(),
                "-i",
                "-",
                "-vn",
                "-c:a",
                "aac",
                "-b:a",
            ])
            .arg(format!("{}k", s.audio_kbps))
            .args(["-f", "adts", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("ffmpeg would not start: {e}"))?;
        let (tx, rx) = channel();
        let pending = Arc::new(Mutex::new(std::collections::VecDeque::new()));
        let vout = v.stdout.take().unwrap();
        let aout = a.stdout.take().unwrap();
        let (tx2, p2) = (tx.clone(), pending.clone());
        std::thread::spawn(move || read_video(vout, tx2, p2));
        let rate = s.sample_rate;
        std::thread::spawn(move || read_audio(aout, tx, rate));
        Ok(Self {
            s,
            video_in: v.stdin.take(),
            audio_in: a.stdin.take(),
            children: vec![v, a],
            rx,
            pending_pts: pending,
            audio_frames_in: 0,
        })
    }
}

#[cfg(feature = "ffmpeg-tools")]
/// Split the Annex B stream at access unit delimiters and emit packets.
fn read_video(
    mut out: impl Read,
    tx: Sender<Packet>,
    pending: Arc<Mutex<std::collections::VecDeque<u32>>>,
) {
    let mut buf: Vec<u8> = vec![];
    let mut chunk = vec![0u8; 65536];
    let mut sent_config = false;
    let emit = |au: &[u8], tx: &Sender<Packet>, sent: &mut bool| {
        if au.is_empty() {
            return;
        }
        if !*sent {
            if let Some((sps, pps)) = avc::find_sps_pps(au) {
                let _ = tx.send(Packet::VideoConfig { sps, pps });
                *sent = true;
            }
        }
        let (avcc, key) = avc::annexb_to_avcc(au);
        if avcc.is_empty() {
            return;
        }
        let pts_ms = pending.lock().unwrap().pop_front().unwrap_or(0);
        let _ = tx.send(Packet::Video { pts_ms, key, avcc });
    };
    loop {
        match out.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
        // An access unit ends where the next delimiter (NAL type 9) starts.
        let mut starts = vec![];
        let mut i = 0;
        while i + 4 < buf.len() {
            if buf[i..i + 3] == [0, 0, 1] && buf[i + 3] & 0x1f == 9 {
                starts.push(if i > 0 && buf[i - 1] == 0 { i - 1 } else { i });
                i += 4;
            } else {
                i += 1;
            }
        }
        if starts.len() >= 2 {
            for w in starts.windows(2) {
                emit(&buf[w[0]..w[1]], &tx, &mut sent_config);
            }
            buf.drain(..*starts.last().unwrap());
        }
    }
    emit(&buf, &tx, &mut sent_config);
}

#[cfg(any(windows, feature = "ffmpeg-tools"))]
/// Cuts an ADTS byte stream into raw AAC frames and reads the AudioSpecificConfig from the
/// first header. Shared by every encoder that produces ADTS.
pub struct AdtsParser {
    buf: Vec<u8>,
    rate: u32,
    frames: u64,
    config_sent: bool,
}

#[cfg(any(windows, feature = "ffmpeg-tools"))]
impl AdtsParser {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            buf: vec![],
            rate: sample_rate,
            frames: 0,
            config_sent: false,
        }
    }

    pub fn push(&mut self, data: &[u8]) -> Vec<Packet> {
        self.buf.extend_from_slice(data);
        let mut out = vec![];
        loop {
            let b = &self.buf;
            if b.len() < 7 {
                break;
            }
            if b[0] != 0xff || b[1] & 0xf0 != 0xf0 {
                self.buf.remove(0);
                continue;
            }
            let len = (((b[3] & 3) as usize) << 11) | ((b[4] as usize) << 3) | (b[5] as usize >> 5);
            if len < 7 || b.len() < len {
                break;
            }
            if !self.config_sent {
                let profile = (b[2] >> 6) + 1;
                let idx = (b[2] >> 2) & 0xf;
                let ch = ((b[2] & 1) << 2) | (b[3] >> 6);
                let v: u16 =
                    (u16::from(profile) << 11) | (u16::from(idx) << 7) | (u16::from(ch) << 3);
                out.push(Packet::AudioConfig {
                    asc: v.to_be_bytes().to_vec(),
                });
                self.config_sent = true;
            }
            let hdr = if b[1] & 1 == 0 { 9 } else { 7 };
            let aac = b[hdr..len].to_vec();
            let pts_ms = (self.frames * 1024 * 1000 / u64::from(self.rate)) as u32;
            self.frames += 1;
            out.push(Packet::Audio { pts_ms, aac });
            self.buf.drain(..len);
        }
        out
    }
}

#[cfg(feature = "ffmpeg-tools")]
fn read_audio(mut out: impl Read, tx: Sender<Packet>, rate: u32) {
    let mut parser = AdtsParser::new(rate);
    let mut chunk = vec![0u8; 16384];
    loop {
        match out.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for p in parser.push(&chunk[..n]) {
                    let _ = tx.send(p);
                }
            }
        }
    }
}

#[cfg(any(windows, feature = "ffmpeg-tools"))]
/// BGRA to NV12 (BT.709, limited range), the input format of the hardware and Media Foundation
/// H.264 encoders. `w` and `h` must be even.
pub fn bgra_to_nv12(bgra: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 3 / 2];
    let (y_plane, uv) = out.split_at_mut(w * h);
    let px = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        (
            f32::from(bgra[i + 2]),
            f32::from(bgra[i + 1]),
            f32::from(bgra[i]),
        )
    };
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = px(x, y);
            y_plane[y * w + x] = (16.0 + 0.1826 * r + 0.6142 * g + 0.0620 * b)
                .round()
                .clamp(16.0, 235.0) as u8;
        }
    }
    for cy in 0..h / 2 {
        for cx in 0..w / 2 {
            // Average the 2x2 block, then convert.
            let (mut r, mut g, mut b) = (0.0, 0.0, 0.0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (pr, pg, pb) = px(cx * 2 + dx, cy * 2 + dy);
                r += pr;
                g += pg;
                b += pb;
            }
            let (r, g, b) = (r / 4.0, g / 4.0, b / 4.0);
            let u = 128.0 - 0.1006 * r - 0.3386 * g + 0.4392 * b;
            let v = 128.0 + 0.4392 * r - 0.3989 * g - 0.0403 * b;
            uv[cy * w + cx * 2] = u.round().clamp(16.0, 240.0) as u8;
            uv[cy * w + cx * 2 + 1] = v.round().clamp(16.0, 240.0) as u8;
        }
    }
    out
}

#[cfg(any(windows, feature = "ffmpeg-tools"))]
/// Interleaved f32 to little-endian 16-bit PCM, as the AAC encoders of the operating systems take.
pub fn f32_to_s16le(samples: &[f32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())
        .collect()
}

#[cfg(feature = "ffmpeg-tools")]
impl ProgramEncoder for FfmpegEncoder {
    fn push_video(&mut self, bgra: &[u8], pts_ms: u32) -> Result<(), String> {
        let need = (self.s.width * self.s.height * 4) as usize;
        if bgra.len() != need {
            return Err(format!(
                "a {}x{} picture needs {need} bytes, got {}",
                self.s.width,
                self.s.height,
                bgra.len()
            ));
        }
        self.pending_pts.lock().unwrap().push_back(pts_ms);
        self.video_in
            .as_mut()
            .ok_or("the encoder was finished")?
            .write_all(bgra)
            .map_err(|e| format!("the video encoder stopped: {e}"))
    }

    fn push_audio(&mut self, interleaved: &[f32]) -> Result<(), String> {
        let bytes: Vec<u8> = interleaved.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.audio_frames_in += (interleaved.len() / self.s.channels as usize) as u64;
        self.audio_in
            .as_mut()
            .ok_or("the encoder was finished")?
            .write_all(&bytes)
            .map_err(|e| format!("the audio encoder stopped: {e}"))
    }

    fn poll(&mut self) -> Vec<Packet> {
        let mut v: Vec<Packet> = self.rx.try_iter().collect();
        order_config_first(&mut v);
        v
    }

    fn finish(mut self: Box<Self>) -> Vec<Packet> {
        drop(self.video_in.take());
        drop(self.audio_in.take());
        for c in &mut self.children {
            let _ = c.wait();
        }
        // The readers end when the processes close their output.
        let mut v = vec![];
        while let Ok(p) = self.rx.recv_timeout(std::time::Duration::from_secs(3)) {
            v.push(p);
        }
        order_config_first(&mut v);
        v
    }
}

#[cfg(feature = "ffmpeg-tools")]
/// Configuration packets go before the media they describe.
fn order_config_first(v: &mut [Packet]) {
    v.sort_by_key(|p| !matches!(p, Packet::VideoConfig { .. } | Packet::AudioConfig { .. }));
}

#[cfg(feature = "ffmpeg-tools")]
impl Drop for FfmpegEncoder {
    fn drop(&mut self) {
        for c in &mut self.children {
            let _ = c.kill();
        }
    }
}

#[cfg(all(test, feature = "ffmpeg-tools"))]
mod tests {
    use super::*;

    #[test]
    fn nv12_has_the_right_layout_and_known_colours() {
        let (w, h) = (4usize, 4usize);
        let px = |b: u8, g: u8, r: u8| [b, g, r, 255];
        let mut f = vec![];
        for _ in 0..h {
            for x in 0..w {
                f.extend(if x < 2 {
                    px(0, 0, 0)
                } else {
                    px(255, 255, 255)
                });
            }
        }
        let n = bgra_to_nv12(&f, w, h);
        assert_eq!(n.len(), 24);
        assert_eq!(n[0], 16, "black is 16");
        assert_eq!(n[3], 235, "white is 235");
        assert_eq!(&n[16..18], [128, 128], "grey has neutral chroma");
        // Pure red: low U, high V.
        let red: Vec<u8> = (0..16).flat_map(|_| px(0, 0, 255)).collect();
        let n = bgra_to_nv12(&red, 4, 4);
        assert!(n[16] < 110 && n[17] > 200, "{} {}", n[16], n[17]);
    }

    #[test]
    fn pcm_conversion_clamps() {
        assert_eq!(
            f32_to_s16le(&[0.0, 1.0, -1.0, 2.0]),
            [0, 0, 0xff, 0x7f, 0x01, 0x80, 0xff, 0x7f]
        );
    }

    #[test]
    fn adts_frames_split_across_reads_and_config_comes_first() {
        // Two ADTS frames (AAC-LC 48 kHz stereo) of 3-byte payloads, delivered in odd pieces.
        let frame = |tag: u8| {
            let len = 7 + 3;
            vec![
                0xff,
                0xf1,
                (1 << 6) | (3 << 2),
                (2 << 6) | ((len >> 11) & 3) as u8,
                (len >> 3) as u8,
                (((len & 7) as u8) << 5) | 0x1f,
                0xfc,
                tag,
                tag,
                tag,
            ]
        };
        let all: Vec<u8> = [frame(1), frame(2)].concat();
        let mut p = AdtsParser::new(48000);
        let mut got = p.push(&all[..5]);
        got.extend(p.push(&all[5..13]));
        got.extend(p.push(&all[13..]));
        assert_eq!(got.len(), 3);
        assert_eq!(
            got[0],
            Packet::AudioConfig {
                asc: vec![0x11, 0x90]
            }
        );
        assert_eq!(
            got[1],
            Packet::Audio {
                pts_ms: 0,
                aac: vec![1, 1, 1]
            }
        );
        assert_eq!(
            got[2],
            Packet::Audio {
                pts_ms: 21,
                aac: vec![2, 2, 2]
            }
        );
    }
}
