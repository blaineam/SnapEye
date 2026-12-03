//! Markup for screenshots: a document of shapes over a picture, and the rasteriser that burns
//! them in. Everything here is deterministic integer or fixed-formula pixel work, so tests compare
//! exact pixels and the saved file is the same on every machine.
//!
//! Redaction is real: [`Shape::Pixelate`] and [`Shape::Blur`] overwrite the pixels of the
//! rendered copy, and the original capture is never touched.

use crate::{
    backend::{Frame, PixelFormat},
    target::Rect,
};
use serde::{Deserialize, Serialize};

const BPP: usize = 4;

/// Straight (non-premultiplied) RGBA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shape {
    /// A line from `from` to `to` with the head at `to`.
    Arrow {
        from: (i32, i32),
        to: (i32, i32),
        color: Color,
        width: u32,
    },
    /// An outline, or filled when `fill` is set.
    Rect {
        rect: Rect,
        color: Color,
        width: u32,
        fill: bool,
    },
    Ellipse {
        rect: Rect,
        color: Color,
        width: u32,
    },
    /// Text with its top-left corner at `at`. `size` is the pixel height of a capital letter's
    /// cell (the built-in font is 7 rows tall, drawn at `size / 7` rounded up).
    Text {
        at: (i32, i32),
        text: String,
        color: Color,
        size: u32,
    },
    /// A translucent marker over the area.
    Highlight { rect: Rect, color: Color },
    /// Mosaic of `block` x `block` pixel squares: cannot be undone from the saved picture.
    Pixelate { rect: Rect, block: u32 },
    /// Strong box blur.
    Blur { rect: Rect, radius: u32 },
}

/// What the user built: shapes in drawing order, and an optional crop applied last.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub shapes: Vec<Shape>,
    pub crop: Option<Rect>,
}

impl Document {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| format!("not a markup document: {e}"))
    }

    /// Burn the shapes into a copy of `base`, then apply the crop.
    pub fn render(&self, base: &Frame) -> Frame {
        let mut f = base.clone();
        for s in &self.shapes {
            draw(&mut f, s);
        }
        match self.crop.and_then(|c| f.crop(c)) {
            Some(c) => c,
            None => f,
        }
    }
}

/// A document with undo and redo. Every edit is one step.
#[derive(Debug, Default)]
pub struct Editor {
    doc: Document,
    undo: Vec<Document>,
    redo: Vec<Document>,
}

impl Editor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    fn step(&mut self, f: impl FnOnce(&mut Document)) {
        self.undo.push(self.doc.clone());
        self.redo.clear();
        f(&mut self.doc);
    }

    pub fn add(&mut self, shape: Shape) {
        self.step(|d| d.shapes.push(shape));
    }

    pub fn set_crop(&mut self, crop: Option<Rect>) {
        self.step(|d| d.crop = crop);
    }

    /// Replace the whole document as one step (the window sends its state on each change).
    pub fn replace(&mut self, doc: Document) {
        if doc != self.doc {
            self.step(|d| *d = doc);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(prev) => {
                self.redo.push(std::mem::replace(&mut self.doc, prev));
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(&mut self.doc, next));
                true
            }
            None => false,
        }
    }
}

// ------------------------------------------------------------------ rasteriser

fn put(f: &mut Frame, x: i32, y: i32, c: Color, coverage: u32) {
    if x < 0 || y < 0 || x >= f.width as i32 || y >= f.height as i32 {
        return;
    }
    let a = (u32::from(c.a) * coverage + 127) / 255;
    if a == 0 {
        return;
    }
    let i = y as usize * f.stride + x as usize * BPP;
    let (r, b) = match f.format {
        PixelFormat::Rgba8 => (0, 2),
        PixelFormat::Bgra8 => (2, 0),
    };
    let px = &mut f.data[i..i + BPP];
    let mix = |d: u8, s: u8| ((u32::from(d) * (255 - a) + u32::from(s) * a + 127) / 255) as u8;
    px[r] = mix(px[r], c.r);
    px[1] = mix(px[1], c.g);
    px[b] = mix(px[b], c.b);
    px[3] = 255;
}

fn clip(f: &Frame, r: Rect) -> Option<Rect> {
    r.intersect(&Rect::new(0, 0, f.width, f.height))
}

fn fill_rect(f: &mut Frame, r: Rect, c: Color) {
    if let Some(r) = clip(f, r) {
        for y in r.y..r.y + r.height as i32 {
            for x in r.x..r.x + r.width as i32 {
                put(f, x, y, c, 255);
            }
        }
    }
}

fn stroke_rect(f: &mut Frame, r: Rect, c: Color, w: u32) {
    let w = w.max(1).min(r.width / 2 + 1).min(r.height / 2 + 1);
    let (x, y, rw, rh) = (r.x, r.y, r.width, r.height);
    fill_rect(f, Rect::new(x, y, rw, w), c);
    fill_rect(f, Rect::new(x, y + rh as i32 - w as i32, rw, w), c);
    let inner = rh.saturating_sub(2 * w);
    fill_rect(f, Rect::new(x, y + w as i32, w, inner), c);
    fill_rect(
        f,
        Rect::new(x + rw as i32 - w as i32, y + w as i32, w, inner),
        c,
    );
}

/// Distance from (px,py) to the segment a-b.
fn seg_dist(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

/// Draw a round-capped line, soft over its last pixel.
fn line(f: &mut Frame, a: (i32, i32), b: (i32, i32), c: Color, width: u32) {
    let half = width.max(1) as f32 / 2.0;
    let pad = half.ceil() as i32 + 1;
    let (x0, x1) = (a.0.min(b.0) - pad, a.0.max(b.0) + pad);
    let (y0, y1) = (a.1.min(b.1) - pad, a.1.max(b.1) + pad);
    let (fa, fb) = ((a.0 as f32, a.1 as f32), (b.0 as f32, b.1 as f32));
    for y in y0.max(0)..=y1.min(f.height as i32 - 1) {
        for x in x0.max(0)..=x1.min(f.width as i32 - 1) {
            let d = seg_dist(x as f32, y as f32, fa, fb);
            let cov = (half + 0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                put(f, x, y, c, (cov * 255.0).round() as u32);
            }
        }
    }
}

fn arrow(f: &mut Frame, from: (i32, i32), to: (i32, i32), c: Color, width: u32) {
    line(f, from, to, c, width);
    let (dx, dy) = ((to.0 - from.0) as f32, (to.1 - from.1) as f32);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return;
    }
    let head = (width as f32 * 4.0).max(12.0).min(len);
    let (ux, uy) = (dx / len, dy / len);
    let base = (to.0 as f32 - ux * head, to.1 as f32 - uy * head);
    let side = head * 0.5;
    let p1 = (base.0 - uy * side, base.1 + ux * side);
    let p2 = (base.0 + uy * side, base.1 - ux * side);
    let tip = (to.0 as f32, to.1 as f32);
    // Filled triangle by edge functions.
    let edge = |a: (f32, f32), b: (f32, f32), p: (f32, f32)| {
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
    };
    let (minx, maxx) = (
        tip.0.min(p1.0).min(p2.0).floor() as i32,
        tip.0.max(p1.0).max(p2.0).ceil() as i32,
    );
    let (miny, maxy) = (
        tip.1.min(p1.1).min(p2.1).floor() as i32,
        tip.1.max(p1.1).max(p2.1).ceil() as i32,
    );
    for y in miny..=maxy {
        for x in minx..=maxx {
            let p = (x as f32, y as f32);
            let (e0, e1, e2) = (edge(tip, p1, p), edge(p1, p2, p), edge(p2, tip, p));
            if (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0) {
                put(f, x, y, c, 255);
            }
        }
    }
}

fn ellipse(f: &mut Frame, r: Rect, c: Color, width: u32) {
    if r.is_empty() {
        return;
    }
    let (cx, cy) = (
        r.x as f32 + r.width as f32 / 2.0,
        r.y as f32 + r.height as f32 / 2.0,
    );
    let (rx, ry) = (r.width as f32 / 2.0, r.height as f32 / 2.0);
    let w = width.max(1) as f32;
    for y in r.y - 1..=r.y + r.height as i32 {
        for x in r.x - 1..=r.x + r.width as i32 {
            let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let outer = (px / rx).powi(2) + (py / ry).powi(2);
            let (irx, iry) = ((rx - w).max(0.0), (ry - w).max(0.0));
            let inner = if irx > 0.0 && iry > 0.0 {
                (px / irx).powi(2) + (py / iry).powi(2)
            } else {
                f32::INFINITY
            };
            if outer <= 1.0 && inner >= 1.0 {
                put(f, x, y, c, 255);
            }
        }
    }
}

fn pixelate(f: &mut Frame, r: Rect, block: u32) {
    let Some(r) = clip(f, r) else { return };
    let block = block.max(2) as i32;
    let (x1, y1) = (r.x + r.width as i32, r.y + r.height as i32);
    let mut by = r.y;
    while by < y1 {
        let bh = block.min(y1 - by);
        let mut bx = r.x;
        while bx < x1 {
            let bw = block.min(x1 - bx);
            let mut sum = [0u64; 3];
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let i = y as usize * f.stride + x as usize * BPP;
                    for (k, s) in sum.iter_mut().enumerate() {
                        *s += u64::from(f.data[i + k]);
                    }
                }
            }
            let n = (bw * bh) as u64;
            let avg = [0, 1, 2].map(|k| ((sum[k] + n / 2) / n) as u8);
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let i = y as usize * f.stride + x as usize * BPP;
                    f.data[i..i + 3].copy_from_slice(&avg);
                    f.data[i + 3] = 255;
                }
            }
            bx += block;
        }
        by += block;
    }
}

fn blur(f: &mut Frame, r: Rect, radius: u32) {
    let Some(r) = clip(f, r) else { return };
    let rad = radius.max(1) as i64;
    let (w, h) = (r.width as usize, r.height as usize);
    // Work on a copy of the region, three box passes per axis, edges clamped to the region so
    // nothing outside it bleeds in.
    let mut buf = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let i = (r.y as usize + y) * f.stride + (r.x as usize + x) * BPP;
            buf[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&f.data[i..i + 3]);
        }
    }
    for _ in 0..3 {
        for horizontal in [true, false] {
            let (lines, len) = if horizontal { (h, w) } else { (w, h) };
            let at = |l: usize, p: usize| {
                if horizontal {
                    (l * w + p) * 3
                } else {
                    (p * w + l) * 3
                }
            };
            let src = buf.clone();
            for l in 0..lines {
                for ch in 0..3 {
                    let mut sum: i64 = 0;
                    for k in -rad..=rad {
                        sum += i64::from(src[at(l, k.clamp(0, len as i64 - 1) as usize) + ch]);
                    }
                    let n = 2 * rad + 1;
                    for p in 0..len {
                        buf[at(l, p) + ch] = ((sum + n / 2) / n) as u8;
                        let add = (p as i64 + rad + 1).clamp(0, len as i64 - 1) as usize;
                        let sub = (p as i64 - rad).clamp(0, len as i64 - 1) as usize;
                        sum += i64::from(src[at(l, add) + ch]) - i64::from(src[at(l, sub) + ch]);
                    }
                }
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            let i = (r.y as usize + y) * f.stride + (r.x as usize + x) * BPP;
            f.data[i..i + 3].copy_from_slice(&buf[(y * w + x) * 3..(y * w + x) * 3 + 3]);
        }
    }
}

fn text(f: &mut Frame, at: (i32, i32), s: &str, c: Color, size: u32) {
    let scale = size.max(7).div_ceil(7) as i32;
    let mut x = at.0;
    let mut y = at.1;
    for ch in s.chars() {
        if ch == '\n' {
            x = at.0;
            y += 9 * scale;
            continue;
        }
        let code = if (' '..='~').contains(&ch) {
            ch as usize - 32
        } else {
            '?' as usize - 32
        };
        for (col, bits) in GLYPHS[code].iter().enumerate() {
            for row in 0..7 {
                if bits >> row & 1 == 1 {
                    fill_rect(
                        f,
                        Rect::new(
                            x + col as i32 * scale,
                            y + row * scale,
                            scale as u32,
                            scale as u32,
                        ),
                        c,
                    );
                }
            }
        }
        x += 6 * scale;
    }
}

/// Pixel size of `s` drawn at `size`, so the window can size its text box.
pub fn text_size(s: &str, size: u32) -> (u32, u32) {
    let scale = size.max(7).div_ceil(7);
    let lines: Vec<&str> = s.split('\n').collect();
    let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u32;
    (w * 6 * scale, (lines.len() as u32 * 9 - 2) * scale)
}

fn draw(f: &mut Frame, s: &Shape) {
    match s {
        Shape::Arrow {
            from,
            to,
            color,
            width,
        } => arrow(f, *from, *to, *color, *width),
        Shape::Rect {
            rect,
            color,
            width,
            fill,
        } => {
            if *fill {
                fill_rect(f, *rect, *color)
            } else {
                stroke_rect(f, *rect, *color, *width)
            }
        }
        Shape::Ellipse { rect, color, width } => ellipse(f, *rect, *color, *width),
        Shape::Text {
            at,
            text: t,
            color,
            size,
        } => text(f, *at, t, *color, *size),
        Shape::Highlight { rect, color } => {
            if let Some(r) = clip(f, *rect) {
                for y in r.y..r.y + r.height as i32 {
                    for x in r.x..r.x + r.width as i32 {
                        put(f, x, y, *color, 255);
                    }
                }
            }
        }
        Shape::Pixelate { rect, block } => pixelate(f, *rect, *block),
        Shape::Blur { rect, radius } => blur(f, *rect, *radius),
    }
}

/// Classic 5x7 font, ASCII 32 to 126. Each glyph is 5 columns; bit 0 is the top row.
#[rustfmt::skip]
pub static GLYPHS: [[u8; 5]; 95] = [
    [0x00,0x00,0x00,0x00,0x00],[0x00,0x00,0x5F,0x00,0x00],[0x00,0x07,0x00,0x07,0x00],[0x14,0x7F,0x14,0x7F,0x14],
    [0x24,0x2A,0x7F,0x2A,0x12],[0x23,0x13,0x08,0x64,0x62],[0x36,0x49,0x55,0x22,0x50],[0x00,0x05,0x03,0x00,0x00],
    [0x00,0x1C,0x22,0x41,0x00],[0x00,0x41,0x22,0x1C,0x00],[0x14,0x08,0x3E,0x08,0x14],[0x08,0x08,0x3E,0x08,0x08],
    [0x00,0x50,0x30,0x00,0x00],[0x08,0x08,0x08,0x08,0x08],[0x00,0x60,0x60,0x00,0x00],[0x20,0x10,0x08,0x04,0x02],
    [0x3E,0x51,0x49,0x45,0x3E],[0x00,0x42,0x7F,0x40,0x00],[0x42,0x61,0x51,0x49,0x46],[0x21,0x41,0x45,0x4B,0x31],
    [0x18,0x14,0x12,0x7F,0x10],[0x27,0x45,0x45,0x45,0x39],[0x3C,0x4A,0x49,0x49,0x30],[0x01,0x71,0x09,0x05,0x03],
    [0x36,0x49,0x49,0x49,0x36],[0x06,0x49,0x49,0x29,0x1E],[0x00,0x36,0x36,0x00,0x00],[0x00,0x56,0x36,0x00,0x00],
    [0x08,0x14,0x22,0x41,0x00],[0x14,0x14,0x14,0x14,0x14],[0x00,0x41,0x22,0x14,0x08],[0x02,0x01,0x51,0x09,0x06],
    [0x32,0x49,0x79,0x41,0x3E],[0x7E,0x11,0x11,0x11,0x7E],[0x7F,0x49,0x49,0x49,0x36],[0x3E,0x41,0x41,0x41,0x22],
    [0x7F,0x41,0x41,0x22,0x1C],[0x7F,0x49,0x49,0x49,0x41],[0x7F,0x09,0x09,0x09,0x01],[0x3E,0x41,0x49,0x49,0x7A],
    [0x7F,0x08,0x08,0x08,0x7F],[0x00,0x41,0x7F,0x41,0x00],[0x20,0x40,0x41,0x3F,0x01],[0x7F,0x08,0x14,0x22,0x41],
    [0x7F,0x40,0x40,0x40,0x40],[0x7F,0x02,0x0C,0x02,0x7F],[0x7F,0x04,0x08,0x10,0x7F],[0x3E,0x41,0x41,0x41,0x3E],
    [0x7F,0x09,0x09,0x09,0x06],[0x3E,0x41,0x51,0x21,0x5E],[0x7F,0x09,0x19,0x29,0x46],[0x46,0x49,0x49,0x49,0x31],
    [0x01,0x01,0x7F,0x01,0x01],[0x3F,0x40,0x40,0x40,0x3F],[0x1F,0x20,0x40,0x20,0x1F],[0x3F,0x40,0x38,0x40,0x3F],
    [0x63,0x14,0x08,0x14,0x63],[0x07,0x08,0x70,0x08,0x07],[0x61,0x51,0x49,0x45,0x43],[0x00,0x7F,0x41,0x41,0x00],
    [0x02,0x04,0x08,0x10,0x20],[0x00,0x41,0x41,0x7F,0x00],[0x04,0x02,0x01,0x02,0x04],[0x40,0x40,0x40,0x40,0x40],
    [0x00,0x01,0x02,0x04,0x00],[0x20,0x54,0x54,0x54,0x78],[0x7F,0x48,0x44,0x44,0x38],[0x38,0x44,0x44,0x44,0x20],
    [0x38,0x44,0x44,0x48,0x7F],[0x38,0x54,0x54,0x54,0x18],[0x08,0x7E,0x09,0x01,0x02],[0x0C,0x52,0x52,0x52,0x3E],
    [0x7F,0x08,0x04,0x04,0x78],[0x00,0x44,0x7D,0x40,0x00],[0x20,0x40,0x44,0x3D,0x00],[0x7F,0x10,0x28,0x44,0x00],
    [0x00,0x41,0x7F,0x40,0x00],[0x7C,0x04,0x18,0x04,0x78],[0x7C,0x08,0x04,0x04,0x78],[0x38,0x44,0x44,0x44,0x38],
    [0x7C,0x14,0x14,0x14,0x08],[0x08,0x14,0x14,0x18,0x7C],[0x7C,0x08,0x04,0x04,0x08],[0x48,0x54,0x54,0x54,0x20],
    [0x04,0x3F,0x44,0x40,0x20],[0x3C,0x40,0x40,0x20,0x7C],[0x1C,0x20,0x40,0x20,0x1C],[0x3C,0x40,0x30,0x40,0x3C],
    [0x44,0x28,0x10,0x28,0x44],[0x0C,0x50,0x50,0x50,0x3C],[0x44,0x64,0x54,0x4C,0x44],[0x00,0x08,0x36,0x41,0x00],
    [0x00,0x00,0x7F,0x00,0x00],[0x00,0x41,0x36,0x08,0x00],[0x10,0x08,0x08,0x10,0x08],
];

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color::rgb(255, 0, 0);

    fn grey(w: u32, h: u32) -> Frame {
        let mut f = Frame::black(w, h, PixelFormat::Rgba8, 0);
        for p in f.data.as_chunks_mut::<4>().0 {
            *p = [100, 100, 100, 255];
        }
        f
    }

    fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
        let i = y as usize * f.stride + x as usize * 4;
        f.data[i..i + 4].try_into().unwrap()
    }

    fn doc(shape: Shape) -> Document {
        Document {
            shapes: vec![shape],
            crop: None,
        }
    }

    #[test]
    fn rect_outline_and_fill() {
        let r = Rect::new(10, 10, 20, 20);
        let out = doc(Shape::Rect {
            rect: r,
            color: RED,
            width: 3,
            fill: false,
        })
        .render(&grey(50, 50));
        assert_eq!(px(&out, 10, 10), [255, 0, 0, 255], "corner");
        assert_eq!(px(&out, 12, 20), [255, 0, 0, 255], "left edge, 3 thick");
        assert_eq!(px(&out, 13, 20), [100, 100, 100, 255], "inside untouched");
        assert_eq!(px(&out, 9, 9), [100, 100, 100, 255], "outside untouched");
        let out = doc(Shape::Rect {
            rect: r,
            color: RED,
            width: 3,
            fill: true,
        })
        .render(&grey(50, 50));
        assert_eq!(px(&out, 20, 20), [255, 0, 0, 255]);
    }

    #[test]
    fn bgra_frames_get_the_right_channels() {
        let mut f = grey(8, 8);
        f.format = PixelFormat::Bgra8;
        let out = doc(Shape::Rect {
            rect: Rect::new(0, 0, 8, 8),
            color: Color::rgb(10, 20, 30),
            width: 1,
            fill: true,
        })
        .render(&f);
        assert_eq!(px(&out, 4, 4), [30, 20, 10, 255]);
    }

    #[test]
    fn shapes_off_the_edge_are_clipped_not_a_panic() {
        let d = Document {
            shapes: vec![
                Shape::Rect {
                    rect: Rect::new(-10, -10, 100, 100),
                    color: RED,
                    width: 2,
                    fill: false,
                },
                Shape::Arrow {
                    from: (-50, -50),
                    to: (200, 200),
                    color: RED,
                    width: 4,
                },
                Shape::Text {
                    at: (45, 45),
                    text: "hi".into(),
                    color: RED,
                    size: 14,
                },
                Shape::Pixelate {
                    rect: Rect::new(30, 30, 100, 100),
                    block: 4,
                },
                Shape::Blur {
                    rect: Rect::new(-5, -5, 100, 100),
                    radius: 3,
                },
                Shape::Ellipse {
                    rect: Rect::new(-20, -20, 200, 200),
                    color: RED,
                    width: 3,
                },
            ],
            crop: None,
        };
        let out = d.render(&grey(50, 50));
        assert_eq!((out.width, out.height), (50, 50));
    }

    #[test]
    fn arrow_has_a_line_and_a_head_and_leaves_the_rest() {
        let out = doc(Shape::Arrow {
            from: (5, 25),
            to: (45, 25),
            color: RED,
            width: 3,
        })
        .render(&grey(50, 50));
        assert_eq!(px(&out, 20, 25), [255, 0, 0, 255], "shaft");
        assert_eq!(px(&out, 44, 25), [255, 0, 0, 255], "tip");
        assert_eq!(
            px(&out, 36, 29),
            [255, 0, 0, 255],
            "head is wider than the shaft"
        );
        assert_eq!(
            px(&out, 20, 31),
            [100, 100, 100, 255],
            "away from the shaft"
        );
        assert_eq!(px(&out, 5, 5), [100, 100, 100, 255]);
    }

    #[test]
    fn ellipse_ring() {
        let out = doc(Shape::Ellipse {
            rect: Rect::new(10, 10, 30, 30),
            color: RED,
            width: 2,
        })
        .render(&grey(50, 50));
        assert_eq!(px(&out, 10, 25), [255, 0, 0, 255], "left of the ring");
        assert_eq!(px(&out, 25, 25), [100, 100, 100, 255], "centre empty");
        assert_eq!(px(&out, 10, 10), [100, 100, 100, 255], "corner outside");
    }

    #[test]
    fn highlight_blends_and_keeps_the_picture_visible() {
        let hl = Color {
            r: 0,
            g: 200,
            b: 255,
            a: 100,
        };
        let out = doc(Shape::Highlight {
            rect: Rect::new(0, 0, 10, 10),
            color: hl,
        })
        .render(&grey(20, 20));
        let p = px(&out, 5, 5);
        assert!(p[0] < 100 && p[2] > 100 && p[1] > 100, "{p:?}");
        assert_eq!(px(&out, 15, 15), [100, 100, 100, 255]);
    }

    #[test]
    fn text_draws_pixels_inside_its_box_only() {
        let (w, h) = text_size("Hi", 14);
        let out = doc(Shape::Text {
            at: (10, 10),
            text: "Hi".into(),
            color: RED,
            size: 14,
        })
        .render(&grey(80, 40));
        let red = (0..40u32)
            .flat_map(|y| (0..80u32).map(move |x| (x, y)))
            .filter(|&(x, y)| px(&out, x, y) == [255, 0, 0, 255])
            .collect::<Vec<_>>();
        assert!(red.len() > 20, "something is drawn");
        assert!(
            red.iter()
                .all(|&(x, y)| x >= 10 && x < 10 + w && y >= 10 && y < 10 + h),
            "inside {w}x{h}"
        );
        assert_eq!(text_size("a\nbb", 7), (12, 16));
    }

    #[test]
    fn text_is_deterministic() {
        let d = doc(Shape::Text {
            at: (2, 2),
            text: "SnapEye 1.0!".into(),
            color: RED,
            size: 21,
        });
        assert_eq!(d.render(&grey(300, 60)).data, d.render(&grey(300, 60)).data);
    }

    fn noisy(w: u32, h: u32) -> Frame {
        let mut f = grey(w, h);
        for (i, p) in f.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = ((i * 37) % 251) as u8;
            *p = [v, 255 - v, v / 2, 255];
        }
        f
    }

    #[test]
    fn pixelate_flattens_blocks_and_leaves_outside() {
        let base = noisy(40, 40);
        let out = doc(Shape::Pixelate {
            rect: Rect::new(8, 8, 16, 16),
            block: 8,
        })
        .render(&base);
        assert_eq!(px(&out, 8, 8), px(&out, 15, 15), "one block, one colour");
        assert_ne!(px(&out, 8, 8), px(&out, 16, 8), "next block differs");
        assert_eq!(px(&out, 7, 8), px(&base, 7, 8));
        assert_eq!(px(&out, 24, 24), px(&base, 24, 24));
        // The covered detail is gone: no pixel of the region still equals its original unless
        // the block average happened to match it.
        let kept = (8..24)
            .flat_map(|y| (8..24).map(move |x| (x, y)))
            .filter(|&(x, y)| px(&out, x, y) == px(&base, x, y))
            .count();
        assert!(kept < 20, "{kept} of 256 survived");
    }

    #[test]
    fn blur_smooths_inside_and_stays_inside() {
        let mut base = grey(40, 40);
        for y in 0..40 {
            for x in 0..40 {
                let i = y * base.stride + x * 4;
                let v = if (x + y) % 2 == 0 { 0 } else { 255 };
                base.data[i..i + 3].copy_from_slice(&[v, v, v]);
            }
        }
        let out = doc(Shape::Blur {
            rect: Rect::new(10, 10, 20, 20),
            radius: 4,
        })
        .render(&base);
        let p = px(&out, 20, 20);
        assert!(
            (100..160).contains(&p[0]),
            "checkerboard averages to mid grey, got {p:?}"
        );
        assert_eq!(px(&out, 9, 20), px(&base, 9, 20));
        assert_eq!(px(&out, 30, 20), px(&base, 30, 20));
    }

    #[test]
    fn crop_is_applied_last_and_burns_what_was_drawn() {
        let d = Document {
            shapes: vec![Shape::Rect {
                rect: Rect::new(0, 0, 30, 30),
                color: RED,
                width: 1,
                fill: true,
            }],
            crop: Some(Rect::new(20, 20, 20, 20)),
        };
        let out = d.render(&grey(50, 50));
        assert_eq!((out.width, out.height), (20, 20));
        assert_eq!(px(&out, 0, 0), [255, 0, 0, 255]);
        assert_eq!(px(&out, 15, 15), [100, 100, 100, 255]);
    }

    #[test]
    fn the_original_capture_is_not_modified() {
        let base = grey(20, 20);
        let before = base.data.clone();
        let _ = doc(Shape::Pixelate {
            rect: Rect::new(0, 0, 20, 20),
            block: 4,
        })
        .render(&base);
        assert_eq!(base.data, before);
    }

    #[test]
    fn document_round_trips_through_json() {
        let d = Document {
            shapes: vec![
                Shape::Arrow {
                    from: (1, 2),
                    to: (3, 4),
                    color: RED,
                    width: 5,
                },
                Shape::Rect {
                    rect: Rect::new(1, 2, 3, 4),
                    color: RED,
                    width: 2,
                    fill: true,
                },
                Shape::Ellipse {
                    rect: Rect::new(1, 2, 3, 4),
                    color: RED,
                    width: 2,
                },
                Shape::Text {
                    at: (9, 9),
                    text: "héllo \"x\"\n!".into(),
                    color: RED,
                    size: 20,
                },
                Shape::Highlight {
                    rect: Rect::new(0, 0, 5, 5),
                    color: Color {
                        r: 1,
                        g: 2,
                        b: 3,
                        a: 4,
                    },
                },
                Shape::Pixelate {
                    rect: Rect::new(0, 0, 5, 5),
                    block: 6,
                },
                Shape::Blur {
                    rect: Rect::new(0, 0, 5, 5),
                    radius: 7,
                },
            ],
            crop: Some(Rect::new(1, 1, 9, 9)),
        };
        assert_eq!(Document::from_json(&d.to_json()).unwrap(), d);
        assert!(Document::from_json("{\"shapes\":[{\"type\":\"nope\"}]}").is_err());
        assert!(d.to_json().contains("\"type\":\"arrow\""));
    }

    #[test]
    fn undo_and_redo() {
        let mut e = Editor::new();
        assert!(!e.can_undo() && !e.undo() && !e.redo());
        let s1 = Shape::Highlight {
            rect: Rect::new(0, 0, 2, 2),
            color: RED,
        };
        let s2 = Shape::Blur {
            rect: Rect::new(0, 0, 2, 2),
            radius: 2,
        };
        e.add(s1.clone());
        e.add(s2.clone());
        e.set_crop(Some(Rect::new(0, 0, 1, 1)));
        assert_eq!(e.document().shapes.len(), 2);
        assert!(e.undo());
        assert_eq!(e.document().crop, None);
        assert!(e.undo());
        assert_eq!(e.document().shapes, vec![s1.clone()]);
        assert!(e.can_redo() && e.redo());
        assert_eq!(e.document().shapes, vec![s1.clone(), s2]);
        // A new edit forgets the redo branch.
        e.undo();
        e.add(Shape::Rect {
            rect: Rect::new(0, 0, 1, 1),
            color: RED,
            width: 1,
            fill: true,
        });
        assert!(!e.can_redo());
        let same = e.document().clone();
        let depth = e.undo.len();
        e.replace(same);
        assert_eq!(e.undo.len(), depth, "an unchanged document is not a step");
    }
}
