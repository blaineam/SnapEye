//! A picture on the CPU, and the show clock it is stamped with.

use studio_core::time::Micros;

/// Top-down, tightly packed, straight-alpha RGBA8, stamped with the shared show clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub pts: Micros,
}

impl Frame {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>, pts: Micros) -> Self {
        assert_eq!(
            rgba.len(),
            width as usize * height as usize * 4,
            "a frame is width x height x 4 bytes"
        );
        Frame {
            width,
            height,
            rgba,
            pts,
        }
    }

    pub fn solid(width: u32, height: u32, px: [u8; 4], pts: Micros) -> Self {
        let rgba = px
            .iter()
            .copied()
            .cycle()
            .take(width as usize * height as usize * 4)
            .collect();
        Frame::new(width, height, rgba, pts)
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// The same picture as BGRA (what Media Foundation and Direct3D want).
    pub fn to_bgra(&self) -> Vec<u8> {
        let mut v = self.rgba.clone();
        for p in v.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        v
    }

    /// Largest per-channel difference to another frame of the same size (255 if sizes differ).
    pub fn max_diff(&self, other: &Frame) -> u8 {
        if self.width != other.width || self.height != other.height {
            return 255;
        }
        self.rgba
            .iter()
            .zip(&other.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0)
    }

    /// Fraction of channels differing by more than `tol`.
    pub fn fraction_over(&self, other: &Frame, tol: u8) -> f64 {
        if self.width != other.width || self.height != other.height {
            return 1.0;
        }
        let n = self
            .rgba
            .iter()
            .zip(&other.rgba)
            .filter(|(a, b)| a.abs_diff(**b) > tol)
            .count();
        n as f64 / self.rgba.len().max(1) as f64
    }
}
