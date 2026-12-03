//! Builds: the common PowerPoint entrance and exit animations (appear, fade, fly, wipe, zoom) mapped into
//! the slide model. A slide has an ordered list of builds; each belongs to a click (0 = plays by itself
//! when the slide appears). The show steps through the clicks with Next before it moves to the next slide,
//! and the renderer draws the elements in the state [`build_view`] computes.

use crate::model::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildEffect {
    #[default]
    Appear,
    Fade,
    /// Slides in from (or out to) an edge.
    Fly,
    /// Revealed from an edge.
    Wipe,
    /// Grows from (or shrinks to) the middle.
    Zoom,
}

/// The edge an effect comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Top,
    Right,
    #[default]
    Bottom,
    Left,
}

/// A part of a text box a build applies to (PowerPoint's "by paragraph" and "by word").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextPart {
    /// Paragraphs `from..=to`.
    Paragraphs { from: usize, to: usize },
    /// Characters `from..to` of the box's text (each paragraph break counts as one).
    Chars { from: usize, to: usize },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Build {
    /// Index into `Slide::elements`.
    pub element: usize,
    /// Only this part of the element's text builds; the rest is always there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<TextPart>,
    pub effect: BuildEffect,
    #[serde(default)]
    pub edge: Edge,
    /// An exit effect hides the element; otherwise it is an entrance.
    #[serde(default)]
    pub exit: bool,
    /// Which click plays it (1, 2, ...); 0 plays by itself when the slide appears.
    #[serde(default)]
    pub click: u32,
    #[serde(default)]
    pub delay_ms: u32,
    #[serde(default = "default_ms")]
    pub ms: u32,
}

fn default_ms() -> u32 {
    500
}

/// How one element is drawn right now. The default is "drawn as authored".
#[derive(Clone, Debug, PartialEq)]
pub struct ElementView {
    pub visible: bool,
    pub opacity: f32,
    /// Offset in fractions of the slide.
    pub dx: f32,
    pub dy: f32,
    /// Only this part of the element (fractions of the slide) is shown: a wipe.
    pub clip: Option<Rect>,
    /// Scale about the element's centre.
    pub scale: f32,
    /// Character ranges (`from..to`) of the element's text drawn at this opacity (text builds).
    pub text_alpha: Vec<(usize, usize, f32)>,
}

impl Default for ElementView {
    fn default() -> Self {
        ElementView {
            visible: true,
            opacity: 1.0,
            dx: 0.0,
            dy: 0.0,
            clip: None,
            scale: 1.0,
            text_alpha: Vec::new(),
        }
    }
}

impl ElementView {
    pub fn is_plain(&self) -> bool {
        *self == ElementView::default()
    }

    /// Only the text opacity differs from "as authored".
    pub fn only_text(&self) -> bool {
        let mut p = self.clone();
        p.text_alpha.clear();
        p.is_plain()
    }
}

impl Slide {
    /// How many clicks the slide's builds need (0 when it has none or they all play by themselves).
    pub fn clicks(&self) -> u32 {
        self.builds.iter().map(|b| b.click).max().unwrap_or(0)
    }

    /// When the builds of `step` finish, in ms after that step starts (0 when none play).
    pub fn build_end_ms(&self, step: u32) -> i64 {
        self.builds
            .iter()
            .filter(|b| b.click == step)
            .map(|b| (b.delay_ms + b.ms) as i64)
            .max()
            .unwrap_or(0)
    }
}

fn state_at(b: &Build, rect: Rect, p: f32) -> ElementView {
    // p: how far the effect has played, 0..=1; for an exit it is how far it has gone away
    let shown = if b.exit { 1.0 - p } else { p };
    let mut v = ElementView::default();
    match b.effect {
        BuildEffect::Appear => v.visible = !b.exit,
        BuildEffect::Fade => v.opacity = shown,
        BuildEffect::Fly => {
            let away = 1.0 - shown;
            let (w, h) = (rect.w, rect.h);
            match b.edge {
                // the distance to the edge of the slide from the element's near side
                Edge::Left => v.dx = -(rect.x + w) * away,
                Edge::Right => v.dx = (1.0 - rect.x) * away,
                Edge::Top => v.dy = -(rect.y + h) * away,
                Edge::Bottom => v.dy = (1.0 - rect.y) * away,
            }
        }
        BuildEffect::Wipe => {
            let c = match b.edge {
                Edge::Left => Rect::new(rect.x, rect.y, rect.w * shown, rect.h),
                Edge::Right => Rect::new(
                    rect.x + rect.w * (1.0 - shown),
                    rect.y,
                    rect.w * shown,
                    rect.h,
                ),
                Edge::Top => Rect::new(rect.x, rect.y, rect.w, rect.h * shown),
                Edge::Bottom => Rect::new(
                    rect.x,
                    rect.y + rect.h * (1.0 - shown),
                    rect.w,
                    rect.h * shown,
                ),
            };
            v.clip = Some(c);
        }
        BuildEffect::Zoom => {
            v.scale = shown.max(0.001);
            v.opacity = shown;
        }
    }
    if v.opacity <= 0.0 {
        v.visible = false;
    }
    v
}

/// The state of every element after `step` clicks, `t_ms` after the latest click (or the slide appearing
/// at step 0) started. Builds of earlier clicks are finished.
pub fn build_view(slide: &Slide, step: u32, t_ms: i64) -> Vec<ElementView> {
    let n = slide.elements.len();
    let mut views = vec![ElementView::default(); n];
    // an element whose first build is an entrance starts hidden
    for (i, view) in views.iter_mut().enumerate() {
        if let Some(first) = slide
            .builds
            .iter()
            .find(|b| b.element == i && b.part.is_none())
        {
            if !first.exit {
                view.visible = false;
            }
        }
    }
    // text parts: each range starts hidden (entrance) or shown (exit), then follows its builds
    for b in slide.builds.iter().filter(|b| b.part.is_some()) {
        if b.element >= n {
            continue;
        }
        let Some((from, to)) = text_range(&slide.elements[b.element], b.part.unwrap()) else {
            continue;
        };
        let before = if b.exit { 1.0 } else { 0.0 };
        let alpha = if b.click > step || (b.click == step && t_ms < b.delay_ms as i64) {
            before
        } else {
            let p = if b.click < step || (b.click == 0 && step > 0) {
                1.0
            } else {
                ((t_ms - b.delay_ms as i64) as f32 / b.ms.max(1) as f32).clamp(0.0, 1.0)
            };
            if b.effect == BuildEffect::Appear {
                if b.exit {
                    0.0
                } else {
                    1.0
                }
            } else if b.exit {
                1.0 - p
            } else {
                p
            }
        };
        let v = &mut views[b.element];
        v.text_alpha.retain(|r| !(r.0 == from && r.1 == to));
        v.text_alpha.push((from, to, alpha));
    }
    for b in slide.builds.iter().filter(|b| b.part.is_none()) {
        if b.element >= n || b.click > step {
            continue;
        }
        let rect = slide.elements[b.element].rect();
        let p = if b.click < step || (b.click == 0 && step > 0) {
            1.0
        } else {
            ((t_ms - b.delay_ms as i64) as f32 / b.ms.max(1) as f32).clamp(0.0, 1.0)
        };
        if b.click == step && t_ms < b.delay_ms as i64 {
            // not started yet: the element is as it was before this build
            continue;
        }
        let keep = std::mem::take(&mut views[b.element].text_alpha);
        views[b.element] = state_at(b, rect, p);
        views[b.element].text_alpha = keep;
        if p >= 1.0 {
            let keep = std::mem::take(&mut views[b.element].text_alpha);
            // finished: entrances end plain, exits end hidden
            views[b.element] = if b.exit {
                ElementView {
                    visible: false,
                    ..Default::default()
                }
            } else {
                ElementView::default()
            };
            views[b.element].text_alpha = keep;
        }
    }
    views
}

impl Element {
    pub fn rect(&self) -> Rect {
        match self {
            Element::Text(t) => t.rect,
            Element::Shape(s) => s.rect,
            Element::Picture(p) => p.rect,
        }
    }
}

/// The text box (or shape text) of an element, if it has one.
pub fn text_of(e: &Element) -> Option<&TextBox> {
    match e {
        Element::Text(t) => Some(t),
        Element::Shape(s) => s.text.as_ref(),
        Element::Picture(_) => None,
    }
}

/// The character range of a text part within an element's text.
pub fn text_range(e: &Element, part: TextPart) -> Option<(usize, usize)> {
    let tb = text_of(e)?;
    match part {
        TextPart::Chars { from, to } => Some((from, to.max(from))),
        TextPart::Paragraphs { from, to } => {
            let mut at = 0usize;
            let mut range = None;
            for (i, p) in tb.paragraphs.iter().enumerate() {
                let len = p.runs.iter().map(|r| r.text.chars().count()).sum::<usize>();
                if i == from {
                    range = Some((at, at + len));
                }
                if i >= from && i <= to {
                    if let Some(r) = &mut range {
                        r.1 = at + len;
                    }
                }
                at += len + 1;
            }
            range
        }
    }
}

/// A copy of a text box with the given character ranges drawn at their opacity (layout is unchanged).
pub fn with_text_alpha(tb: &TextBox, ranges: &[(usize, usize, f32)]) -> TextBox {
    let mut out = tb.clone();
    let mut at = 0usize;
    for p in &mut out.paragraphs {
        let mut runs: Vec<Run> = Vec::new();
        for r in &p.runs {
            let chars: Vec<char> = r.text.chars().collect();
            let mut start = 0;
            while start < chars.len() {
                let alpha_at = |i: usize| {
                    ranges
                        .iter()
                        .rev()
                        .find(|(f, t, _)| i + at >= *f && i + at < *t)
                        .map(|x| x.2)
                        .unwrap_or(1.0)
                };
                let a = alpha_at(start);
                let mut end = start + 1;
                while end < chars.len() && alpha_at(end) == a {
                    end += 1;
                }
                let mut piece = r.clone();
                piece.text = chars[start..end].iter().collect();
                if a < 1.0 {
                    piece.color.3 = (piece.color.3 as f32 * a.clamp(0.0, 1.0)).round() as u8;
                    if a <= 0.0 {
                        // nothing of a hidden piece shows, not even its shadow or outline
                        piece.outline = None;
                        piece.shadow = None;
                    }
                }
                runs.push(piece);
                start = end;
            }
            at += chars.len();
        }
        if !runs.is_empty() {
            p.runs = runs;
        }
        at += 1;
    }
    out
}
