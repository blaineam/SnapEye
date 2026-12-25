//! Designed titles, drawn: each layer of a [`Design`] is laid out once with the HTML title renderer
//! ([`crate::htmltitle`]) at its final pixel size and kept; the animation is then done here by
//! moving, scaling, fading and cropping those pictures per frame (`Design::pose`), so an entrance
//! costs a blend per layer, not a layout. What goes into a picture (words, fonts, colours, size)
//! is the cache key.

use std::collections::HashMap;

use studio_core::design::{
    parse_color, Align, Design, Dir, Fill, Fit, ImageFit, Layer, LayerKind, ShapeKind, ShapeLayer,
    TextLayer,
};
use studio_core::overlay::OverlayDraw;

use crate::bug::{blend, premultiplied_linear, scale, Scaled};
use crate::frame::Frame;
use crate::htmltitle::Img;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn css(c: &str) -> String {
    match parse_color(c) {
        Some([r, g, b, a]) => format!("rgba({r},{g},{b},{:.3})", f32::from(a) / 255.0),
        None => "rgba(0,0,0,0)".into(),
    }
}

/// A picture the size of a layer, straight RGBA.
fn blank(w: u32, h: u32) -> Img {
    Img {
        w,
        h,
        rgba: vec![0; w as usize * h as usize * 4],
    }
}

/// `src` over `dst` at (`x`, `y`) (straight alpha, 8 bits).
fn over(dst: &mut Img, src: &Img, x: i32, y: i32) {
    for sy in 0..src.h as i32 {
        let dy = y + sy;
        if dy < 0 || dy >= dst.h as i32 {
            continue;
        }
        for sx in 0..src.w as i32 {
            let dx = x + sx;
            if dx < 0 || dx >= dst.w as i32 {
                continue;
            }
            let si = (sy as usize * src.w as usize + sx as usize) * 4;
            let di = (dy as usize * dst.w as usize + dx as usize) * 4;
            let sa = f32::from(src.rgba[si + 3]) / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let da = f32::from(dst.rgba[di + 3]) / 255.0;
            let oa = sa + da * (1.0 - sa);
            for k in 0..3 {
                let s = f32::from(src.rgba[si + k]);
                let d = f32::from(dst.rgba[di + k]);
                dst.rgba[di + k] = ((s * sa + d * da * (1.0 - sa)) / oa.max(1e-6)).round() as u8;
            }
            dst.rgba[di + 3] = (oa * 255.0).round() as u8;
        }
    }
}

fn text_html(t: &TextLayer, words: &str, w: u32, px: f32, color: &str, shadow: bool) -> String {
    let mut style = format!(
        "width:{w}px;font-family:{};font-size:{px:.1}px;font-weight:{};color:{};text-align:{};line-height:{:.3};letter-spacing:{:.2}px;",
        t.family,
        if t.bold { "bold" } else { "normal" },
        css(color),
        match t.align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        },
        t.line_height,
        t.letter_spacing * px,
    );
    if t.italic {
        style.push_str("font-style:italic;");
    }
    if let (true, Some(s)) = (shadow, &t.shadow) {
        style.push_str(&format!(
            "text-shadow:{:.1}px {:.1}px {:.1}px {};",
            s.dx * px,
            s.dy * px,
            s.blur * px,
            css(&s.color)
        ));
    }
    format!(r#"<div style="{style}">{}</div>"#, esc(words))
}

/// One text layer as a picture `w` by `h` pixels: laid out at its size, shrunk to fit when asked,
/// centred in its box vertically, with an outline made by stamping the text around itself.
fn text_picture(t: &TextLayer, words: &str, w: u32, h: u32, box_h: f32) -> Option<Img> {
    if words.trim().is_empty() {
        return None;
    }
    let base = (t.size * box_h).max(4.0);
    let tall = h.saturating_mul(6).max(64);
    let mut factor = 1.0f32;
    let draw = |px: f32, color: &str, shadow: bool| {
        crate::htmltitle::render(
            &text_html(t, words, w, px, color, shadow),
            w.max(8),
            tall,
            None,
        )
    };
    let mut main = draw(base, &t.color, true)?;
    if t.fit == Fit::Shrink {
        for f in [0.88, 0.77, 0.66, 0.55, 0.45, 0.4] {
            if main.frame.height <= h && main.frame.width <= w {
                break;
            }
            factor = f;
            main = draw(base * f, &t.color, true)?;
        }
    }
    let px = base * factor;
    let mut out = blank(w, h);
    // Centre the drawn text in the layer's height (and keep its horizontal place).
    let cw = (main.rect.x * w as f32).round() as i32;
    let ch = main.frame.height as i32;
    let top = ((h as i32 - ch) / 2).max(0);
    let img = |f: &crate::frame::Frame| Img {
        w: f.width,
        h: f.height,
        rgba: f.rgba.to_vec(),
    };
    if let Some(o) = &t.outline {
        let ow = (o.width * px).max(1.0);
        let stroke = draw(px, &o.color, false)?;
        let s = img(&stroke.frame);
        let sx = (stroke.rect.x * w as f32).round() as i32;
        if t.shadow.is_some() {
            let sh = draw(px, &o.color, true)?;
            over(
                &mut out,
                &img(&sh.frame),
                (sh.rect.x * w as f32).round() as i32,
                top,
            );
        }
        for i in 0..12 {
            let a = i as f32 / 12.0 * std::f32::consts::TAU;
            over(
                &mut out,
                &s,
                sx + (a.cos() * ow).round() as i32,
                top + (a.sin() * ow).round() as i32,
            );
        }
    }
    over(&mut out, &img(&main.frame), cw, top);
    Some(out)
}

/// How much of the pixel at (`x`, `y`) an ellipse centred at (`cx`, `cy`) with radii (`rx`, `ry`) covers.
fn ellipse_cover(x: f32, y: f32, c: (f32, f32), r: (f32, f32)) -> f32 {
    if r.0 <= 0.0 || r.1 <= 0.0 {
        return 0.0;
    }
    let (dx, dy) = ((x + 0.5 - c.0) / r.0, (y + 0.5 - c.1) / r.1);
    // Distance from the edge in pixels, about: the unit-circle distance times the smaller radius.
    let d = ((dx * dx + dy * dy).sqrt() - 1.0) * r.0.min(r.1);
    (0.5 - d).clamp(0.0, 1.0)
}

fn shape_picture(s: &ShapeLayer, w: u32, h: u32) -> Option<Img> {
    let round = matches!(s.shape, ShapeKind::Ellipse | ShapeKind::Circle);
    let radius = match s.shape {
        ShapeKind::Rect => (s.radius.clamp(0.0, 0.5) * w.min(h) as f32).round(),
        ShapeKind::Line => (w.min(h) as f32 / 2.0).floor(),
        // The renderer rounds corners only, so ovals and circles are cut from a filled box below.
        ShapeKind::Ellipse | ShapeKind::Circle => 0.0,
    };
    let bg = match &s.fill {
        Fill::Solid { color } => css(color),
        Fill::Gradient { angle, stops } => {
            let list: Vec<String> = stops
                .iter()
                .map(|(p, c)| format!("{} {:.0}%", css(c), p.clamp(0.0, 1.0) * 100.0))
                .collect();
            format!("linear-gradient({angle:.0}deg, {})", list.join(", "))
        }
    };
    // A round shape's border is drawn here, with the shape, not by the box.
    let box_border = if round { None } else { s.border.as_ref() };
    let border = box_border.map_or(String::new(), |b| {
        format!("border:{:.1}px solid {};", b.width.max(0.0), css(&b.color))
    });
    let bw = box_border.map_or(0.0, |b| b.width.max(0.0));
    let html = format!(
        r#"<div style="width:{:.0}px;height:{:.0}px;background:{bg};border-radius:{radius:.0}px;{border}"></div>"#,
        w as f32 - 2.0 * bw,
        h as f32 - 2.0 * bw,
    );
    let r = crate::htmltitle::render(&html, w.max(8), h.max(8), None)?;
    let mut out = blank(w, h);
    over(
        &mut out,
        &Img {
            w: r.frame.width,
            h: r.frame.height,
            rgba: r.frame.rgba.into(),
        },
        (r.rect.x * w as f32).round() as i32,
        (r.rect.y * h as f32).round() as i32,
    );
    if round {
        // The shape's box: all of the layer for an oval, the biggest centred square for a circle.
        let (bw_, bh_) = if s.shape == ShapeKind::Circle {
            let d = w.min(h) as f32;
            (d, d)
        } else {
            (w as f32, h as f32)
        };
        let c = (w as f32 / 2.0, h as f32 / 2.0);
        let line = s.border.as_ref().map_or(0.0, |b| b.width.max(0.0));
        let border_rgba = s.border.as_ref().and_then(|b| parse_color(&b.color));
        for y in 0..h {
            for x in 0..w {
                let i = (y as usize * w as usize + x as usize) * 4;
                let outer = ellipse_cover(x as f32, y as f32, c, (bw_ / 2.0, bh_ / 2.0));
                let inner = ellipse_cover(
                    x as f32,
                    y as f32,
                    c,
                    ((bw_ / 2.0 - line).max(0.0), (bh_ / 2.0 - line).max(0.0)),
                );
                match border_rgba {
                    Some(b) if line > 0.0 => {
                        // The fill inside the border, the border colour between, nothing outside.
                        let fa = f32::from(out.rgba[i + 3]) / 255.0 * inner;
                        let ba = f32::from(b[3]) / 255.0 * (outer - inner).max(0.0);
                        let a = fa + ba;
                        if a > 0.0 {
                            for k in 0..3 {
                                out.rgba[i + k] =
                                    ((f32::from(out.rgba[i + k]) * fa + f32::from(b[k]) * ba) / a)
                                        .round() as u8;
                            }
                        }
                        out.rgba[i + 3] = (a.min(1.0) * 255.0).round() as u8;
                    }
                    _ => out.rgba[i + 3] = (f32::from(out.rgba[i + 3]) * outer).round() as u8,
                }
            }
        }
    }
    Some(out)
}

fn image_picture(path: &str, fit: ImageFit, radius: f32, w: u32, h: u32) -> Option<Img> {
    let r = (radius.clamp(0.0, 0.5) * w.min(h) as f32).round();
    let size = match fit {
        ImageFit::Contain => "contain",
        ImageFit::Cover => "cover",
    };
    let html = format!(
        r#"<div style="width:{w}px;height:{h}px;background-image:url({path});background-size:{size};border-radius:{r:.0}px"></div>"#,
    );
    let rendered = crate::htmltitle::render(&html, w.max(8), h.max(8), None)?;
    let mut out = blank(w, h);
    over(
        &mut out,
        &Img {
            w: rendered.frame.width,
            h: rendered.frame.height,
            rgba: rendered.frame.rgba.into(),
        },
        (rendered.rect.x * w as f32).round() as i32,
        (rendered.rect.y * h as f32).round() as i32,
    );
    Some(out)
}

/// The part of `src` that shows, as fractions `(left, top, right, bottom)`, and where it starts.
fn crop(src: &Scaled, vis: (f32, f32, f32, f32)) -> Option<(Scaled, u32, u32)> {
    let x0 = (vis.0.clamp(0.0, 1.0) * src.w as f32).round() as u32;
    let y0 = (vis.1.clamp(0.0, 1.0) * src.h as f32).round() as u32;
    let x1 = ((vis.2.clamp(0.0, 1.0) * src.w as f32).round() as u32).min(src.w);
    let y1 = ((vis.3.clamp(0.0, 1.0) * src.h as f32).round() as u32).min(src.h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (w, h) = (x1 - x0, y1 - y0);
    let mut px = Vec::with_capacity(w as usize * h as usize * 4);
    for y in y0..y1 {
        let row = (y as usize * src.w as usize + x0 as usize) * 4;
        px.extend_from_slice(&src.px[row..row + w as usize * 4]);
    }
    Some((Scaled { w, h, px }, x0, y0))
}

#[derive(Default)]
pub struct DesignPainter {
    pictures: HashMap<String, Option<Scaled>>,
}

impl DesignPainter {
    /// The picture of one layer for these words at this size (cached).
    fn picture(
        &mut self,
        design: &Design,
        layer: &Layer,
        d: &OverlayDraw,
        bw: u32,
        bh: u32,
    ) -> Option<&Scaled> {
        let (w, h) = (
            ((layer.rect.w * bw as f32).round() as u32).max(1),
            ((layer.rect.h * bh as f32).round() as u32).max(1),
        );
        let words = match &layer.kind {
            LayerKind::Text(t) => design.words(t, &d.overlay.fields),
            LayerKind::Image(i) => match i.path.strip_prefix('{').and_then(|p| p.strip_suffix('}'))
            {
                Some(f) => d.overlay.fields.get(f).cloned().unwrap_or_default(),
                None => i.path.clone(),
            },
            LayerKind::Shape(_) => String::new(),
        };
        let key = format!(
            "{}\u{1f}{}\u{1f}{w}x{h}x{bh}",
            serde_json::to_string(layer).unwrap_or_default(),
            words
        );
        if !self.pictures.contains_key(&key) {
            if self.pictures.len() > 256 {
                self.pictures.clear();
            }
            let img = match &layer.kind {
                LayerKind::Text(t) => text_picture(t, &words, w, h, bh as f32),
                LayerKind::Shape(s) => shape_picture(s, w, h),
                LayerKind::Image(i) => image_picture(&words, i.fit, i.radius, w, h),
            };
            self.pictures
                .insert(key.clone(), img.as_ref().map(premultiplied_linear));
        }
        self.pictures.get(&key).and_then(Option::as_ref)
    }

    /// Draw a designed title into `frame`.
    pub fn paint(&mut self, frame: &mut Frame, d: &OverlayDraw) {
        let Some(design) = d.overlay.design.clone() else {
            return;
        };
        let canvas = (frame.width, frame.height);
        let (cw, ch) = (canvas.0 as f32, canvas.1 as f32);
        let bw = ((d.overlay.size_pct / 100.0 * cw).round() as u32).clamp(8, canvas.0);
        let bh = ((bw as f32 * design.aspect).round() as u32).max(4);
        let r = d.rect(canvas, (bw, bh));
        let (ox, oy) = (r.x * cw, r.y * ch);
        let (dir, t) = d.design_clock.unwrap_or((Dir::In, u64::MAX / 4));
        for layer in &design.layers {
            let pose = design.pose(layer, dir, t);
            let alpha = pose.alpha * layer.opacity * d.alpha;
            if alpha <= 0.001 {
                continue;
            }
            let Some(pic) = self.picture(&design, layer, d, bw, bh) else {
                continue;
            };
            let (mut shown, mut cx, mut cy) = match crop(pic, pose.visible) {
                Some(c) => (c.0, c.1 as f32, c.2 as f32),
                None => continue,
            };
            if (pose.scale - 1.0).abs() > 0.004 {
                let (nw, nh) = (
                    ((shown.w as f32 * pose.scale).round() as u32).max(1),
                    ((shown.h as f32 * pose.scale).round() as u32).max(1),
                );
                cx += (shown.w as f32 - nw as f32) / 2.0;
                cy += (shown.h as f32 - nh as f32) / 2.0;
                shown = scale(&shown, nw, nh);
            }
            let x = ox + layer.rect.x * bw as f32 + pose.dx * bw as f32 + cx;
            let y = oy + layer.rect.y * bh as f32 + pose.dy * bh as f32 + cy;
            blend(
                frame,
                &shown,
                x.round() as i32,
                y.round() as i32,
                alpha.clamp(0.0, 1.0),
            );
        }
    }
}

/// Which moment of a designed title to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// `at_us` into the entrance.
    In,
    /// Fully in.
    Hold,
    /// `at_us` into the exit.
    Out,
}

/// The background of a preview: a colour, or none (the picture comes back with its own alpha).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    Color([u8; 3]),
    Transparent,
}

/// A designed title drawn on its own for an editor's live preview: a `width` by `width * 9 / 16`
/// picture of `overlay` at `moment`, placed with the project's `safe` area as it will be on air. Over
/// a colour the picture is opaque; over [`Backdrop::Transparent`] it is straight RGBA (draw it over
/// anything). Nothing here needs the engine, so an editor can send its unsaved draft on every
/// keystroke.
pub fn render_preview(
    overlay: &studio_core::overlay::Overlay,
    width: u32,
    moment: Moment,
    at_us: studio_core::time::Micros,
    backdrop: Backdrop,
    safe: studio_core::bug::SafeArea,
) -> Option<Frame> {
    use studio_core::overlay::OverlayRt;
    let design = overlay.design.as_ref()?;
    let w = width.clamp(64, 3840);
    let h = (w * 9 / 16).max(36);
    let tin = design.total(Dir::In);
    let rt = match moment {
        Moment::In | Moment::Hold => OverlayRt {
            shown_at: 0,
            hiding_at: None,
        },
        Moment::Out => OverlayRt {
            shown_at: 0,
            hiding_at: Some(tin + 1_000_000),
        },
    };
    let now = match moment {
        Moment::In => at_us.min(tin.saturating_sub(1)),
        Moment::Hold => tin + 500_000,
        Moment::Out => tin + 1_000_000 + at_us.min(design.total(Dir::Out).saturating_sub(1)),
    };
    let draw = rt.draw(overlay, now, None, safe)?;
    let paint = |bg: [u8; 3]| {
        let mut frame = Frame::new(
            w,
            h,
            [bg[0], bg[1], bg[2], 255].repeat(w as usize * h as usize),
            0,
        );
        DesignPainter::default().paint(&mut frame, &draw);
        frame
    };
    match backdrop {
        Backdrop::Color(c) => Some(paint(c)),
        Backdrop::Transparent => {
            // Over black and over white the same title differs only by what shows through, which
            // gives each pixel's alpha (1 - the difference) and its own colour (the black one over alpha).
            let (black, white) = (paint([0, 0, 0]), paint([255, 255, 255]));
            // The blend is done in linear light, so the maths is too.
            let lin = |v: u8| {
                let c = f32::from(v) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            let enc = |l: f32| {
                let l = l.clamp(0.0, 1.0);
                let c = if l <= 0.003_130_8 {
                    l * 12.92
                } else {
                    1.055 * l.powf(1.0 / 2.4) - 0.055
                };
                (c * 255.0).round() as u8
            };
            let mut out = black.clone();
            for (o, (b, wh)) in out.rgba.as_chunks_mut::<4>().0.iter_mut().zip(
                black
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(white.rgba.as_chunks::<4>().0.iter()),
            ) {
                if b[..3] == wh[..3] {
                    // Unchanged by the background: fully drawn or untouched by the title (alpha 0 or 1).
                    // Untouched is black over black and white over white, so these differ; equal means opaque.
                    o[3] = 255;
                    continue;
                }
                let diff = (0..3).map(|k| lin(wh[k]) - lin(b[k])).sum::<f32>() / 3.0;
                let alpha = (1.0 - diff).clamp(0.0, 1.0);
                for k in 0..3 {
                    o[k] = if alpha > 0.001 {
                        enc(lin(b[k]) / alpha)
                    } else {
                        0
                    };
                }
                o[3] = (alpha * 255.0).round() as u8;
            }
            Some(out)
        }
    }
}
