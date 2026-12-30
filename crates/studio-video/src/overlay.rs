//! The overlay library, drawn: lower thirds, banners, tickers, countdowns, social handles,
//! images and comments, over the program on the outputs each overlay names (like the bug in
//! [`crate::bug`], and drawn after it). What is on air, its phase and its text come from
//! `Studio::overlay_layers`; this module draws them.
//!
//! Text overlays are laid out with the HTML title renderer ([`crate::htmltitle`]) at their final
//! size and kept until their text changes; a countdown changes each second, a ticker is one long
//! strip that slides. Pictures go through the bug's loader (PNG, SVG at its final size, WebP, GIF).

use std::collections::HashMap;

use studio_core::overlay::{parse_hex_colour, OverlayDraw, OverlayKind, OverlayStyle};

use crate::bug::{blend, premultiplied_linear, scale, BugPainter, Scaled};
use crate::frame::Frame;
use crate::htmltitle::Img;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The person's text colour as CSS, if they chose one.
fn text_colour(st: &OverlayStyle) -> Option<String> {
    let [r, g, b] = st.text_color.as_deref().and_then(parse_hex_colour)?;
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// A box colour as CSS at `alpha` (or the preset's own when they chose none).
fn box_colour(st: &OverlayStyle, alpha: f32, preset: &str) -> String {
    match st.bg_color.as_deref().and_then(parse_hex_colour) {
        Some([r, g, b]) => format!("rgba({r},{g},{b},{alpha})"),
        None => preset.to_string(),
    }
}

/// The overlay's look as HTML for a box `w` pixels wide. Type scales with the width, so an
/// overlay looks the same on any canvas; `st` is what the person changed.
fn html_for(kind: OverlayKind, lines: &[String], w: f32, st: &OverlayStyle) -> String {
    let line = |i: usize| esc(lines.get(i).map_or("", String::as_str));
    let px = |f: f32| format!("{:.1}px", w * f);
    // Type sizes follow the person's scale; the box's own measures do not.
    let tx = |f: f32| format!("{:.1}px", w * f * st.scale());
    let tc = text_colour(st);
    let main = tc.clone().unwrap_or_else(|| "#ffffff".into());
    let soft = tc.clone().unwrap_or_else(|| "#cbd5e1".into());
    let accent = tc.unwrap_or_else(|| "#7dd3fc".into());
    let dark = box_colour(st, 0.92, "rgba(15,23,42,0.92)");
    match kind {
        OverlayKind::LowerThird => {
            let back = box_colour(
                st,
                0.94,
                "linear-gradient(90deg,rgba(15,23,42,0.94),rgba(15,23,42,0.80))",
            );
            format!(
                r#"<div style="display:flex;width:{w:.0}px;background:{back};border-radius:{r}">
<div style="width:{bar};background:#38bdf8;border-radius:{r}"></div>
<div style="padding:{pad} {pad2}">
<div style="font-size:{t};font-weight:bold;color:{main}">{title}</div>
<div style="font-size:{s};color:{soft};margin-top:{gap}">{sub}</div></div></div>"#,
                bar = px(0.014),
                r = px(0.012),
                pad = px(0.028),
                pad2 = px(0.04),
                t = tx(0.066),
                s = tx(0.042),
                gap = px(0.006),
                title = line(0),
                sub = line(1),
            )
        }
        OverlayKind::Banner => format!(
            r#"<div style="width:{w:.0}px;background:{dark};border-radius:{r};padding:{pad} {pad2};text-align:center">
<div style="font-size:{t};font-weight:bold;color:{main}">{text}</div></div>"#,
            r = px(0.014),
            pad = px(0.026),
            pad2 = px(0.04),
            t = tx(0.05),
            text = line(0),
        ),
        OverlayKind::Countdown => format!(
            r#"<div style="width:{w:.0}px;background:{dark};border-radius:{r};padding:{pad} {pad2};text-align:center">
<div style="font-size:{s};color:{soft}">{label}</div>
<div style="font-size:{t};font-weight:bold;color:{main}">{clock}</div></div>"#,
            r = px(0.03),
            pad = px(0.05),
            pad2 = px(0.06),
            s = tx(0.07),
            t = tx(0.22),
            label = line(0),
            clock = line(1),
        ),
        OverlayKind::Social => format!(
            r#"<div style="width:{w:.0}px;background:{dark};border-radius:{r};padding:{pad} {pad2}">
<div style="font-size:{t};font-weight:bold;color:{main}">{handle}</div>
<div style="font-size:{s};color:{accent}">{platform}</div></div>"#,
            r = px(0.05),
            pad = px(0.05),
            pad2 = px(0.09),
            t = tx(0.11),
            s = tx(0.07),
            handle = line(0),
            platform = line(1),
        ),
        OverlayKind::Comment => format!(
            r#"<div style="width:{w:.0}px;background:{dark};border-radius:{r};padding:{pad} {pad2}">
<div style="font-size:{s};font-weight:bold;color:{accent}">{author}</div>
<div style="font-size:{t};color:{main};margin-top:{gap}">{text}</div></div>"#,
            r = px(0.03),
            pad = px(0.04),
            pad2 = px(0.05),
            s = tx(0.05),
            t = tx(0.058),
            gap = px(0.012),
            author = line(1),
            text = line(0),
        ),
        // Images and the ticker's strip are not made from this.
        OverlayKind::Ticker | OverlayKind::Image | OverlayKind::Design => String::new(),
    }
}

/// Draws overlays onto frames; keeps what it has laid out.
#[derive(Default)]
pub struct OverlayPainter {
    /// Pictures (and SVGs at their final size).
    images: BugPainter,
    /// Text overlays, by what makes them: kind, text, size.
    text: HashMap<String, Scaled>,
    /// Ticker strips by text and height, with their width.
    strips: HashMap<String, Scaled>,
    /// Designed titles: one picture per layer.
    designs: crate::designrender::DesignPainter,
}

fn key(parts: &[&str]) -> String {
    parts.join("\u{1f}")
}

impl OverlayPainter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lay out a text overlay `w` pixels wide (cached); `None` when nothing was drawn.
    fn text_box(&mut self, d: &OverlayDraw, w: u32) -> Option<&Scaled> {
        let k = key(&[
            &format!("{:?}", d.overlay.kind),
            &w.to_string(),
            &d.lines.join("\u{1e}"),
            &format!("{:?}", d.overlay.style),
        ]);
        if !self.text.contains_key(&k) {
            if self.text.len() > 64 {
                self.text.clear(); // a countdown makes a new one each second
            }
            let html = html_for(d.overlay.kind, &d.lines, w as f32, &d.overlay.style);
            let canvas_h = (w as f32 * 1.5) as u32;
            let r = crate::htmltitle::render(&html, w.max(8), canvas_h.max(8), None)?;
            let img = Img {
                w: r.frame.width,
                h: r.frame.height,
                rgba: r.frame.rgba.into(),
            };
            self.text.insert(k.clone(), premultiplied_linear(&img));
        }
        self.text.get(&k)
    }

    /// The ticker's text as one strip `h` pixels high.
    fn strip(&mut self, text: &str, h: u32, st: &OverlayStyle) -> Option<&Scaled> {
        let k = key(&[text, &h.to_string(), &format!("{st:?}")]);
        if !self.strips.contains_key(&k) {
            if self.strips.len() > 8 {
                self.strips.clear();
            }
            let size = h as f32 * 0.52;
            let width = (text.chars().count() as f32 * size * 0.75 + size * 4.0).ceil() as u32;
            let html = format!(
                r#"<div style="width:{width}px;height:{h}px;background:{back}"><div style="font-size:{size:.1}px;font-weight:bold;color:{fore};padding:{pad:.1}px {side:.1}px">{}</div></div>"#,
                esc(text),
                back = box_colour(st, 0.92, "rgba(15,23,42,0.92)"),
                fore = text_colour(st).unwrap_or_else(|| "#ffffff".into()),
                pad = h as f32 * 0.2,
                side = size,
            );
            let r = crate::htmltitle::render(&html, width.max(8), h.max(8), None)?;
            let img = Img {
                w: r.frame.width,
                h: r.frame.height,
                rgba: r.frame.rgba.into(),
            };
            self.strips.insert(k.clone(), premultiplied_linear(&img));
        }
        self.strips.get(&k)
    }

    /// Blend the overlays into `frame`, in order (the last is on top).
    pub fn paint(&mut self, frame: &mut Frame, draws: &[OverlayDraw]) {
        for d in draws {
            let canvas = (frame.width, frame.height);
            let (cw, ch) = (canvas.0 as f32, canvas.1 as f32);
            if d.overlay.kind == OverlayKind::Design {
                self.designs.paint(frame, d);
                continue;
            }
            let box_w = ((d.overlay.size_pct / 100.0 * cw).round() as u32).clamp(8, canvas.0);
            // The overlay as a picture at its final size.
            let (px, w, h): (Scaled, u32, u32) = match d.overlay.kind {
                OverlayKind::Image => {
                    let Some(path) = d.overlay.image.as_deref() else {
                        continue;
                    };
                    let Some(nat) = self.images.natural(path) else {
                        continue;
                    };
                    let r = d.rect(canvas, nat);
                    let (w, h) = (
                        ((r.w * cw).round() as u32).max(1),
                        ((r.h * ch).round() as u32).max(1),
                    );
                    let Some(s) = self.images.at_size(path, w, h) else {
                        continue;
                    };
                    (
                        Scaled {
                            w: s.w,
                            h: s.h,
                            px: s.px.clone(),
                        },
                        w,
                        h,
                    )
                }
                OverlayKind::Ticker => {
                    let Some(text) = d.ticker_text.clone() else {
                        continue;
                    };
                    let bar_h = ((box_w as f32) * 0.09 * d.overlay.style.scale())
                        .round()
                        .max(8.0) as u32;
                    let Some(strip) = self.strip(&text, bar_h, &d.overlay.style) else {
                        continue;
                    };
                    // A window `box_w` wide, `scroll` widths along the strip (which repeats).
                    let (sw, sh) = (strip.w as usize, strip.h as usize);
                    let off = ((d.ticker_scroll * box_w as f32).round() as i64)
                        .rem_euclid(sw.max(1) as i64) as usize;
                    let mut px = vec![0f32; box_w as usize * sh * 4];
                    for y in 0..sh {
                        for x in 0..box_w as usize {
                            let sx = (x + off) % sw;
                            let (si, di) = ((y * sw + sx) * 4, (y * box_w as usize + x) * 4);
                            px[di..di + 4].copy_from_slice(&strip.px[si..si + 4]);
                        }
                    }
                    (
                        Scaled {
                            w: box_w,
                            h: sh as u32,
                            px,
                        },
                        box_w,
                        sh as u32,
                    )
                }
                _ => {
                    let Some(b) = self.text_box(d, box_w) else {
                        continue;
                    };
                    (
                        Scaled {
                            w: b.w,
                            h: b.h,
                            px: b.px.clone(),
                        },
                        b.w,
                        b.h,
                    )
                }
            };
            let r = d.rect(canvas, (w, h));
            // The slide, and a scale about the overlay's centre.
            let (mut dw, mut dh) = (px.w, px.h);
            let shown = if (d.scale - 1.0).abs() > 0.005 {
                dw = ((px.w as f32 * d.scale).round() as u32).max(1);
                dh = ((px.h as f32 * d.scale).round() as u32).max(1);
                scale(&px, dw, dh)
            } else {
                px
            };
            let cx = (r.x + d.dx) * cw + r.w * cw / 2.0;
            let cy = (r.y + d.dy) * ch + r.h * ch / 2.0;
            let x0 = (cx - dw as f32 / 2.0).round() as i32;
            let y0 = (cy - dh as f32 / 2.0).round() as i32;
            blend(frame, &shown, x0, y0, d.alpha.clamp(0.0, 1.0));
        }
    }

    /// A copy of `frame` with the overlays, or `None` when there are none.
    pub fn painted(&mut self, frame: &Frame, draws: &[OverlayDraw]) -> Option<Frame> {
        if draws.is_empty() {
            return None;
        }
        let mut f = frame.clone();
        self.paint(&mut f, draws);
        Some(f)
    }
}
