//! Live thumbnails for the operator's strip: a small picture of every source and every scene at a
//! few frames a second, made from the newest source pictures with a strided box sample (a few
//! thousand pixel reads each, no GPU round trip, no copy of the big picture). A scene's thumbnail
//! is its visible layers placed from their rectangles over black (cropping and mirroring are
//! followed; rotation, keys, titles and overlays are not: it is a strip, not a monitor).

use std::collections::BTreeMap;

use studio_core::project::Project;
use studio_core::time::Micros;

use crate::frame::Frame;

/// What to make thumbnails of, and how often.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbRequest {
    /// Source ids.
    pub sources: Vec<String>,
    /// Scene ids.
    pub scenes: Vec<String>,
    /// Width of each thumbnail (the height follows the picture, or the canvas for scenes).
    pub max_w: u32,
    /// Thumbnails per second (5 to 10 is plenty for a strip).
    pub fps: u32,
}

/// Makes the thumbnails; keeps the newest of each.
#[derive(Default)]
pub struct Thumbnails {
    req: Option<ThumbRequest>,
    last_at: Option<Micros>,
    newest: BTreeMap<String, Frame>,
}

/// A picture shrunk to `w` x `h`: each new pixel is the mean of four samples spread over the area
/// it covers. Cheap at any size of source, and good enough for a thumbnail.
pub fn shrink(f: &Frame, w: u32, h: u32) -> Frame {
    let (w, h) = (w.max(1), h.max(1));
    let (sw, sh) = (f.width as usize, f.height as usize);
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    let (cx, cy) = (sw as f32 / w as f32, sh as f32 / h as f32);
    for y in 0..h as usize {
        for x in 0..w as usize {
            let mut acc = [0u32; 4];
            for (ox, oy) in [(0.25f32, 0.25f32), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let sx = (((x as f32 + ox) * cx) as usize).min(sw - 1);
                let sy = (((y as f32 + oy) * cy) as usize).min(sh - 1);
                let i = (sy * sw + sx) * 4;
                for c in 0..4 {
                    acc[c] += u32::from(f.rgba[i + c]);
                }
            }
            out.extend(acc.map(|a| (a / 4) as u8));
        }
    }
    Frame::new(w, h, out, f.pts)
}

impl Thumbnails {
    pub fn set_request(&mut self, req: Option<ThumbRequest>) {
        if req != self.req {
            self.last_at = None;
            if req.is_none() {
                self.newest.clear();
            }
            self.req = req;
        }
    }

    pub fn request(&self) -> Option<&ThumbRequest> {
        self.req.as_ref()
    }

    /// The newest thumbnail of a source or scene.
    pub fn get(&self, id: &str) -> Option<&Frame> {
        self.newest.get(id)
    }

    pub fn all(&self) -> &BTreeMap<String, Frame> {
        &self.newest
    }

    /// Make this round's thumbnails if one is due at `now` and the tick is not behind; returns
    /// the ones made (ids with their new pictures).
    pub fn update(
        &mut self,
        now: Micros,
        sources: &BTreeMap<String, Frame>,
        project: &Project,
        behind: bool,
    ) -> Vec<String> {
        let Some(req) = self.req.clone() else {
            return Vec::new();
        };
        let period = 1_000_000 / u64::from(req.fps.clamp(1, 30));
        // A tick that is running behind skips the strip's pictures, but never for more than a
        // second: a machine whose every tick is slow (a software renderer) still gets them.
        let held_off = behind && self.last_at.is_some_and(|t| now < t + 1_000_000);
        if held_off || self.last_at.is_some_and(|t| now < t + period) {
            return Vec::new();
        }
        self.last_at = Some(now);
        let mut made = Vec::new();
        let mut small: BTreeMap<&str, Frame> = BTreeMap::new();
        // Every source any asked-for scene needs, as well as the ones asked for themselves.
        let mut want: Vec<&str> = req.sources.iter().map(String::as_str).collect();
        for sc in req.scenes.iter().filter_map(|id| project.scene(id)) {
            for l in &sc.layers {
                want.push(l.source.as_str());
            }
        }
        want.sort_unstable();
        want.dedup();
        for id in want {
            if let Some(f) = sources.get(id) {
                let h = ((req.max_w as f32 * f.height as f32 / f.width.max(1) as f32).round()
                    as u32)
                    .max(1);
                small.insert(id, shrink(f, req.max_w, h));
            }
        }
        for id in &req.sources {
            if let Some(t) = small.get(id.as_str()) {
                self.newest.insert(id.clone(), t.clone());
                made.push(id.clone());
            }
        }
        let canvas = &project.canvas;
        let (tw, th) = (
            req.max_w,
            ((req.max_w as f32 * canvas.height as f32 / canvas.width.max(1) as f32).round() as u32)
                .max(1),
        );
        for id in &req.scenes {
            let Some(sc) = project.scene(id) else {
                continue;
            };
            let mut px = [0u8, 0, 0, 255].repeat(tw as usize * th as usize);
            for l in sc.layers.iter().filter(|l| l.visible) {
                if let Some(src) = small.get(l.source.as_str()) {
                    place(&mut px, (tw, th), src, l);
                }
            }
            self.newest.insert(id.clone(), Frame::new(tw, th, px, now));
            made.push(id.clone());
        }
        made
    }
}

/// Draw one layer's thumbnail into the scene thumbnail: its rectangle, its crop and mirror, its
/// opacity.
fn place(px: &mut [u8], size: (u32, u32), src: &Frame, l: &studio_core::scene::Layer) {
    let (tw, th) = (size.0 as f32, size.1 as f32);
    let r = l.transform.rect;
    let (x0, y0) = ((r.x * tw).round() as i32, (r.y * th).round() as i32);
    let (w, h) = (
        ((r.w * tw).round() as i32).max(1),
        ((r.h * th).round() as i32).max(1),
    );
    let c = l.transform.crop;
    let (sw, sh) = (src.width as f32, src.height as f32);
    // The part of the picture that is shown.
    let (cl, ct) = (c.left.clamp(0.0, 0.95), c.top.clamp(0.0, 0.95));
    let (cr, cb) = (c.right.clamp(0.0, 0.95), c.bottom.clamp(0.0, 0.95));
    let (vx, vy) = (cl * sw, ct * sh);
    let (vw, vh) = (
        ((1.0 - cl - cr) * sw).max(1.0),
        ((1.0 - ct - cb) * sh).max(1.0),
    );
    let a = l.opacity.clamp(0.0, 1.0);
    for y in 0..h {
        let ty = y0 + y;
        if ty < 0 || ty >= size.1 as i32 {
            continue;
        }
        for x in 0..w {
            let tx = x0 + x;
            if tx < 0 || tx >= size.0 as i32 {
                continue;
            }
            let u = if l.transform.mirror {
                1.0 - (x as f32 + 0.5) / w as f32
            } else {
                (x as f32 + 0.5) / w as f32
            };
            let v = (y as f32 + 0.5) / h as f32;
            let sx = ((vx + u * vw) as usize).min(src.width as usize - 1);
            let sy = ((vy + v * vh) as usize).min(src.height as usize - 1);
            let si = (sy * src.width as usize + sx) * 4;
            let di = (ty as usize * size.0 as usize + tx as usize) * 4;
            let sa = f32::from(src.rgba[si + 3]) / 255.0 * a;
            for k in 0..3 {
                px[di + k] =
                    (f32::from(src.rgba[si + k]) * sa + f32::from(px[di + k]) * (1.0 - sa)) as u8;
            }
        }
    }
}
