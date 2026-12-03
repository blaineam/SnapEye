//! Bring-your-own keyer: an external process that turns a picture into a picture with alpha.
//!
//! Protocol (all little-endian, over the child's stdin and stdout, repeated per frame):
//!
//! ```text
//! host -> keyer   "SEKY" | width u32 | height u32 | width*height*4 bytes RGBA (straight alpha)
//! keyer -> host   width*height*4 bytes RGBA: the foreground colour and its alpha
//! ```
//!
//! The keyer exits when its stdin closes. A user can install a heavier tool under its own terms
//! and point Studio at it; SnapEye ships none (see `design/STUDIO.md`).

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use studio_core::time::Micros;

use crate::frame::Frame;
use crate::sources::VideoSource;

#[derive(Debug, thiserror::Error)]
pub enum KeyerError {
    #[error("could not start the keyer: {0}")]
    Start(String),
    #[error("the keyer stopped answering: {0}")]
    Io(String),
}

/// Anything that adds alpha to a picture.
pub trait Keyer: Send {
    fn key(&mut self, frame: &Frame) -> Result<Frame, KeyerError>;
}

pub struct ExternalKeyer {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: ChildStdout,
}

impl ExternalKeyer {
    pub fn spawn(program: &str, args: &[&str]) -> Result<Self, KeyerError> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| KeyerError::Start(e.to_string()))?;
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| KeyerError::Start("no output pipe".into()))?;
        Ok(ExternalKeyer {
            child,
            stdin,
            stdout,
        })
    }
}

impl Keyer for ExternalKeyer {
    fn key(&mut self, f: &Frame) -> Result<Frame, KeyerError> {
        let io = |e: std::io::Error| KeyerError::Io(e.to_string());
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| KeyerError::Io("closed".into()))?;
        stdin.write_all(b"SEKY").map_err(io)?;
        stdin.write_all(&f.width.to_le_bytes()).map_err(io)?;
        stdin.write_all(&f.height.to_le_bytes()).map_err(io)?;
        stdin.write_all(&f.rgba).map_err(io)?;
        stdin.flush().map_err(io)?;
        let mut out = vec![0u8; f.rgba.len()];
        self.stdout.read_exact(&mut out).map_err(io)?;
        Ok(Frame::new(f.width, f.height, out, f.pts))
    }
}

impl Drop for ExternalKeyer {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.wait();
    }
}

/// A source whose pictures are keyed on the way in, so the layer composites with real alpha. If
/// the keyer fails the last good picture is kept and the error is available.
pub struct KeyedSource {
    inner: Box<dyn VideoSource>,
    keyer: Box<dyn Keyer>,
    pub last_error: Option<String>,
}

impl KeyedSource {
    pub fn new(inner: Box<dyn VideoSource>, keyer: Box<dyn Keyer>) -> Self {
        KeyedSource {
            inner,
            keyer,
            last_error: None,
        }
    }
}

impl VideoSource for KeyedSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        let f = self.inner.poll(now)?;
        match self.keyer.key(&f) {
            Ok(k) => {
                self.last_error = None;
                Some(k)
            }
            Err(e) => {
                self.last_error = Some(e.to_string());
                None
            }
        }
    }
    fn size(&self) -> Option<(u32, u32)> {
        self.inner.size()
    }
    fn describe(&self) -> String {
        format!("{} (external keyer)", self.inner.describe())
    }
}

/// The reference keyer used by the tests: makes pixels where green clearly dominates transparent.
pub fn reference_key(f: &Frame) -> Frame {
    let mut out = f.clone();
    for p in out.rgba.as_chunks_mut::<4>().0 {
        if i32::from(p[1]) - i32::from(p[0]).max(i32::from(p[2])) > 60 {
            p[3] = 0;
        }
    }
    out
}
