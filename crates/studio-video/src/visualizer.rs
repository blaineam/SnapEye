//! A picture for a show with no cameras (a podcast, an audio stream): bars or a waveform moving
//! with the mix, over a colour, with an optional logo or cover picture in the middle. Fed the
//! program's sound from any thread; drawn small (the compositor scales it up) so it costs little.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use studio_core::time::Micros;

use crate::frame::Frame;
use crate::sources::VideoSource;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualizerStyle {
    /// Bands from low to high pitch, rising and falling.
    Bars,
    /// The sound's shape as a line.
    Wave,
}

/// Samples kept for drawing: a little under a tenth of a second.
const WINDOW: usize = 4096;

/// The sending end: push the mix (mono, 48 kHz) from any thread.
#[derive(Clone)]
pub struct VisualizerFeed(Arc<Mutex<VecDeque<f32>>>, Arc<std::sync::atomic::AtomicU8>);

impl VisualizerFeed {
    /// The style now in force.
    pub fn style(&self) -> VisualizerStyle {
        if self.1.load(std::sync::atomic::Ordering::Relaxed) == 1 {
            VisualizerStyle::Wave
        } else {
            VisualizerStyle::Bars
        }
    }

    /// Change the style of the picture, from any thread.
    pub fn set_style(&self, style: VisualizerStyle) {
        self.1.store(
            u8::from(style == VisualizerStyle::Wave),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    pub fn push(&self, mono: &[f32]) {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        q.extend(mono.iter().copied());
        while q.len() > WINDOW {
            q.pop_front();
        }
    }
}

pub struct VisualizerSource {
    feed: Arc<Mutex<VecDeque<f32>>>,
    style_cell: Arc<std::sync::atomic::AtomicU8>,
    size: (u32, u32),
    style: VisualizerStyle,
    background: [u8; 3],
    color: [u8; 3],
    cover: Option<Frame>,
    levels: Vec<f32>,
}

const BANDS: usize = 40;

impl VisualizerSource {
    /// `cover` is a logo or cover picture drawn in the middle (shrunk to a third of the height).
    pub fn new(
        size: (u32, u32),
        style: VisualizerStyle,
        cover: Option<Frame>,
    ) -> (VisualizerSource, VisualizerFeed) {
        let feed = Arc::new(Mutex::new(VecDeque::new()));
        let cell = Arc::new(std::sync::atomic::AtomicU8::new(u8::from(
            style == VisualizerStyle::Wave,
        )));
        (
            VisualizerSource {
                feed: feed.clone(),
                style_cell: cell.clone(),
                size,
                style,
                background: [15, 23, 42],
                color: [125, 211, 252],
                cover,
                levels: vec![0.0; BANDS],
            },
            VisualizerFeed(feed, cell),
        )
    }

    /// Loudness of `x` near `hz` (Goertzel), 0 to about 1.
    fn band(x: &[f32], hz: f32) -> f32 {
        let w = 2.0 * std::f32::consts::PI * hz / 48_000.0;
        let c = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        let n = x.len() as f32;
        for (i, v) in x.iter().enumerate() {
            let hann = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n).cos();
            let s = v * hann + c * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        ((s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt() / (n * 0.25)).min(2.0)
    }

    fn draw(&mut self, samples: &[f32]) -> Frame {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let [br, bg, bb] = self.background;
        let mut px = [br, bg, bb, 255].repeat(w * h);
        let [cr, cg, cb] = self.color;
        let mut set = |x: usize, y: usize| {
            if x < w && y < h {
                let i = (y * w + x) * 4;
                px[i..i + 4].copy_from_slice(&[cr, cg, cb, 255]);
            }
        };
        match self.style {
            VisualizerStyle::Bars => {
                let tail = &samples[samples.len().saturating_sub(2048)..];
                for (b, level) in self.levels.iter_mut().enumerate() {
                    // 60 Hz to 12 kHz, evenly spaced on a log scale.
                    let hz = 60.0 * (200f32).powf(b as f32 / (BANDS - 1) as f32);
                    let target = if tail.len() < 256 {
                        0.0
                    } else {
                        // dB scale, so quiet speech still moves the bars.
                        let db = 20.0 * (Self::band(tail, hz) + 1e-4).log10();
                        ((db + 60.0) / 60.0).clamp(0.0, 1.0)
                    };
                    // Quick to rise, slow to fall.
                    *level = if target > *level {
                        target
                    } else {
                        *level * 0.85 + target * 0.15
                    };
                }
                let slot = w / BANDS;
                for (b, level) in self.levels.iter().enumerate() {
                    let bar_h = (level * h as f32 * 0.45) as usize;
                    let x0 = b * slot + slot / 5;
                    for y in 0..bar_h {
                        for x in x0..(x0 + slot * 3 / 5).min(w) {
                            set(x, h - h / 8 - y);
                        }
                    }
                }
            }
            VisualizerStyle::Wave => {
                let n = samples.len().clamp(1, 1024);
                let tail = &samples[samples.len() - n.min(samples.len())..];
                let mid = h as f32 / 2.0;
                let mut prev = mid;
                for x in 0..w {
                    let v = tail
                        .get(x * tail.len().max(1) / w.max(1))
                        .copied()
                        .unwrap_or(0.0)
                        .clamp(-1.0, 1.0);
                    let y = mid - v * h as f32 * 0.35;
                    let (a, b) = (prev.min(y) as usize, prev.max(y) as usize);
                    for yy in a..=b.max(a) + 1 {
                        set(x, yy);
                    }
                    prev = y;
                }
            }
        }
        let mut f = Frame::new(w as u32, h as u32, px, 0);
        if let Some(c) = &self.cover {
            let ch = (h as f32 / 3.0) as u32;
            let cw = ((c.width as f32 * ch as f32 / c.height.max(1) as f32) as u32).max(1);
            let small = c.scaled(cw, ch);
            let (x0, y0) = (
                (w as u32 - cw.min(w as u32)) / 2,
                (h as u32 / 6).min(h as u32),
            );
            for y in 0..ch.min(h as u32 - y0) {
                for x in 0..cw.min(w as u32 - x0) {
                    let si = ((y * cw + x) * 4) as usize;
                    let di = (((y0 + y) as usize * w) + (x0 + x) as usize) * 4;
                    let a = u32::from(small.rgba[si + 3]);
                    for k in 0..3 {
                        f.rgba[di + k] = ((u32::from(small.rgba[si + k]) * a
                            + u32::from(f.rgba[di + k]) * (255 - a))
                            / 255) as u8;
                    }
                }
            }
        }
        f
    }
}

impl VideoSource for VisualizerSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        self.style = if self.style_cell.load(std::sync::atomic::Ordering::Relaxed) == 1 {
            VisualizerStyle::Wave
        } else {
            VisualizerStyle::Bars
        };
        let samples: Vec<f32> = {
            let q = self.feed.lock().unwrap_or_else(|e| e.into_inner());
            q.iter().copied().collect()
        };
        let mut f = self.draw(&samples);
        f.pts = now;
        Some(f)
    }
    fn size(&self) -> Option<(u32, u32)> {
        Some(self.size)
    }
    fn describe(&self) -> String {
        "Audio visualizer".into()
    }
}
