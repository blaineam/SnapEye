//! Video scopes as pure functions over a picture: waveform, RGB parade, vectorscope, histogram.
//! Each returns counts the UI draws however it likes; [`to_gray`] makes a quick 8-bit image.

use crate::Picture;

/// A grid of counts, `cols` wide and `rows` tall, row 0 at the TOP (the highest signal level).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    pub counts: Vec<u32>,
}

impl Grid {
    fn new(cols: usize, rows: usize) -> Grid {
        Grid {
            cols,
            rows,
            counts: vec![0; cols * rows],
        }
    }

    pub fn at(&self, col: usize, row: usize) -> u32 {
        self.counts[row * self.cols + col]
    }

    fn bump(&mut self, col: usize, level: u8) {
        let row = self.rows - 1 - (usize::from(level) * (self.rows - 1) / 255);
        self.counts[row * self.cols + col] += 1;
    }
}

fn luma8(p: [u8; 3]) -> u8 {
    // Rec.709 weights on the encoded values, which is what a video waveform monitor shows.
    ((2126 * u32::from(p[0]) + 7152 * u32::from(p[1]) + 722 * u32::from(p[2])) / 10_000) as u8
}

/// Luma waveform: one column of the picture per scope column, level on the vertical axis.
pub fn waveform(pic: Picture<'_>, cols: usize, rows: usize) -> Grid {
    let mut g = Grid::new(cols, rows);
    for y in 0..pic.height {
        for x in 0..pic.width {
            let col = (x as usize * cols / pic.width as usize).min(cols - 1);
            g.bump(col, luma8(pic.px(x, y)));
        }
    }
    g
}

/// RGB parade: three waveforms side by side (R, G, B), each `cols` wide, so the grid is `3 * cols` wide.
pub fn parade(pic: Picture<'_>, cols: usize, rows: usize) -> Grid {
    let mut g = Grid::new(cols * 3, rows);
    for y in 0..pic.height {
        for x in 0..pic.width {
            let col = (x as usize * cols / pic.width as usize).min(cols - 1);
            let p = pic.px(x, y);
            for (k, v) in p.iter().enumerate() {
                g.bump(k * cols + col, *v);
            }
        }
    }
    g
}

/// Vectorscope: Cb on the horizontal axis, Cr on the vertical (up is more red), `size` square.
/// Neutral lands in the centre.
pub fn vectorscope(pic: Picture<'_>, size: usize) -> Grid {
    let mut g = Grid::new(size, size);
    for y in 0..pic.height {
        for x in 0..pic.width {
            let p = pic.px(x, y);
            let (r, gr, b) = (
                f32::from(p[0]) / 255.0,
                f32::from(p[1]) / 255.0,
                f32::from(p[2]) / 255.0,
            );
            let yy = 0.2126 * r + 0.7152 * gr + 0.0722 * b;
            let cb = (b - yy) / 1.8556; // -0.5..0.5
            let cr = (r - yy) / 1.5748;
            let cx = (((cb + 0.5) * (size - 1) as f32).round() as usize).min(size - 1);
            let cy = (((0.5 - cr) * (size - 1) as f32).round() as usize).min(size - 1);
            g.counts[cy * size + cx] += 1;
        }
    }
    g
}

/// R, G, B and luma histograms of encoded values.
pub fn histogram(pic: Picture<'_>) -> [Vec<u32>; 4] {
    let mut h = [
        vec![0u32; 256],
        vec![0u32; 256],
        vec![0u32; 256],
        vec![0u32; 256],
    ];
    for y in 0..pic.height {
        for x in 0..pic.width {
            let p = pic.px(x, y);
            for k in 0..3 {
                h[k][p[k] as usize] += 1;
            }
            h[3][luma8(p) as usize] += 1;
        }
    }
    h
}

/// Counts to an 8-bit grey image with a square-root response so sparse traces show.
pub fn to_gray(g: &Grid) -> Vec<u8> {
    let max = g.counts.iter().copied().max().unwrap_or(1).max(1) as f32;
    g.counts
        .iter()
        .map(|&c| ((c as f32 / max).sqrt() * 255.0) as u8)
        .collect()
}
