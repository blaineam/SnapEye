//! The pause card: what the program shows when the show is on hold and no scene is set. A branded
//! card with a message, an optional logo and an optional countdown, laid out with the title
//! renderer ([`crate::htmltitle`]) at the canvas size. It is an ordinary video source: add it to
//! the engine and put it in a scene, or take it as the program while paused.

use std::sync::{Arc, Mutex};

use studio_core::time::Micros;

use crate::frame::Frame;
use crate::sources::VideoSource;

#[derive(Clone, Debug, PartialEq)]
pub struct PauseCard {
    pub message: String,
    /// A PNG, SVG or WebP, shown above the message.
    pub logo: Option<String>,
    /// Count down to this time on the show clock (`None`: no countdown).
    pub countdown_to_us: Option<Micros>,
    pub background: [u8; 3],
    /// Where a relative logo path is looked for.
    pub base_dir: Option<std::path::PathBuf>,
}

impl Default for PauseCard {
    fn default() -> Self {
        PauseCard {
            message: "We will be right back".into(),
            logo: None,
            countdown_to_us: None,
            background: [15, 23, 42],
            base_dir: None,
        }
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The card as HTML for a canvas of `w` x `h`, with `left` of a countdown to show.
pub fn html(card: &PauseCard, w: u32, h: u32, left: Option<Micros>) -> String {
    let unit = h as f32 / 100.0;
    let [r, g, b] = card.background;
    let logo = card
        .logo
        .as_deref()
        .map(|p| {
            format!(
                r#"<img src="{}" style="height:{:.0}px;margin-bottom:{:.0}px">"#,
                esc(p),
                unit * 22.0,
                unit * 5.0
            )
        })
        .unwrap_or_default();
    let clock = left
        .map(|l| {
            format!(
                r##"<div style="font-size:{:.0}px;font-weight:bold;color:#7dd3fc;margin-top:{:.0}px">{}</div>"##,
                unit * 14.0,
                unit * 4.0,
                studio_core::overlay::format_clock(l)
            )
        })
        .unwrap_or_default();
    format!(
        r##"<div style="display:flex;flex-direction:column;align-items:center;justify-content:center;width:{w}px;height:{h}px;background:linear-gradient(180deg,rgb({r},{g},{b}),rgb({r2},{g2},{b2}))">{logo}<div style="font-size:{fs:.0}px;font-weight:bold;color:#ffffff;text-align:center">{msg}</div>{clock}</div>"##,
        r2 = r.saturating_add(14),
        g2 = g.saturating_add(18),
        b2 = b.saturating_add(26),
        fs = unit * 8.0,
        msg = esc(&card.message),
    )
}

/// The card, drawn, `left` of a countdown showing.
pub fn render(card: &PauseCard, w: u32, h: u32, left: Option<Micros>) -> Frame {
    let page = html(card, w, h, left);
    let opts = crate::htmltitle::RenderOptions {
        base_dir: card.base_dir.clone(),
    };
    let [r, g, b] = card.background;
    let mut out = Frame::new(w, h, [r, g, b, 255].repeat((w * h) as usize), 0);
    if let Some(t) = crate::htmltitle::render_with(&page, w, h, None, &opts) {
        // Straight RGBA over the background, where the card was drawn.
        let (x0, y0) = (
            (t.rect.x * w as f32).round() as usize,
            (t.rect.y * h as f32).round() as usize,
        );
        for y in 0..t.frame.height as usize {
            for x in 0..t.frame.width as usize {
                let (si, di) = (
                    (y * t.frame.width as usize + x) * 4,
                    ((y0 + y).min(h as usize - 1) * w as usize + (x0 + x).min(w as usize - 1)) * 4,
                );
                let a = u32::from(t.frame.rgba[si + 3]);
                for c in 0..3 {
                    out.rgba[di + c] = ((u32::from(t.frame.rgba[si + c]) * a
                        + u32::from(out.rgba[di + c]) * (255 - a))
                        / 255) as u8;
                }
            }
        }
    }
    out
}

/// The sending end: change the card from any thread.
#[derive(Clone)]
pub struct PauseCardHandle(Arc<Mutex<PauseCard>>);

impl PauseCardHandle {
    pub fn set(&self, card: PauseCard) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = card;
    }
}

/// A video source that shows the pause card, drawn again only when it changes (a countdown
/// changes each second).
pub struct PauseCardSource {
    card: Arc<Mutex<PauseCard>>,
    size: (u32, u32),
    shown: Option<(PauseCard, Option<Micros>)>,
}

impl PauseCardSource {
    pub fn new(size: (u32, u32), card: PauseCard) -> (PauseCardSource, PauseCardHandle) {
        let shared = Arc::new(Mutex::new(card));
        (
            PauseCardSource {
                card: shared.clone(),
                size,
                shown: None,
            },
            PauseCardHandle(shared),
        )
    }
}

impl VideoSource for PauseCardSource {
    fn poll(&mut self, now: Micros) -> Option<Frame> {
        let card = self.card.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let left = card
            .countdown_to_us
            .map(|t| t.saturating_sub(now).div_ceil(1_000_000) * 1_000_000);
        if self
            .shown
            .as_ref()
            .is_some_and(|(c, l)| *c == card && *l == left)
        {
            return None;
        }
        let mut f = render(&card, self.size.0, self.size.1, left);
        f.pts = now;
        self.shown = Some((card, left));
        Some(f)
    }
    fn size(&self) -> Option<(u32, u32)> {
        Some(self.size)
    }
    fn describe(&self) -> String {
        "Pause card".into()
    }
}
