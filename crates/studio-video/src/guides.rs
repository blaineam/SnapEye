//! Guides for the operator's preview only: title-safe and action-safe boxes, the rule of thirds,
//! a centre cross, and markers for the shapes an output may be cut to (16:9, 9:16, 4:5, 1:1).
//! Drawn by [`crate::engine::Engine::frame_for`] for the preview output; never on the stream, the
//! recording or any other output.

use crate::format::CanvasPreset;
use crate::frame::Frame;

/// Which guides are on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guides {
    /// 3.5% in from every edge.
    pub action_safe: bool,
    /// 5% in from every edge.
    pub title_safe: bool,
    pub thirds: bool,
    pub center_cross: bool,
    /// Shape markers: the biggest box of each shape that fits, centred.
    pub aspects: Vec<CanvasPreset>,
}

impl Guides {
    pub fn any(&self) -> bool {
        self.action_safe
            || self.title_safe
            || self.thirds
            || self.center_cross
            || !self.aspects.is_empty()
    }
}

/// A one pixel line in white with a dark edge, so it shows on any picture.
fn dot(f: &mut Frame, x: i32, y: i32, white: bool) {
    if x < 0 || y < 0 || x >= f.width as i32 || y >= f.height as i32 {
        return;
    }
    let i = (y as usize * f.width as usize + x as usize) * 4;
    for c in 0..3 {
        let v = f32::from(f.rgba[i + c]);
        f.rgba[i + c] = if white {
            (v * 0.25 + 255.0 * 0.75) as u8
        } else {
            (v * 0.55) as u8
        };
    }
}

fn hline(f: &mut Frame, x0: i32, x1: i32, y: i32) {
    for x in x0..=x1 {
        dot(f, x, y + 1, false);
        dot(f, x, y, true);
    }
}

fn vline(f: &mut Frame, x: i32, y0: i32, y1: i32) {
    for y in y0..=y1 {
        dot(f, x + 1, y, false);
        dot(f, x, y, true);
    }
}

fn rect(f: &mut Frame, x0: i32, y0: i32, x1: i32, y1: i32) {
    hline(f, x0, x1, y0);
    hline(f, x0, x1, y1);
    vline(f, x0, y0, y1);
    vline(f, x1, y0, y1);
}

/// Draw the guides on `f`.
pub fn paint(f: &mut Frame, g: &Guides) {
    let (w, h) = (f.width as i32, f.height as i32);
    let mut inset = |pct: f32| {
        let (ix, iy) = ((w as f32 * pct) as i32, (h as f32 * pct) as i32);
        rect(f, ix, iy, w - 1 - ix, h - 1 - iy);
    };
    if g.action_safe {
        inset(0.035);
    }
    if g.title_safe {
        inset(0.05);
    }
    if g.thirds {
        for k in 1..3 {
            vline(f, w * k / 3, 0, h - 1);
            hline(f, 0, w - 1, h * k / 3);
        }
    }
    if g.center_cross {
        let (cx, cy, arm) = (w / 2, h / 2, (w.min(h) / 20).max(4));
        hline(f, cx - arm, cx + arm, cy);
        vline(f, cx, cy - arm, cy + arm);
    }
    for a in &g.aspects {
        let (aw, ah) = a.size();
        let aspect = aw as f32 / ah as f32;
        let (bw, bh) = if w as f32 / h as f32 > aspect {
            (h as f32 * aspect, h as f32)
        } else {
            (w as f32, w as f32 / aspect)
        };
        let (x0, y0) = (
            ((w as f32 - bw) / 2.0) as i32,
            ((h as f32 - bh) / 2.0) as i32,
        );
        rect(f, x0, y0, x0 + bw as i32 - 1, y0 + bh as i32 - 1);
    }
}
