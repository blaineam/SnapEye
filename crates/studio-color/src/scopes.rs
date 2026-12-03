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

/// Which trace a [`render`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Waveform,
    Parade,
    Vectorscope,
}

/// Draw a scope as an RGBA8 picture the size of the grid: a dark plate, graticule lines (0, 25, 50,
/// 75 and 100 per cent for the waveforms; the ring and the six colour targets for the vectorscope),
/// and the trace with a square-root response. Waveform traces are green, parade traces are tinted
/// red, green and blue in thirds, the vectorscope trace is white.
pub fn render(g: &Grid, kind: Kind) -> Vec<u8> {
    let (w, h) = (g.cols, g.rows);
    let mut o = vec![0u8; w * h * 4];
    for px in o.as_chunks_mut::<4>().0 {
        *px = [14, 16, 20, 255];
    }
    let line = |o: &mut Vec<u8>, x: usize, y: usize, c: [u8; 3]| {
        if x < w && y < h {
            let i = (y * w + x) * 4;
            o[i..i + 3].copy_from_slice(&c);
        }
    };
    let grat = [58, 64, 74];
    match kind {
        Kind::Waveform | Kind::Parade => {
            for pct in [0usize, 25, 50, 75, 100] {
                let y = (h - 1) - pct * (h - 1) / 100;
                for x in 0..w {
                    line(&mut o, x, y, grat);
                }
            }
        }
        Kind::Vectorscope => {
            let c = (w - 1) as f32 / 2.0;
            for step in 0..720 {
                let a = step as f32 * std::f32::consts::TAU / 720.0;
                line(
                    &mut o,
                    (c + c * 0.75 * a.cos()) as usize,
                    (c - c * 0.75 * a.sin()) as usize,
                    grat,
                );
            }
            // 75 % colour bars: Cb/Cr of each target (Rec.709), drawn as small squares.
            for rgb in [
                [0.75f32, 0.0, 0.0],
                [0.0, 0.75, 0.0],
                [0.0, 0.0, 0.75],
                [0.0, 0.75, 0.75],
                [0.75, 0.0, 0.75],
                [0.75, 0.75, 0.0],
            ] {
                let y = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
                let (cb, cr) = ((rgb[2] - y) / 1.8556, (rgb[0] - y) / 1.5748);
                let (cx, cy) = (
                    ((cb + 0.5) * (w - 1) as f32).round() as i32,
                    ((0.5 - cr) * (h - 1) as f32).round() as i32,
                );
                for d in -2..=2i32 {
                    for (dx, dy) in [(d, -2), (d, 2), (-2, d), (2, d)] {
                        let (x, yy) = (cx + dx, cy + dy);
                        if x >= 0 && yy >= 0 {
                            line(&mut o, x as usize, yy as usize, [96, 104, 118]);
                        }
                    }
                }
            }
        }
    }
    let max = g.counts.iter().copied().max().unwrap_or(1).max(1) as f32;
    for row in 0..h {
        for col in 0..w {
            let t = (g.at(col, row) as f32 / max).sqrt();
            if t <= 0.0 {
                continue;
            }
            let tint: [f32; 3] = match kind {
                Kind::Waveform => [0.35, 1.0, 0.45],
                Kind::Vectorscope => [1.0, 1.0, 1.0],
                Kind::Parade => match col * 3 / w {
                    0 => [1.0, 0.3, 0.3],
                    1 => [0.3, 1.0, 0.35],
                    _ => [0.35, 0.5, 1.0],
                },
            };
            let i = (row * w + col) * 4;
            for k in 0..3 {
                let v = f32::from(o[i + k]) + tint[k] * t * 255.0;
                o[i + k] = v.min(255.0) as u8;
            }
        }
    }
    o
}
