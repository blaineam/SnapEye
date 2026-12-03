//! Titles and lower thirds, first version: the template's HTML is reduced to its text lines and
//! drawn with a built-in 8x8 bitmap font on a translucent bar. It stands behind the
//! [`TitleRasterizer`] trait so the webview-based HTML/CSS renderer can replace it later without
//! the rest of the engine changing.

use font8x8::UnicodeFonts;
use studio_core::scene::Rect;

use crate::frame::Frame;

/// A rendered title: a picture and where it goes, in canvas fractions.
pub struct RenderedTitle {
    pub frame: Frame,
    pub rect: Rect,
}

/// Turns a title template's HTML into a picture for a canvas of this size.
pub trait TitleRasterizer {
    fn rasterize(&self, html: &str, canvas_w: u32, canvas_h: u32) -> RenderedTitle;

    /// Does this title change with time (a CSS animation)? Such titles are drawn again every
    /// frame with [`TitleRasterizer::rasterize_at`]; the rest are drawn once and kept.
    fn animated(&self, _html: &str) -> bool {
        false
    }

    /// The title `age_us` after it went on air.
    fn rasterize_at(
        &self,
        html: &str,
        canvas_w: u32,
        canvas_h: u32,
        _age_us: u64,
    ) -> RenderedTitle {
        self.rasterize(html, canvas_w, canvas_h)
    }
}

/// The built-in renderer.
#[derive(Default)]
pub struct SimpleTitleRaster;

/// The text of the HTML, one string per element, tags removed and entities decoded.
pub fn text_lines(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                let t = cur.trim();
                if !t.is_empty() {
                    out.push(unescape(t));
                }
                cur.clear();
            }
            '>' if in_tag => in_tag = false,
            c if !in_tag => cur.push(c),
            _ => {}
        }
    }
    let t = cur.trim();
    if !t.is_empty() {
        out.push(unescape(t));
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// The 8x8 bitmap for a character: Basic Latin, Latin-1 and extensions (accents), Greek,
/// Hiragana, box and block drawing, misc symbols; `?` for anything else.
pub fn glyph(ch: char) -> [u8; 8] {
    font8x8::BASIC_FONTS
        .get(ch)
        .or_else(|| font8x8::LATIN_FONTS.get(ch))
        .or_else(|| font8x8::GREEK_FONTS.get(ch))
        .or_else(|| font8x8::HIRAGANA_FONTS.get(ch))
        .or_else(|| font8x8::BOX_FONTS.get(ch))
        .or_else(|| font8x8::BLOCK_FONTS.get(ch))
        .or_else(|| font8x8::MISC_FONTS.get(ch))
        .or_else(|| font8x8::BASIC_FONTS.get('?'))
        .expect("? exists")
}

pub(crate) fn blit_text(
    f: &mut Frame,
    text: &str,
    x: u32,
    y: u32,
    scale: u32,
    rgba: [u8; 4],
) -> u32 {
    let mut cx = x;
    for ch in text.chars() {
        let g = glyph(ch);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..8u32 {
                if (bits >> col) & 1 == 1 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let (px, py) = (cx + col * scale + dx, y + row as u32 * scale + dy);
                            if px < f.width && py < f.height {
                                let i = (py as usize * f.width as usize + px as usize) * 4;
                                f.rgba[i..i + 4].copy_from_slice(&rgba);
                            }
                        }
                    }
                }
            }
        }
        cx += 8 * scale;
    }
    cx - x
}

impl TitleRasterizer for SimpleTitleRaster {
    fn rasterize(&self, html: &str, canvas_w: u32, canvas_h: u32) -> RenderedTitle {
        let lines = text_lines(html);
        let lower_third = html.contains("class=\"lt\"");
        // Text height as a share of the canvas: headline 5%, subline 3.5%, in whole pixel scales.
        let head_scale = (canvas_h / 8 / 20).max(1);
        let sub_scale = (head_scale * 2 / 3).max(1);
        let pad = head_scale * 6;
        let head = lines.first().cloned().unwrap_or_default();
        let subs: Vec<&String> = lines.iter().skip(1).collect();
        let head_w = head.chars().count() as u32 * 8 * head_scale;
        let sub_w = subs
            .iter()
            .map(|s| s.chars().count() as u32 * 8 * sub_scale)
            .max()
            .unwrap_or(0);
        let w = (head_w.max(sub_w) + pad * 2).min(canvas_w);
        let h = (8 * head_scale + subs.len() as u32 * (8 * sub_scale + sub_scale * 2) + pad * 2)
            .min(canvas_h);
        let mut f = Frame::solid(w, h, [10, 10, 10, 200], 0);
        let mut y = pad;
        blit_text(&mut f, &head, pad, y, head_scale, [255, 255, 255, 255]);
        y += 8 * head_scale + sub_scale * 2;
        for s in subs {
            blit_text(&mut f, s, pad, y, sub_scale, [210, 210, 210, 255]);
            y += 8 * sub_scale + sub_scale * 2;
        }
        let (rw, rh) = (w as f32 / canvas_w as f32, h as f32 / canvas_h as f32);
        let rect = if lower_third {
            Rect {
                x: 0.05,
                y: 0.95 - 0.12 - rh,
                w: rw,
                h: rh,
            }
        } else {
            Rect {
                x: (1.0 - rw) / 2.0,
                y: (1.0 - rh) / 2.0,
                w: rw,
                h: rh,
            }
        };
        RenderedTitle { frame: f, rect }
    }
}
