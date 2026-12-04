//! The bug: a corner brand mark drawn over the program, per output, after the switcher, the
//! transitions and the titles. The program is rendered once, clean; each output that carries a
//! mark gets a copy with the mark blended in (a few thousand pixels, well under a millisecond).
//!
//! The mark is scaled to its final size once and cached (an SVG is drawn at that size, so it is
//! crisp at any canvas), held as premultiplied linear light, and blended in linear light so the
//! edges and the fades look right on any background.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::SystemTime;

use studio_core::bug::BugDraw;

use crate::frame::Frame;
use crate::htmltitle::{load_image, rasterize_svg, Img};

/// sRGB byte -> linear light.
fn to_linear_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0f32; 256];
        for (i, v) in t.iter_mut().enumerate() {
            let c = i as f32 / 255.0;
            *v = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
        }
        t
    })
}

const FROM_LINEAR_STEPS: usize = 4096;

/// Linear light (0..1, in `FROM_LINEAR_STEPS` steps) -> sRGB byte.
fn from_linear_lut() -> &'static [u8; FROM_LINEAR_STEPS + 1] {
    static LUT: OnceLock<[u8; FROM_LINEAR_STEPS + 1]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0u8; FROM_LINEAR_STEPS + 1];
        for (i, v) in t.iter_mut().enumerate() {
            let l = i as f32 / FROM_LINEAR_STEPS as f32;
            let c = if l <= 0.003_130_8 {
                l * 12.92
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            };
            *v = (c * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
        t
    })
}

/// A mark at some size: premultiplied linear RGBA, row by row.
pub(crate) struct Scaled {
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) px: Vec<f32>,
}

/// What is known about one mark's file.
struct Cached {
    /// Size and time of the file when it was read, to notice a replaced logo.
    stamp: (u64, Option<SystemTime>),
    /// The picture at its own size (an SVG: at the size it declares).
    natural: (u32, u32),
    svg: Option<Vec<u8>>,
    /// Premultiplied linear at the natural size (a raster).
    raster: Option<Scaled>,
    scaled: Option<Scaled>,
}

/// Draws marks onto frames; keeps each mark's scaled picture.
#[derive(Default)]
pub struct BugPainter {
    cache: HashMap<String, Cached>,
}

pub(crate) fn premultiplied_linear(img: &Img) -> Scaled {
    let lut = to_linear_lut();
    let mut px = Vec::with_capacity(img.rgba.len());
    for p in img.rgba.as_chunks::<4>().0 {
        let a = f32::from(p[3]) / 255.0;
        px.extend([
            lut[p[0] as usize] * a,
            lut[p[1] as usize] * a,
            lut[p[2] as usize] * a,
            a,
        ]);
    }
    Scaled {
        w: img.w,
        h: img.h,
        px,
    }
}

/// Scale premultiplied linear pixels to `w` x `h`: the area under each new pixel averaged
/// (exact for a shrink, bilinear for a stretch), so edges are crisp without ringing.
pub(crate) fn scale(src: &Scaled, w: u32, h: u32) -> Scaled {
    if (src.w, src.h) == (w, h) {
        return Scaled {
            w,
            h,
            px: src.px.clone(),
        };
    }
    // Horizontal pass into (w x src.h), then vertical.
    let pass = |input: &[f32], iw: usize, ih: usize, ow: usize, horizontal: bool| -> Vec<f32> {
        let (n_in, n_out) = if horizontal { (iw, ow) } else { (ih, ow) };
        let lines = if horizontal { ih } else { iw };
        let mut out = if horizontal {
            vec![0f32; ow * ih * 4]
        } else {
            vec![0f32; iw * ow * 4]
        };
        let ratio = n_in as f32 / n_out as f32;
        for o in 0..n_out {
            let mut taps: Vec<(usize, f32)> = Vec::new();
            if ratio >= 1.0 {
                // A shrink: the span under the new pixel, each old pixel by how much it covers.
                let (a, b) = (o as f32 * ratio, (o + 1) as f32 * ratio);
                for i in a.floor() as usize..(b.ceil() as usize).min(n_in) {
                    let cover = ((i + 1) as f32).min(b) - (i as f32).max(a);
                    taps.push((i, cover.max(0.0)));
                }
            } else {
                // A stretch: between the two nearest old pixels.
                let c = (o as f32 + 0.5) * ratio - 0.5;
                let i0 = c.floor();
                let f = c - i0;
                let at = |i: f32| (i.max(0.0) as usize).min(n_in - 1);
                taps.push((at(i0), 1.0 - f));
                taps.push((at(i0 + 1.0), f));
            }
            let sum: f32 = taps.iter().map(|t| t.1).sum::<f32>().max(1e-6);
            for line in 0..lines {
                let mut acc = [0f32; 4];
                for &(i, wgt) in &taps {
                    let idx = if horizontal {
                        (line * iw + i) * 4
                    } else {
                        (i * iw + line) * 4
                    };
                    for c in 0..4 {
                        acc[c] += input[idx + c] * wgt;
                    }
                }
                let oidx = if horizontal {
                    (line * ow + o) * 4
                } else {
                    (o * iw + line) * 4
                };
                for c in 0..4 {
                    out[oidx + c] = acc[c] / sum;
                }
            }
        }
        out
    };
    let (iw, ih) = (src.w as usize, src.h as usize);
    let mid = pass(&src.px, iw, ih, w as usize, true);
    let out = pass(&mid, w as usize, ih, h as usize, false);
    Scaled { w, h, px: out }
}

fn stamp(path: &str) -> (u64, Option<SystemTime>) {
    std::fs::metadata(path).map_or((0, None), |m| (m.len(), m.modified().ok()))
}

impl BugPainter {
    pub fn new() -> Self {
        Self::default()
    }

    /// The mark's picture size, loading it if needed; `None` if the file cannot be read.
    pub(crate) fn natural(&mut self, path: &str) -> Option<(u32, u32)> {
        let now = stamp(path);
        if self.cache.get(path).is_none_or(|c| c.stamp != now) {
            let bytes = std::fs::read(path).ok()?;
            let is_svg = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).contains("<svg");
            let entry = if is_svg {
                let img = rasterize_svg(&bytes, None)?;
                Cached {
                    stamp: now,
                    natural: (img.w, img.h),
                    svg: Some(bytes),
                    raster: None,
                    scaled: None,
                }
            } else {
                let img = load_image(path, None, None)?;
                Cached {
                    stamp: now,
                    natural: (img.w, img.h),
                    svg: None,
                    raster: Some(premultiplied_linear(&img)),
                    scaled: None,
                }
            };
            self.cache.insert(path.to_string(), entry);
        }
        self.cache.get(path).map(|c| c.natural)
    }

    /// The mark at `w` x `h`, from the cache when the size has not changed.
    pub(crate) fn at_size(&mut self, path: &str, w: u32, h: u32) -> Option<&Scaled> {
        self.natural(path)?;
        let c = self.cache.get_mut(path)?;
        if c.scaled.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
            c.scaled = if let Some(svg) = &c.svg {
                // Drawn at the final size, so it is as crisp as it can be.
                rasterize_svg(svg, Some((w, h))).map(|img| premultiplied_linear(&img))
            } else {
                c.raster.as_ref().map(|r| scale(r, w, h))
            };
        }
        c.scaled.as_ref()
    }

    /// Blend the marks into `frame` (straight RGBA, opaque). A mark whose file cannot be read is
    /// skipped; the program never stops for a missing logo.
    pub fn paint(&mut self, frame: &mut Frame, draws: &[BugDraw]) {
        for d in draws {
            let canvas = (frame.width, frame.height);
            let Some(nat) = self.natural(&d.mark.image) else {
                continue;
            };
            let r = d.rect(canvas, nat);
            let (w, h) = (
                ((r.w * canvas.0 as f32).round() as u32).clamp(1, canvas.0),
                ((r.h * canvas.1 as f32).round() as u32).clamp(1, canvas.1),
            );
            let x0 = ((r.x * canvas.0 as f32).round() as u32).min(canvas.0 - w);
            let y0 = ((r.y * canvas.1 as f32).round() as u32).min(canvas.1 - h);
            let alpha = d.alpha.clamp(0.0, 1.0);
            let Some(m) = self.at_size(&d.mark.image, w, h) else {
                continue;
            };
            blend(frame, m, x0 as i32, y0 as i32, alpha);
        }
    }

    /// A copy of `frame` with the marks, or `None` when there is nothing to draw (the caller
    /// then uses `frame` as it is, without a copy).
    pub fn painted(&mut self, frame: &Frame, draws: &[BugDraw]) -> Option<Frame> {
        if draws.is_empty() {
            return None;
        }
        let mut f = frame.clone();
        self.paint(&mut f, draws);
        Some(f)
    }
}

pub(crate) fn blend(frame: &mut Frame, m: &Scaled, x0: i32, y0: i32, alpha: f32) {
    let to_lin = to_linear_lut();
    let from_lin = from_linear_lut();
    let (fw, fh) = (frame.width as i32, frame.height as i32);
    for row in 0..m.h as i32 {
        let y = y0 + row;
        if y < 0 || y >= fh {
            continue;
        }
        for col in 0..m.w as i32 {
            let x = x0 + col;
            if x < 0 || x >= fw {
                continue;
            }
            let si = (row as usize * m.w as usize + col as usize) * 4;
            let s = &m.px[si..si + 4];
            let a = s[3] * alpha;
            if a <= 0.0 {
                continue;
            }
            let di = (y as usize * fw as usize + x as usize) * 4;
            let d = &mut frame.rgba[di..di + 4];
            for c in 0..3 {
                // premultiplied source, scaled by the opacity, over the program.
                let lin = s[c] * alpha + to_lin[d[c] as usize] * (1.0 - a);
                let i = (lin.clamp(0.0, 1.0) * FROM_LINEAR_STEPS as f32 + 0.5) as usize;
                d[c] = from_lin[i.min(FROM_LINEAR_STEPS)];
            }
        }
    }
}
