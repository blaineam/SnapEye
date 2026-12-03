//! Screen, window and region sources, on any platform with a capture backend: the backend's
//! still capture is polled at the source's frame rate (Windows Graphics Capture on Windows,
//! ScreenCaptureKit on macOS, the portal on Linux, all behind `snapeye_core::CaptureBackend`).

use snapeye_core::{CaptureBackend, CaptureTarget, PixelFormat};
use studio_core::time::{Fps, Micros};

use crate::frame::Frame;
use crate::sources::VideoSource;

pub struct CaptureSource {
    backend: Box<dyn CaptureBackend>,
    target: CaptureTarget,
    fps: Fps,
    name: String,
    last_slot: Option<u64>,
    size: Option<(u32, u32)>,
    /// The last error, for the source list to show ("window closed").
    pub last_error: Option<String>,
}

impl CaptureSource {
    pub fn new(
        backend: Box<dyn CaptureBackend>,
        target: CaptureTarget,
        fps: Fps,
        name: &str,
    ) -> Self {
        CaptureSource {
            backend,
            target,
            fps,
            name: name.into(),
            last_slot: None,
            size: None,
            last_error: None,
        }
    }
}

/// Convert a backend frame (either channel order, any row pitch) to a tight RGBA frame.
pub fn from_backend(f: &snapeye_core::Frame, pts: Micros) -> Frame {
    let (w, h) = (f.width as usize, f.height as usize);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = &f.data[y * f.stride..y * f.stride + w * 4];
        match f.format {
            PixelFormat::Rgba8 => rgba.extend_from_slice(row),
            PixelFormat::Bgra8 => {
                for p in row.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
                }
            }
        }
    }
    Frame::new(f.width, f.height, rgba, pts)
}

impl VideoSource for CaptureSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        // One capture per frame slot, so a slow backend is asked no more often than the rate.
        let den = u128::from(self.fps.den) * 1_000_000;
        let slot = (u128::from(now) * u128::from(self.fps.num) / den) as u64;
        if self.last_slot == Some(slot) {
            return None;
        }
        self.last_slot = Some(slot);
        match self.backend.capture_still(&self.target) {
            Ok(f) => {
                self.last_error = None;
                self.size = Some((f.width, f.height));
                Some(from_backend(&f, now))
            }
            Err(e) => {
                self.last_error = Some(e.to_string());
                None
            }
        }
    }
    fn size(&self) -> Option<(u32, u32)> {
        self.size
    }
    fn describe(&self) -> String {
        self.name.clone()
    }
}
