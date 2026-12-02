//! Pixel operations that are the same on every OS: cropping a frame and
//! stitching per-monitor frames into one region of the virtual desktop.

use crate::{
    backend::{Frame, PixelFormat},
    target::Rect,
    Error, Result,
};

const BPP: usize = 4;

impl Frame {
    /// A frame of `width` x `height` filled with opaque black.
    pub fn black(width: u32, height: u32, format: PixelFormat, pts_us: u64) -> Frame {
        let stride = width as usize * BPP;
        let mut data = vec![0u8; stride * height as usize];
        for px in data.as_chunks_mut::<BPP>().0 {
            px[3] = 255;
        }
        Frame {
            width,
            height,
            format,
            stride,
            data,
            pts_us,
        }
    }

    /// Copy out `rect` (frame-relative pixels). `None` if it falls outside.
    pub fn crop(&self, rect: Rect) -> Option<Frame> {
        let bounds = Rect::new(0, 0, self.width, self.height);
        let r = rect.intersect(&bounds)?;
        let mut data = Vec::with_capacity(r.width as usize * r.height as usize * BPP);
        for row in 0..r.height as usize {
            let start = (r.y as usize + row) * self.stride + r.x as usize * BPP;
            data.extend_from_slice(&self.data[start..start + r.width as usize * BPP]);
        }
        Some(Frame {
            width: r.width,
            height: r.height,
            format: self.format,
            stride: r.width as usize * BPP,
            data,
            pts_us: self.pts_us,
        })
    }

    /// Fraction (0.0 to 1.0) of pixels whose channels each differ by at most
    /// `tolerance` from the same pixel of `other`. Zero if the sizes differ.
    /// Lets tests compare two captures of a screen that keeps changing a little
    /// (clock, cursor, blinking caret).
    pub fn similarity(&self, other: &Frame, tolerance: u8) -> f64 {
        if (self.width, self.height) != (other.width, other.height) || self.format != other.format {
            return 0.0;
        }
        let total = self.width as usize * self.height as usize;
        if total == 0 {
            return 1.0;
        }
        let mut same = 0usize;
        for row in 0..self.height as usize {
            let a = &self.data[row * self.stride..row * self.stride + self.width as usize * BPP];
            let b =
                &other.data[row * other.stride..row * other.stride + other.width as usize * BPP];
            same += a
                .as_chunks::<BPP>()
                .0
                .iter()
                .zip(b.as_chunks::<BPP>().0)
                .filter(|(p, q)| {
                    p.iter()
                        .zip(q.iter())
                        .all(|(x, y)| x.abs_diff(*y) <= tolerance)
                })
                .count();
        }
        same as f64 / total as f64
    }

    /// Pixels as tightly packed RGBA, whatever the source order.
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.width as usize * self.height as usize * BPP);
        for row in 0..self.height as usize {
            let line = &self.data[row * self.stride..row * self.stride + self.width as usize * BPP];
            match self.format {
                PixelFormat::Rgba8 => out.extend_from_slice(line),
                PixelFormat::Bgra8 => {
                    for px in line.as_chunks::<BPP>().0 {
                        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                    }
                }
            }
        }
        out
    }
}

/// One captured monitor (or window) and where its top-left corner sits on the
/// virtual desktop.
pub struct Placed {
    pub origin: (i32, i32),
    pub frame: Frame,
}

/// Compose `region` (virtual-desktop pixels) from the placed frames. Areas no
/// frame covers (gaps between monitors) stay black.
pub fn compose(pieces: &[Placed], region: Rect) -> Result<Frame> {
    if region.is_empty() {
        return Err(Error::Backend("empty capture region".into()));
    }
    let first = pieces
        .first()
        .ok_or_else(|| Error::Backend("nothing was captured".into()))?;
    let format = first.frame.format;
    let mut out = Frame::black(region.width, region.height, format, first.frame.pts_us);
    let mut painted = false;
    for p in pieces {
        if p.frame.format != format {
            return Err(Error::Backend("mixed pixel formats".into()));
        }
        let piece_rect = Rect::new(p.origin.0, p.origin.1, p.frame.width, p.frame.height);
        let Some(hit) = piece_rect.intersect(&region) else {
            continue;
        };
        painted = true;
        for row in 0..hit.height as usize {
            let src = (hit.y - piece_rect.y) as usize + row;
            let src_start = src * p.frame.stride + (hit.x - piece_rect.x) as usize * BPP;
            let dst = (hit.y - region.y) as usize + row;
            let dst_start = dst * out.stride + (hit.x - region.x) as usize * BPP;
            let len = hit.width as usize * BPP;
            out.data[dst_start..dst_start + len]
                .copy_from_slice(&p.frame.data[src_start..src_start + len]);
        }
    }
    if !painted {
        return Err(Error::Backend(
            "region is outside every captured screen".into(),
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, px: [u8; 4]) -> Frame {
        let mut f = Frame::black(w, h, PixelFormat::Bgra8, 0);
        for p in f.data.as_chunks_mut::<BPP>().0 {
            *p = px;
        }
        f
    }

    #[test]
    fn crop_copies_the_right_pixels() {
        let mut f = solid(4, 3, [1, 2, 3, 255]);
        let at = |x: usize, y: usize| y * f.stride + x * BPP;
        let i = at(2, 1);
        f.data[i..i + 4].copy_from_slice(&[9, 9, 9, 255]);
        let c = f.crop(Rect::new(2, 1, 2, 2)).unwrap();
        assert_eq!((c.width, c.height), (2, 2));
        assert_eq!(&c.data[0..4], &[9, 9, 9, 255]);
        assert_eq!(&c.data[4..8], &[1, 2, 3, 255]);
        assert!(f.crop(Rect::new(10, 10, 2, 2)).is_none());
    }

    #[test]
    fn crop_clamps_to_the_frame() {
        let f = solid(4, 4, [1, 1, 1, 255]);
        let c = f.crop(Rect::new(3, 3, 5, 5)).unwrap();
        assert_eq!((c.width, c.height), (1, 1));
    }

    #[test]
    fn similarity_tolerates_small_noise_and_rejects_size_changes() {
        let a = solid(4, 4, [100, 100, 100, 255]);
        let mut b = solid(4, 4, [103, 100, 100, 255]);
        assert_eq!(a.similarity(&b, 4), 1.0);
        assert_eq!(a.similarity(&b, 2), 0.0);
        b.data[0] = 200; // one pixel of sixteen is far off
        assert_eq!(a.similarity(&b, 4), 15.0 / 16.0);
        assert_eq!(a.similarity(&solid(2, 2, [100, 100, 100, 255]), 4), 0.0);
    }

    #[test]
    fn bgra_converts_to_rgba() {
        let f = solid(1, 1, [10, 20, 30, 255]);
        assert_eq!(f.to_rgba(), vec![30, 20, 10, 255]);
    }

    #[test]
    fn compose_spans_two_monitors_and_a_gap() {
        // Left monitor 0..2, a 1px gap, right monitor 3..5; capture all of it.
        let pieces = [
            Placed {
                origin: (0, 0),
                frame: solid(2, 1, [1, 0, 0, 255]),
            },
            Placed {
                origin: (3, 0),
                frame: solid(2, 1, [0, 2, 0, 255]),
            },
        ];
        let f = compose(&pieces, Rect::new(0, 0, 5, 1)).unwrap();
        let px = f.data.as_chunks::<4>().0;
        assert_eq!(px[0], [1, 0, 0, 255]);
        assert_eq!(px[2], [0, 0, 0, 255], "gap is black");
        assert_eq!(px[4], [0, 2, 0, 255]);
    }

    #[test]
    fn compose_handles_negative_origins() {
        // A monitor left of the primary has a negative x.
        let pieces = [Placed {
            origin: (-2, 0),
            frame: solid(2, 1, [5, 5, 5, 255]),
        }];
        let f = compose(&pieces, Rect::new(-1, 0, 1, 1)).unwrap();
        assert_eq!(&f.data[0..4], &[5, 5, 5, 255]);
    }

    #[test]
    fn compose_rejects_a_region_nothing_covers() {
        let pieces = [Placed {
            origin: (0, 0),
            frame: solid(2, 2, [1, 1, 1, 255]),
        }];
        assert!(compose(&pieces, Rect::new(50, 50, 4, 4)).is_err());
        assert!(compose(&[], Rect::new(0, 0, 1, 1)).is_err());
    }
}
