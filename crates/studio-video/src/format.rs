//! Output formats: one show, several shapes. The program is drawn once at the project's canvas
//! (usually 16:9); an output can be a different shape (9:16 for a vertical stream, 1:1, 4:5) cut
//! out of it: the middle, a rectangle the operator drew, or a window that follows a camera's
//! place in the scene on air, eased so it glides rather than jumps.
//!
//! The bug and the overlays are drawn after the crop, on the output's own canvas, so they sit in
//! the corner of the vertical picture. (With a stream delay the window follows the live camera,
//! not the delayed picture.)

use serde::{Deserialize, Serialize};
use studio_core::scene::Rect;

use crate::frame::Frame;

/// The shapes people ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasPreset {
    /// 16:9, 1920 x 1080.
    Wide,
    /// 9:16, 1080 x 1920 (phones, shorts, reels).
    Vertical,
    /// 1:1, 1080 x 1080.
    Square,
    /// 4:5, 1080 x 1350 (feed posts).
    Portrait,
}

impl CanvasPreset {
    pub fn parse(s: &str) -> Option<CanvasPreset> {
        Some(match s.trim() {
            "16:9" | "wide" => CanvasPreset::Wide,
            "9:16" | "vertical" => CanvasPreset::Vertical,
            "1:1" | "square" => CanvasPreset::Square,
            "4:5" | "portrait" => CanvasPreset::Portrait,
            _ => return None,
        })
    }

    pub fn size(self) -> (u32, u32) {
        match self {
            CanvasPreset::Wide => (1920, 1080),
            CanvasPreset::Vertical => (1080, 1920),
            CanvasPreset::Square => (1080, 1080),
            CanvasPreset::Portrait => (1080, 1350),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            CanvasPreset::Wide => "16:9",
            CanvasPreset::Vertical => "9:16",
            CanvasPreset::Square => "1:1",
            CanvasPreset::Portrait => "4:5",
        }
    }
}

/// Which part of the program an output shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum CropMode {
    /// The middle.
    Center,
    /// A rectangle in canvas units (0..1). Its middle is kept and the window is made the shape of
    /// the output around it, as large as fits inside the rectangle.
    Manual(Rect),
    /// Follow where this source's layer is in the scene on air (the middle when it is not there).
    FollowSource { source: String },
    /// Follow the topmost visible layer of the scene on air.
    FollowProgram,
}

/// An output's own shape and what it shows of the program.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputFormat {
    pub width: u32,
    pub height: u32,
    pub crop: CropMode,
    /// How quickly a following window catches up, per tick: 1.0 jumps, 0.1 glides.
    pub follow_speed: f32,
}

impl OutputFormat {
    pub fn preset(p: CanvasPreset, crop: CropMode) -> OutputFormat {
        let (width, height) = p.size();
        OutputFormat {
            width,
            height,
            crop,
            follow_speed: 0.12,
        }
    }
}

/// The window (in program pixels) an output shows: `x, y, w, h`.
pub type Window = (f32, f32, f32, f32);

/// The largest window of the output's shape that fits the program, centred on `(cx, cy)` (canvas
/// units) and kept inside it; `limit` (canvas units) shrinks it to fit a rectangle.
pub fn window_for(
    program: (u32, u32),
    out: (u32, u32),
    center: (f32, f32),
    limit: Option<Rect>,
) -> Window {
    let (pw, ph) = (program.0 as f32, program.1 as f32);
    let aspect = out.0.max(1) as f32 / out.1.max(1) as f32;
    // The biggest window of that shape on the program, or inside the limiting rectangle.
    let (bw, bh) = match limit {
        Some(r) => (r.w.max(0.01) * pw, r.h.max(0.01) * ph),
        None => (pw, ph),
    };
    let (w, h) = if bw / bh > aspect {
        (bh * aspect, bh)
    } else {
        (bw, bw / aspect)
    };
    let x = (center.0 * pw - w / 2.0).clamp(0.0, (pw - w).max(0.0));
    let y = (center.1 * ph - h / 2.0).clamp(0.0, (ph - h).max(0.0));
    (x, y, w, h)
}

/// A window of `f` scaled to `w` x `h` with bilinear sampling in fixed point: fast enough for a
/// vertical 1080 x 1920 picture every tick.
pub fn crop_scale(f: &Frame, win: Window, w: u32, h: u32) -> Frame {
    let (w, h) = (w.max(1), h.max(1));
    let (fw, fh) = (f.width as i32, f.height as i32);
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let (sx, sy) = (win.2 / w as f32, win.3 / h as f32);
    // Columns once: the two source columns and the weight of the second, in 1/256ths.
    let cols: Vec<(usize, usize, u32)> = (0..w)
        .map(|x| {
            let u = (win.0 + (x as f32 + 0.5) * sx - 0.5).clamp(0.0, (fw - 1) as f32);
            let x0 = u.floor() as i32;
            let x1 = (x0 + 1).min(fw - 1);
            (x0 as usize, x1 as usize, ((u - x0 as f32) * 256.0) as u32)
        })
        .collect();
    for y in 0..h as usize {
        let v = (win.1 + (y as f32 + 0.5) * sy - 0.5).clamp(0.0, (fh - 1) as f32);
        let y0 = v.floor() as i32;
        let y1 = (y0 + 1).min(fh - 1);
        let wy = ((v - y0 as f32) * 256.0) as u32;
        let (r0, r1) = (
            y0 as usize * f.width as usize,
            y1 as usize * f.width as usize,
        );
        let row = &mut out[y * w as usize * 4..(y + 1) * w as usize * 4];
        for (x, &(a, b, wx)) in cols.iter().enumerate() {
            for c in 0..4 {
                let p = |r: usize, col: usize| u32::from(f.rgba[(r + col) * 4 + c]);
                let top = p(r0, a) * (256 - wx) + p(r0, b) * wx;
                let bot = p(r1, a) * (256 - wx) + p(r1, b) * wx;
                row[x * 4 + c] = ((top * (256 - wy) + bot * wy) >> 16) as u8;
            }
        }
    }
    Frame::new(w, h, out, f.pts)
}

/// The eased centre of a following window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Follow {
    cur: Option<(f32, f32)>,
}

impl Follow {
    /// Move towards `target` (canvas units) by `speed`; the first call snaps there.
    pub fn step(&mut self, target: (f32, f32), speed: f32) -> (f32, f32) {
        let s = speed.clamp(0.01, 1.0);
        let c = match self.cur {
            None => target,
            Some((x, y)) => (x + (target.0 - x) * s, y + (target.1 - y) * s),
        };
        self.cur = Some(c);
        c
    }
}

/// Where an output's window should look (canvas units) for `crop`, given the scene on air: the
/// middle, the rectangle's middle, or the middle of the layer being followed.
pub fn target_center(
    project: &studio_core::project::Project,
    on_air: Option<&str>,
    crop: &CropMode,
) -> (f32, f32) {
    let scene = on_air.and_then(|id| project.scene(id));
    let layer_center = |pick: &dyn Fn(&studio_core::scene::Layer) -> bool| {
        scene
            .and_then(|sc| sc.layers.iter().rev().find(|l| l.visible && pick(l)))
            .map(|l| {
                let r = l.transform.rect;
                (r.x + r.w / 2.0, r.y + r.h / 2.0)
            })
    };
    match crop {
        CropMode::Center => (0.5, 0.5),
        CropMode::Manual(r) => (r.x + r.w / 2.0, r.y + r.h / 2.0),
        CropMode::FollowSource { source } => {
            layer_center(&|l| &l.source == source).unwrap_or((0.5, 0.5))
        }
        CropMode::FollowProgram => layer_center(&|_| true).unwrap_or((0.5, 0.5)),
    }
}

/// The picture an output gets from the program picture `frame` with its window looking at
/// `center`.
pub fn shaped(frame: &Frame, fmt: &OutputFormat, center: (f32, f32)) -> Frame {
    let limit = match &fmt.crop {
        CropMode::Manual(r) => Some(*r),
        _ => None,
    };
    let win = window_for(
        (frame.width, frame.height),
        (fmt.width, fmt.height),
        center,
        limit,
    );
    crop_scale(frame, win, fmt.width, fmt.height)
}
