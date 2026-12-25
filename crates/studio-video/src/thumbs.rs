//! Live thumbnails for the operator's strip: a small picture of every source and every scene at a
//! few frames a second, made from the newest source pictures with a strided box sample (a few
//! thousand pixel reads each, no GPU round trip, no copy of the big picture). A scene's thumbnail
//! is what it would put on the program: its layout's tiles (or its plain layers) in drawing
//! order, fitted as the compositor fits them, with crops, mirroring, opacity and tile borders.
//! A source's own orientation (`source_orient`: crop, mirror, turn) is applied as the compositor
//! applies it, except that a turn goes to the nearest quarter: a fine straightening angle is
//! invisible at strip size. A layer's own rotation, keys, titles and overlays are left out (it is a
//! strip, not a monitor).

use std::collections::BTreeMap;

use studio_core::layout::TileLayer;
use studio_core::project::Project;
use studio_core::time::Micros;

use crate::compositor::{fit_anchored, merge_crop, FACE_ANCHOR_Y};
use crate::frame::Frame;
use crate::program::shown_whole;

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
        scene_tiles: &dyn Fn(&str) -> Vec<TileLayer>,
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
        let scenes: Vec<(&String, Vec<TileLayer>)> = req
            .scenes
            .iter()
            .filter(|id| project.scene(id).is_some())
            .map(|id| {
                let mut tiles = scene_tiles(id);
                tiles.sort_by_key(|t| t.z);
                (id, tiles)
            })
            .collect();
        for (_, tiles) in &scenes {
            want.extend(tiles.iter().map(|t| t.layer.source.as_str()));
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
                // Also under its own key: a scene made with `source_add {scene: true}` has the same id as its source, and
                // its thumbnail (made below) replaces the bare id. `source:<id>` stays the raw, unturned, uncropped
                // picture, the backdrop the Effects panel draws its crop box on.
                let key = source_key(id);
                self.newest.insert(key.clone(), t.clone());
                made.push(key);
            }
        }
        let canvas = &project.canvas;
        let (tw, th) = (
            req.max_w,
            ((req.max_w as f32 * canvas.height as f32 / canvas.width.max(1) as f32).round() as u32)
                .max(1),
        );
        let whole: Vec<String> = shown_whole(project).collect();
        // Each source stood up once as its orientation says, for every scene that shows it.
        let mut turned: BTreeMap<&str, Frame> = BTreeMap::new();
        for (id, src) in &small {
            if let Some(o) = project.orientations.get(*id) {
                if quarter(o.turn_deg) != 0 {
                    turned.insert(id, oriented(src, o));
                }
            }
        }
        for (id, tiles) in &scenes {
            let mut px = [0u8, 0, 0, 255].repeat(tw as usize * th as usize);
            for tile in tiles.iter().filter(|t| t.layer.visible) {
                let source = tile.layer.source.as_str();
                let Some(src) = small.get(source) else {
                    continue;
                };
                let whole = whole.contains(&tile.layer.source);
                match (project.orientations.get(source), turned.get(source)) {
                    // Turned: already cropped, mirrored and turned; the layer's own crop is not used (as the compositor).
                    (_, Some(t)) => {
                        let mut tile = tile.clone();
                        tile.layer.transform.crop = Default::default();
                        place(&mut px, (tw, th), t, &tile, whole, 0.5);
                    }
                    (Some(o), None) => {
                        let mut tile = tile.clone();
                        let c = tile.layer.transform.crop;
                        let m = merge_crop(o.crop, [c.left, c.top, c.right, c.bottom]);
                        tile.layer.transform.crop = studio_core::scene::Crop {
                            left: m[0],
                            top: m[1],
                            right: m[2],
                            bottom: m[3],
                        };
                        tile.layer.transform.mirror ^= o.mirror;
                        place(&mut px, (tw, th), src, &tile, whole, anchor(&tile));
                    }
                    (None, None) => place(&mut px, (tw, th), src, tile, whole, anchor(tile)),
                }
            }
            self.newest
                .insert((*id).clone(), Frame::new(tw, th, px, now));
            made.push((*id).clone());
        }
        made
    }
}

/// A clockwise turn to the nearest quarter: 0, 90, 180 or 270.
pub fn quarter(turn_deg: f32) -> u32 {
    ((turn_deg.rem_euclid(360.0) / 90.0).round() as u32 % 4) * 90
}

/// A small source picture stood up as `o` says: cropped (fractions of its own sides), mirrored,
/// then turned clockwise to the nearest quarter.
pub fn oriented(src: &Frame, o: &studio_core::scene::Orientation) -> Frame {
    let (sw, sh) = (src.width as f32, src.height as f32);
    let c = o.crop;
    let x0 = (c.left.clamp(0.0, 0.9) * sw) as u32;
    let y0 = (c.top.clamp(0.0, 0.9) * sh) as u32;
    let w = (((1.0 - c.left - c.right).clamp(0.1, 1.0) * sw).round() as u32)
        .clamp(1, src.width - x0.min(src.width - 1));
    let h = (((1.0 - c.top - c.bottom).clamp(0.1, 1.0) * sh).round() as u32)
        .clamp(1, src.height - y0.min(src.height - 1));
    let q = quarter(o.turn_deg);
    let (ow, oh) = if q == 90 || q == 270 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; ow as usize * oh as usize * 4];
    for y in 0..oh {
        for x in 0..ow {
            // Where this output pixel comes from in the cropped (and mirrored) picture.
            let (cx, cy) = match q {
                90 => (y, h - 1 - x),
                180 => (w - 1 - x, h - 1 - y),
                270 => (w - 1 - y, x),
                _ => (x, y),
            };
            let cx = if o.mirror { w - 1 - cx } else { cx };
            let si = (((y0 + cy) * src.width + x0 + cx) * 4) as usize;
            let di = ((y * ow + x) * 4) as usize;
            out[di..di + 4].copy_from_slice(&src.rgba[si..si + 4]);
        }
    }
    Frame::new(ow, oh, out, src.pts)
}

/// The key a source's own thumbnail is also kept under (`source:<id>`), apart from a scene of the same id.
pub fn source_key(id: &str) -> String {
    format!("source:{id}")
}

/// Draw one tile into the scene thumbnail: its rectangle, its fit, crop and mirror, its opacity
/// and its border.
/// The vertical trim a tile takes: the upper part kept for a tile smaller than the canvas, even for a whole-canvas one.
fn anchor(tile: &TileLayer) -> f32 {
    let r = tile.layer.transform.rect;
    if r.w < 0.99 || r.h < 0.99 {
        FACE_ANCHOR_Y
    } else {
        0.5
    }
}

/// A turned source is centred (as the compositor turns it); others keep the upper part (`anchor_y`).
fn place(
    px: &mut [u8],
    size: (u32, u32),
    src: &Frame,
    tile: &TileLayer,
    whole: bool,
    anchor_y: f32,
) {
    let (tw, th) = (size.0 as f32, size.1 as f32);
    let l = &tile.layer;
    let r = l.transform.rect;
    let c = l.transform.crop;
    let crop = [c.left, c.top, c.right, c.bottom].map(|v| v.clamp(0.0, 0.95));
    let (crop, draw) = fit_anchored(
        crop,
        (src.width, src.height),
        [r.w * tw, r.h * th],
        whole,
        anchor_y,
    );
    let x0 = (r.x * tw + (r.w * tw - draw[0]) / 2.0).round() as i32;
    let y0 = (r.y * th + (r.h * th - draw[1]) / 2.0).round() as i32;
    let (w, h) = (
        (draw[0].round() as i32).max(1),
        (draw[1].round() as i32).max(1),
    );
    // The part of the picture that is shown.
    let (sw, sh) = (src.width as f32, src.height as f32);
    let (vx, vy) = (crop[0] * sw, crop[1] * sh);
    let (vw, vh) = (
        ((1.0 - crop[0] - crop[2]) * sw).max(1.0),
        ((1.0 - crop[1] - crop[3]) * sh).max(1.0),
    );
    let border = tile.style.border.map(|b| {
        let width = ((b.width * tw).round() as i32).max(1);
        (width, b.color)
    });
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
            let edge = border.filter(|(b, _)| x < *b || y < *b || x >= w - *b || y >= h - *b);
            let (rgb, sa) = match edge {
                Some((_, color)) => (color, a),
                None => (
                    [src.rgba[si], src.rgba[si + 1], src.rgba[si + 2]],
                    f32::from(src.rgba[si + 3]) / 255.0 * a,
                ),
            };
            for k in 0..3 {
                px[di + k] = (f32::from(rgb[k]) * sa + f32::from(px[di + k]) * (1.0 - sa)) as u8;
            }
        }
    }
}
