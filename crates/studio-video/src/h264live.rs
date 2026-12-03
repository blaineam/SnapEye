//! Live H.264 in, pictures out: for a phone's camera arriving over WebRTC as H.264 access units
//! (Annex-B), or any stream of H.264 bytes. On macOS and Linux decoding runs in a separate
//! `gst-launch-1.0` process (arm's length, like the file readers); on Windows it is the Media
//! Foundation H.264 decoder, fed one access unit at a time. [`H264Decoder::available`] says
//! whether this machine can decode, and `push` returns [`DecodeError::Unavailable`] when not.
//!
//! The picture size comes from the stream's own sequence parameter set, and a new size restarts
//! the decoder. Only the newest decoded picture is kept: a phone's feed should never queue.

#[cfg(not(windows))]
use std::io::{Read, Write};
#[cfg(not(windows))]
use std::process::{Child, ChildStdin, Command, Stdio};
#[cfg(not(windows))]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(windows))]
use std::sync::mpsc::{channel, Receiver};
#[cfg(not(windows))]
use std::sync::Arc;

use studio_core::time::Micros;

use crate::frame::Frame;

#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("no H.264 decoder here (GStreamer is not installed)")]
    Unavailable,
    #[error("the decoder stopped: {0}")]
    Stopped(String),
}

/// A decoder made by the app's callbacks.
#[cfg(not(windows))]
struct AppDecoder {
    cb: crate::callbacks::LiveDecodeCallbacks,
    handle: *mut std::ffi::c_void,
    size: (u32, u32),
}

// SAFETY: the app promises its callbacks may be used from any thread; the handle is this
// decoder's alone.
#[cfg(not(windows))]
unsafe impl Send for AppDecoder {}

#[cfg(not(windows))]
impl Drop for AppDecoder {
    fn drop(&mut self) {
        (self.cb.destroy)(self.cb.user, self.handle);
    }
}

#[cfg(not(windows))]
struct Running {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Frame>,
    size: (u32, u32),
}

/// An H.264 decoder you push bytes into and poll for the newest picture.
#[derive(Default)]
pub struct H264Decoder {
    #[cfg(not(windows))]
    run: Option<Running>,
    #[cfg(not(windows))]
    app: Option<AppDecoder>,
    #[cfg(windows)]
    mf: Option<(snapeye_platform::studio_win::LiveH264Decoder, (u32, u32))>,
    #[cfg(windows)]
    newest: Option<Frame>,
    #[cfg(windows)]
    buf: Vec<u8>,
    /// Bytes seen before the first parameter set, kept so the first picture is not lost.
    #[cfg(not(windows))]
    pending: Vec<u8>,
    #[cfg(not(windows))]
    now_pts: Arc<AtomicU64>,
}

/// The coded picture size in an Annex-B stream's first SPS, if the bytes hold one.
pub fn sps_size(annexb: &[u8]) -> Option<(u32, u32)> {
    let mut i = 0;
    while i + 4 < annexb.len() {
        if annexb[i..i + 3] == [0, 0, 1] {
            let nal = annexb[i + 3];
            if nal & 0x1f == 7 {
                // Up to the next start code.
                let start = i + 4;
                let mut end = annexb.len();
                let mut j = start;
                while j + 2 < annexb.len() {
                    if annexb[j] == 0
                        && annexb[j + 1] == 0
                        && (annexb[j + 2] == 1 || annexb[j + 2] == 0)
                    {
                        end = j;
                        break;
                    }
                    j += 1;
                }
                return parse_sps(&annexb[start..end]);
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    None
}

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.d.get(self.pos / 8)?;
        let b = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(u32::from(b))
    }
    fn bits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | self.bit()?;
        }
        Some(v)
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.bits(zeros)?)
    }
    fn se(&mut self) -> Option<i32> {
        let k = self.ue()?;
        Some(if k % 2 == 1 {
            k.div_ceil(2) as i32
        } else {
            -((k / 2) as i32)
        })
    }
}

fn parse_sps(nal: &[u8]) -> Option<(u32, u32)> {
    // Drop emulation-prevention bytes (00 00 03 -> 00 00).
    let mut rbsp = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        rbsp.push(b);
    }
    let mut r = Bits { d: &rbsp, pos: 0 };
    let profile = r.bits(8)?;
    r.bits(16)?; // constraint flags, level
    r.ue()?; // sps id
    let mut chroma = 1;
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile) {
        chroma = r.ue()?;
        if chroma == 3 {
            r.bit()?;
        }
        r.ue()?;
        r.ue()?;
        r.bit()?;
        if r.bit()? == 1 {
            for i in 0..(if chroma != 3 { 8 } else { 12 }) {
                if r.bit()? == 1 {
                    let size = if i < 6 { 16 } else { 64 };
                    let (mut last, mut next) = (8i32, 8i32);
                    for _ in 0..size {
                        if next != 0 {
                            next = (last + r.se()? + 256) % 256;
                        }
                        if next != 0 {
                            last = next;
                        }
                    }
                }
            }
        }
    }
    r.ue()?; // log2_max_frame_num - 4
    match r.ue()? {
        0 => {
            r.ue()?;
        }
        1 => {
            r.bit()?;
            r.se()?;
            r.se()?;
            for _ in 0..r.ue()? {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?; // max_num_ref_frames
    r.bit()?; // gaps
    let w_mbs = r.ue()? + 1;
    let h_map = r.ue()? + 1;
    let frame_mbs_only = r.bit()?;
    if frame_mbs_only == 0 {
        r.bit()?;
    }
    r.bit()?; // direct_8x8
    let (mut cl, mut cr, mut ct, mut cb) = (0, 0, 0, 0);
    if r.bit()? == 1 {
        cl = r.ue()?;
        cr = r.ue()?;
        ct = r.ue()?;
        cb = r.ue()?;
    }
    let (sub_w, sub_h) = match chroma {
        0 => (1, 1),
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    let unit_x = sub_w;
    let unit_y = sub_h * (2 - frame_mbs_only);
    let width = w_mbs * 16 - unit_x * (cl + cr);
    let height = (2 - frame_mbs_only) * h_map * 16 - unit_y * (ct + cb);
    Some((width, height))
}

impl H264Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Can this machine decode H.264 here?
    pub fn available() -> bool {
        #[cfg(windows)]
        {
            snapeye_platform::studio_win::LiveH264Decoder::available()
        }
        #[cfg(not(windows))]
        {
            crate::callbacks::live_decode_callbacks().is_some() || crate::gstmedia::available()
        }
    }

    #[cfg(not(windows))]
    fn start(&mut self, size: (u32, u32)) -> Result<(), DecodeError> {
        self.stop();
        if !Self::available() {
            return Err(DecodeError::Unavailable);
        }
        let line = "-q fdsrc fd=0 do-timestamp=true ! h264parse ! decodebin ! videoconvert ! video/x-raw,format=RGBA ! fdsink fd=1 sync=false";
        let mut child = Command::new("gst-launch-1.0")
            .args(line.split_whitespace())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| DecodeError::Stopped(e.to_string()))?;
        let stdin = child.stdin.take().expect("piped");
        let mut out = child.stdout.take().expect("piped");
        let (tx, rx) = channel::<Frame>();
        let pts = self.now_pts.clone();
        let (w, h) = size;
        std::thread::spawn(move || {
            let mut buf = vec![0u8; w as usize * h as usize * 4];
            while out.read_exact(&mut buf).is_ok() {
                let f = Frame::new(w, h, buf.clone(), pts.load(Ordering::SeqCst));
                if tx.send(f).is_err() {
                    break;
                }
            }
        });
        self.run = Some(Running {
            child,
            stdin,
            rx,
            size,
        });
        Ok(())
    }

    #[cfg(not(windows))]
    fn stop(&mut self) {
        self.app = None;
        if let Some(mut r) = self.run.take() {
            drop(r.stdin);
            let _ = r.child.kill();
            let _ = r.child.wait();
        }
    }

    /// Feed H.264 bytes (Annex-B, any chunking; whole access units are best) that arrived at show
    /// time `pts`. Decoded pictures are stamped with the newest `pts` seen when they come out.
    #[cfg(not(windows))]
    pub fn push(&mut self, bytes: &[u8], pts: Micros) -> Result<(), DecodeError> {
        self.now_pts.store(pts, Ordering::SeqCst);
        // The app's own decoder (VideoToolbox), when it registered one.
        if let Some(cb) = crate::callbacks::live_decode_callbacks() {
            if let Some(size) = sps_size(bytes) {
                if self.app.as_ref().map(|a| a.size) != Some(size) {
                    self.app = None;
                    let handle = (cb.create)(cb.user, size.0, size.1);
                    if handle.is_null() {
                        return Err(DecodeError::Stopped(
                            "the app could not make a decoder".into(),
                        ));
                    }
                    self.app = Some(AppDecoder { cb, handle, size });
                    let early = std::mem::take(&mut self.pending);
                    if !early.is_empty() {
                        (cb.push)(cb.user, handle, early.as_ptr(), early.len(), pts);
                    }
                }
            }
            return match &self.app {
                Some(a) => {
                    let rc = (a.cb.push)(a.cb.user, a.handle, bytes.as_ptr(), bytes.len(), pts);
                    if rc < 0 {
                        Err(DecodeError::Stopped(format!("the app's decoder said {rc}")))
                    } else {
                        Ok(())
                    }
                }
                None => {
                    // Before the first parameter set there is no size to decode at: keep a little.
                    self.pending.extend_from_slice(bytes);
                    if self.pending.len() > 1 << 20 {
                        self.pending.clear();
                    }
                    Ok(())
                }
            };
        }
        if let Some(size) = sps_size(bytes) {
            if self.run.as_ref().map(|r| r.size) != Some(size) {
                self.start(size)?;
                let early = std::mem::take(&mut self.pending);
                if let Some(r) = &mut self.run {
                    let _ = r.stdin.write_all(&early);
                }
            }
        }
        match &mut self.run {
            Some(r) => r
                .stdin
                .write_all(bytes)
                .map_err(|e| DecodeError::Stopped(e.to_string())),
            None => {
                // Before the first parameter set there is no size to decode at: keep a little.
                if !Self::available() {
                    return Err(DecodeError::Unavailable);
                }
                self.pending.extend_from_slice(bytes);
                if self.pending.len() > 1 << 20 {
                    self.pending.clear();
                }
                Ok(())
            }
        }
    }

    /// The newest decoded picture since the last call (older ones are dropped).
    #[cfg(not(windows))]
    pub fn latest(&mut self) -> Option<Frame> {
        if let Some(a) = &self.app {
            let (w, h) = a.size;
            let mut buf = vec![0u8; w as usize * h as usize * 4];
            let mut pts = 0u64;
            let rc = (a.cb.latest)(a.cb.user, a.handle, buf.as_mut_ptr(), buf.len(), &mut pts);
            return (rc == 1).then(|| Frame::new(w, h, buf, pts));
        }
        let r = self.run.as_ref()?;
        let mut newest = None;
        while let Ok(f) = r.rx.try_recv() {
            newest = Some(f);
        }
        newest
    }
}

#[cfg(not(windows))]
impl Drop for H264Decoder {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Split buffered Annex-B bytes into whole access units. The last unit stays in `buf`, because
/// only the start of the next one shows that it is complete (so a picture is delivered one access
/// unit late). A new unit starts at an access-unit delimiter, at parameter sets or SEI after a
/// slice, or at a first slice (`first_mb_in_slice == 0`) after another slice.
pub fn split_access_units(buf: &mut Vec<u8>) -> Vec<Vec<u8>> {
    // NAL start offsets (of the first byte of the start code's `01`-preceded header byte).
    let mut nals: Vec<(usize, usize, u8)> = Vec::new(); // (start-code start, header at, type)
    let mut i = 0;
    while i + 3 < buf.len() {
        if buf[i] == 0 && buf[i + 1] == 0 && buf[i + 2] == 1 {
            let sc = if i > 0 && buf[i - 1] == 0 { i - 1 } else { i };
            nals.push((sc, i + 3, buf[i + 3] & 0x1f));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut starts: Vec<usize> = Vec::new();
    let mut prev_slice = false;
    for &(sc, hdr, ty) in &nals {
        let slice = ty == 1 || ty == 5;
        let first_slice = slice && buf.get(hdr + 1).is_some_and(|b| b & 0x80 != 0);
        let begins = ty == 9 || (prev_slice && ((6..=8).contains(&ty) || first_slice));
        if begins || starts.is_empty() {
            starts.push(sc);
        }
        // An AUD or parameter set before the first slice keeps belonging to the unit it starts.
        prev_slice = if slice {
            true
        } else if begins {
            false
        } else {
            prev_slice
        };
    }
    if starts.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for w in starts.windows(2) {
        out.push(buf[w[0]..w[1]].to_vec());
    }
    let keep = *starts.last().expect("two or more");
    buf.drain(..keep);
    out
}

#[cfg(windows)]
impl H264Decoder {
    /// Feed H.264 bytes (Annex-B, any chunking) that arrived at show time `pts`.
    pub fn push(&mut self, bytes: &[u8], pts: Micros) -> Result<(), DecodeError> {
        if let Some(size) = sps_size(bytes) {
            if self.mf.as_ref().map(|m| m.1) != Some(size) {
                let d = snapeye_platform::studio_win::LiveH264Decoder::create(size)
                    .map_err(|_| DecodeError::Unavailable)?;
                self.mf = Some((d, size));
                self.buf.clear();
            }
        }
        self.buf.extend_from_slice(bytes);
        let Some((dec, _)) = &mut self.mf else {
            // No parameter set yet: keep a little, so the first picture is not lost.
            if self.buf.len() > 1 << 20 {
                self.buf.clear();
            }
            return Ok(());
        };
        for au in split_access_units(&mut self.buf) {
            let pics = dec
                .push(&au, (pts * 10) as i64)
                .map_err(|e| DecodeError::Stopped(e.to_string()))?;
            for p in pics {
                let mut rgba = Vec::with_capacity(p.bgra.len());
                for px in p.bgra.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                }
                self.newest = Some(Frame::new(p.width, p.height, rgba, pts));
            }
        }
        Ok(())
    }

    /// The newest decoded picture since the last call.
    pub fn latest(&mut self) -> Option<Frame> {
        self.newest.take()
    }
}
