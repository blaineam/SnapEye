//! Outputs: what each screen, key, stage display, network target or file gets, and the hub that
//! renders a [`Snapshot`] once per distinct feed and size and hands it to every output. Concrete
//! outputs (monitor windows, NDI, the browser page, Chromecast, AirPlay) live in `studio-slides-out`
//! behind [`PresentationOutput`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::frame::Frame;
use crate::model::*;
use crate::render::{render_overlay, render_slide};
use crate::show::{format_clock, Snapshot};

/// What a stage display shows and where, in fractions of its screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StageLayout {
    pub current: Option<Rect>,
    pub next: Option<Rect>,
    /// The slide after the next (optional).
    #[serde(default)]
    pub after: Option<Rect>,
    pub notes: Option<Rect>,
    pub timer: Option<Rect>,
    pub clock: Option<Rect>,
    pub message: Option<Rect>,
    pub background: Color,
}

impl Default for StageLayout {
    fn default() -> Self {
        StageLayout {
            current: Some(Rect::new(0.02, 0.1, 0.56, 0.5)),
            next: Some(Rect::new(0.62, 0.1, 0.36, 0.3)),
            after: None,
            notes: Some(Rect::new(0.02, 0.66, 0.96, 0.22)),
            timer: Some(Rect::new(0.62, 0.44, 0.36, 0.16)),
            clock: Some(Rect::new(0.62, 0.01, 0.36, 0.08)),
            message: Some(Rect::new(0.02, 0.9, 0.96, 0.09)),
            background: Color::rgb(8, 8, 12),
        }
    }
}

/// Who a stage layout is for: each role wants different things in front of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageRole {
    WorshipLeader,
    Preacher,
    Band,
    Tech,
}

impl StageRole {
    /// The neutral label shells show (the ids are internal).
    pub fn label(self) -> &'static str {
        match self {
            StageRole::WorshipLeader => "Lead",
            StageRole::Preacher => "Speaker",
            StageRole::Band => "Performers",
            StageRole::Tech => "Tech",
        }
    }
}

impl StageLayout {
    /// Starting points the user can then edit rect by rect.
    pub fn for_role(role: StageRole) -> StageLayout {
        let base = StageLayout::default();
        match role {
            // lyrics: big now and next, then the one after; no notes
            StageRole::WorshipLeader => StageLayout {
                current: Some(Rect::new(0.02, 0.1, 0.5, 0.4)),
                next: Some(Rect::new(0.55, 0.1, 0.43, 0.36)),
                after: Some(Rect::new(0.55, 0.52, 0.43, 0.3)),
                notes: None,
                timer: Some(Rect::new(0.02, 0.56, 0.5, 0.14)),
                ..base
            },
            // speaker: notes large, clock and countdown prominent
            StageRole::Preacher => StageLayout {
                current: Some(Rect::new(0.02, 0.1, 0.34, 0.28)),
                next: Some(Rect::new(0.02, 0.43, 0.34, 0.2)),
                notes: Some(Rect::new(0.4, 0.1, 0.58, 0.55)),
                timer: Some(Rect::new(0.4, 0.68, 0.58, 0.18)),
                ..base
            },
            // band: just the part names and what is next
            StageRole::Band => StageLayout {
                current: Some(Rect::new(0.02, 0.1, 0.4, 0.36)),
                next: Some(Rect::new(0.46, 0.1, 0.24, 0.2)),
                after: Some(Rect::new(0.73, 0.1, 0.24, 0.2)),
                notes: Some(Rect::new(0.02, 0.5, 0.96, 0.3)),
                timer: None,
                message: Some(Rect::new(0.02, 0.88, 0.96, 0.1)),
                ..base
            },
            // tech: everything, small
            StageRole::Tech => StageLayout {
                current: Some(Rect::new(0.02, 0.1, 0.3, 0.3)),
                next: Some(Rect::new(0.35, 0.1, 0.3, 0.3)),
                after: Some(Rect::new(0.68, 0.1, 0.3, 0.3)),
                ..base
            },
        }
    }
}

/// Which picture an output wants.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Feed {
    /// The audience picture: background and content.
    Main,
    /// Content only on transparent, straight alpha (lyrics over camera; NDI with alpha; the compositor layer).
    Fill,
    /// The key signal of `Fill`: white where content is, black elsewhere.
    Key,
    /// Current and next slide, notes, timer and clock.
    Stage(StageLayout),
    /// A fixed slide whatever the show is doing (a second room showing the announcements loop).
    Pinned(Box<Slide>),
}

/// The slide as audiences should see it right now: layers cleared, black, countdown and message applied.
pub fn effective_slide(s: &Snapshot) -> Slide {
    let mut slide = s.current.clone().unwrap_or_else(|| Slide::new("blank"));
    if s.black || (!s.layers.text && !s.layers.media && !s.layers.props) && s.countdown.is_none() {
        slide.elements.clear();
        slide.background = Background::Solid {
            color: Color::BLACK,
        };
        if s.black {
            return slide;
        }
    }
    if !s.layers.media && !matches!(slide.background, Background::Solid { .. }) {
        slide.background = Background::Solid {
            color: Color::BLACK,
        };
    }
    if s.layers.media {
        slide.backdrop = s.backdrop.clone();
    }
    let views = if slide.builds.is_empty() {
        Vec::new()
    } else {
        crate::anim::build_view(&slide, s.build_step, s.build_ms)
    };
    let keep: Vec<bool> = slide
        .elements
        .iter()
        .map(|e| match e {
            Element::Text(_) => s.layers.text,
            Element::Shape(_) | Element::Picture(_) => s.layers.props,
        })
        .collect();
    let mut i = 0;
    slide.elements.retain(|_| {
        let k = keep[i];
        i += 1;
        k
    });
    slide.view = views
        .into_iter()
        .zip(keep.iter())
        .filter(|(_, k)| **k)
        .map(|(v, _)| v)
        .collect();
    slide.builds.clear();
    if let Some((label, ms)) = &s.countdown {
        let mut clock = TextBox::new(
            Rect::new(0.05, 0.3, 0.9, 0.4),
            vec![Paragraph {
                runs: vec![Run::new(format_clock(*ms)).sized(0.3).bold()],
                ..Default::default()
            }],
        );
        clock.autofit = AutoFit::Fill;
        let mut title = TextBox::new(
            Rect::new(0.05, 0.12, 0.9, 0.16),
            vec![Paragraph::plain(label.clone())],
        );
        title.autofit = AutoFit::Shrink;
        slide.elements.push(Element::Text(clock));
        slide.elements.push(Element::Text(title));
    }
    if let Some(m) = &s.message {
        let mut bar = Shape {
            kind: ShapeKind::Rect,
            rect: Rect::new(0.0, 0.86, 1.0, 0.14),
            fill: Some(Color(0, 0, 0, 200)),
            stroke: None,
            radius: 0.0,
            text: None,
        };
        let mut tb = TextBox::new(
            Rect::new(0.03, 0.865, 0.94, 0.13),
            vec![Paragraph {
                runs: vec![Run::new(m.clone()).sized(0.07).bold()],
                ..Default::default()
            }],
        );
        tb.autofit = AutoFit::Shrink;
        bar.text = None;
        slide.elements.push(Element::Shape(bar));
        slide.elements.push(Element::Text(tb));
    }
    slide
}

fn blit(dst: &mut Frame, src: &Frame, x: i32, y: i32) {
    for sy in 0..src.height {
        for sx in 0..src.width {
            let p = src.px(sx, sy);
            dst.blend(
                x + sx as i32,
                y + sy as i32,
                Color(p[0], p[1], p[2], p[3]),
                1.0,
            );
        }
    }
}

fn text_slide(bg: Color, boxes: Vec<TextBox>) -> Slide {
    let mut s = Slide::new("stage");
    s.background = Background::Solid { color: bg };
    s.elements = boxes.into_iter().map(Element::Text).collect();
    s
}

/// The stage/confidence display: the slide the stage is on with its position marked, the next
/// slide (and the one after, if the layout has room) before the audience sees them, notes, clock,
/// countdown and messages. `clock_ms_of_day` is supplied by the caller.
pub fn render_stage(
    s: &Snapshot,
    layout: &StageLayout,
    w: u32,
    h: u32,
    clock_ms_of_day: i64,
) -> Frame {
    let mut boxes = Vec::new();
    let label = |r: Rect, text: String, size: f32, bold: bool, color: Color, align: HAlign| {
        let mut run = Run::new(text).sized(size).colored(color);
        run.bold = bold;
        let mut tb = TextBox::new(
            r,
            vec![Paragraph {
                runs: vec![run],
                ..Default::default()
            }],
        );
        tb.halign = align;
        tb.valign = VAlign::Top;
        tb.autofit = AutoFit::Shrink;
        tb
    };
    let dim = Color::rgb(150, 160, 175);
    let on_stage = s.stage_current.is_some();
    let pos = s.stage_index.map(|i| i + 1).unwrap_or(0);
    if let Some(r) = layout.current {
        let part = if s.stage_label.is_empty() {
            String::new()
        } else {
            format!("  {}", s.stage_label)
        };
        let ahead = match s.audience_in_ms {
            Some(ms) => format!("   screens in {}", format_clock(ms)),
            None => String::new(),
        };
        boxes.push(label(
            Rect::new(r.x, r.y - 0.045, r.w, 0.04),
            format!("NOW {pos}/{}{part}{ahead}", s.total),
            0.03,
            false,
            if s.audience_in_ms.is_some() {
                Color::rgb(120, 220, 140)
            } else {
                dim
            },
            HAlign::Left,
        ));
    }
    if let Some(r) = layout.next {
        boxes.push(label(
            Rect::new(r.x, r.y - 0.045, r.w, 0.04),
            "NEXT".into(),
            0.03,
            false,
            dim,
            HAlign::Left,
        ));
    }
    if let Some(r) = layout.after {
        boxes.push(label(
            Rect::new(r.x, r.y - 0.045, r.w, 0.04),
            "AFTER".into(),
            0.03,
            false,
            dim,
            HAlign::Left,
        ));
    }
    if let Some(r) = layout.notes {
        let text = s.stage_notes.clone();
        boxes.push(label(r, text, 0.06, false, Color::WHITE, HAlign::Left));
    }
    if let Some(r) = layout.timer {
        if let Some((l, ms)) = &s.countdown {
            let c = if *ms < 30_000 {
                Color::rgb(255, 90, 90)
            } else {
                Color::rgb(120, 220, 140)
            };
            let mut tb = label(
                r,
                format!("{l} {}", format_clock(*ms)),
                0.12,
                true,
                c,
                HAlign::Right,
            );
            tb.valign = VAlign::Middle;
            boxes.push(tb);
        }
    }
    if let Some(r) = layout.clock {
        let secs = clock_ms_of_day.rem_euclid(86_400_000) / 1000;
        boxes.push(label(
            r,
            format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60),
            0.07,
            true,
            Color::WHITE,
            HAlign::Right,
        ));
    }
    if let (Some(r), Some(m)) = (layout.message, &s.message) {
        let mut tb = label(
            r,
            m.clone(),
            0.07,
            true,
            Color::rgb(255, 255, 255),
            HAlign::Center,
        );
        tb.valign = VAlign::Middle;
        boxes.push(tb);
    }
    let (mut frame, _) = render_slide(&text_slide(layout.background, boxes), w, h);
    let line = |frame: &mut Frame, ox: i32, oy: i32, fw: u32, fh: u32, c: Color| {
        for x in 0..fw {
            frame.blend(ox + x as i32, oy, c, 1.0);
            frame.blend(ox + x as i32, oy + fh as i32 - 1, c, 1.0);
        }
        for y in 0..fh {
            frame.blend(ox, oy + y as i32, c, 1.0);
            frame.blend(ox + fw as i32 - 1, oy + y as i32, c, 1.0);
        }
    };
    let thumb = |frame: &mut Frame,
                 slide: &Slide,
                 r: Rect,
                 snap: &Snapshot,
                 border: Color|
     -> Option<(i32, i32, u32, u32)> {
        let (tw, th) = ((r.w * w as f32) as u32, (r.h * h as f32) as u32);
        if tw < 2 || th < 2 {
            return None;
        }
        let aspect = w as f32 / h as f32;
        let (fw, fh) = if tw as f32 / th as f32 > aspect {
            ((th as f32 * aspect) as u32, th)
        } else {
            (tw, (tw as f32 / aspect) as u32)
        };
        let mut sn = snap.clone();
        sn.current = Some(slide.clone());
        sn.countdown = None;
        sn.message = None;
        let (f, _) = render_slide(&effective_slide(&sn), fw.max(2), fh.max(2));
        let (ox, oy) = ((r.x * w as f32) as i32, (r.y * h as f32) as i32);
        blit(frame, &f, ox, oy);
        line(frame, ox, oy, fw, fh, border);
        Some((ox, oy, fw, fh))
    };
    let edge = Color(90, 100, 120, 255);
    if let (Some(r), Some(c)) = (layout.current, &s.stage_current) {
        let border = if s.audience_in_ms.is_some() {
            Color(120, 220, 140, 255)
        } else {
            edge
        };
        if let Some((ox, oy, fw, fh)) = thumb(&mut frame, c, r, s, border) {
            // position marker: progress along the bottom of the live slide
            let total = s.total.max(1) as u32;
            let bar_h = (fh / 40).max(3);
            for x in 0..fw {
                for y in 0..bar_h {
                    let c = if x < fw * pos as u32 / total {
                        Color(120, 190, 255, 255)
                    } else {
                        Color(40, 46, 60, 255)
                    };
                    frame.blend(ox + x as i32, oy + fh as i32 + 2 + y as i32, c, 1.0);
                }
            }
        }
    }
    if let (Some(r), Some(n)) = (layout.next, &s.stage_next) {
        thumb(&mut frame, n, r, s, edge);
    }
    if let (Some(r), Some(n)) = (layout.after, &s.stage_after) {
        thumb(&mut frame, n, r, s, edge);
    }
    let _ = on_stage;
    frame
}

/// Render a feed at a size.
pub fn render_feed(feed: &Feed, s: &Snapshot, w: u32, h: u32, clock_ms_of_day: i64) -> Frame {
    match feed {
        Feed::Main => render_slide(&effective_slide(s), w, h).0,
        Feed::Fill => render_overlay(&effective_slide(s), w, h).0,
        Feed::Key => render_overlay(&effective_slide(s), w, h).0.alpha_as_luma(),
        Feed::Stage(l) => render_stage(s, l, w, h, clock_ms_of_day),
        Feed::Pinned(slide) => render_slide(slide, w, h).0,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    #[error("output closed")]
    Closed,
    #[error("{0}")]
    Failed(String),
}

/// One thing a picture goes to.
pub trait PresentationOutput: Send {
    /// "Monitor 2 (1920x1080)", "NDI SnapEye Slides", "Browser: 3 viewers".
    fn label(&self) -> String;
    fn size(&self) -> (u32, u32);
    fn present(&mut self, frame: &Frame, seq: u64) -> Result<(), OutputError>;
    /// Flash this output's own identification (the monitor number) on or off.
    fn identify(&mut self, _on: bool) -> Result<(), OutputError> {
        Ok(())
    }
    /// Does this output use the picture of the slide that comes next, to be ready for it (a TV that
    /// can load ahead)? Rendering it costs a frame per slide change, so it is asked first.
    fn wants_prefetch(&self) -> bool {
        false
    }
    /// The picture the next slide will have on this output.
    fn prefetch(&mut self, _next: &Frame) {}
}

/// Pictures kept in memory: tests and thumbnails.
#[derive(Clone, Default)]
pub struct MemoryOutput {
    pub frames: Arc<Mutex<Vec<(u64, Frame)>>>,
    pub size: (u32, u32),
}

impl MemoryOutput {
    pub fn new(w: u32, h: u32) -> Self {
        MemoryOutput {
            frames: Default::default(),
            size: (w, h),
        }
    }
    pub fn last(&self) -> Option<Frame> {
        self.frames
            .lock()
            .expect("lock")
            .last()
            .map(|f| f.1.clone())
    }
    pub fn count(&self) -> usize {
        self.frames.lock().expect("lock").len()
    }
}

impl PresentationOutput for MemoryOutput {
    fn label(&self) -> String {
        "memory".into()
    }
    fn size(&self) -> (u32, u32) {
        self.size
    }
    fn present(&mut self, frame: &Frame, seq: u64) -> Result<(), OutputError> {
        self.frames.lock().expect("lock").push((seq, frame.clone()));
        Ok(())
    }
}

struct Slot {
    id: String,
    feed: Feed,
    out: Box<dyn PresentationOutput>,
    last_seq: Option<u64>,
    last_tick: i64,
    /// Errors do not stop the show: the output is marked and retried on the next change.
    error: Option<String>,
    /// The slide index whose successor was last offered to the output.
    prefetched_for: Option<usize>,
}

#[derive(Default)]
pub struct OutputHub {
    slots: Vec<Slot>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutputStatus {
    pub id: String,
    pub label: String,
    pub error: Option<String>,
    pub shown_seq: Option<u64>,
}

impl OutputHub {
    pub fn add(&mut self, id: &str, feed: Feed, out: Box<dyn PresentationOutput>) {
        self.slots.push(Slot {
            id: id.into(),
            feed,
            out,
            last_seq: None,
            last_tick: -1,
            error: None,
            prefetched_for: None,
        });
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let n = self.slots.len();
        self.slots.retain(|s| s.id != id);
        self.slots.len() != n
    }

    pub fn set_feed(&mut self, id: &str, feed: Feed) {
        if let Some(s) = self.slots.iter_mut().find(|s| s.id == id) {
            s.feed = feed;
            s.last_seq = None;
        }
    }

    pub fn identify(&mut self, id: &str, on: bool) -> Result<(), OutputError> {
        match self.slots.iter_mut().find(|s| s.id == id) {
            Some(s) => s.out.identify(on),
            None => Err(OutputError::Closed),
        }
    }

    pub fn status(&self) -> Vec<OutputStatus> {
        self.slots
            .iter()
            .map(|s| OutputStatus {
                id: s.id.clone(),
                label: s.out.label(),
                error: s.error.clone(),
                shown_seq: s.last_seq,
            })
            .collect()
    }

    /// Draw the snapshot on every output that has not drawn this `seq` yet. Each distinct
    /// (feed, size) is rendered once and shared. Returns how many outputs were updated.
    pub fn publish(&mut self, snap: &Snapshot, clock_ms_of_day: i64) -> usize {
        let mut cache: HashMap<(String, (u32, u32)), Frame> = HashMap::new();
        let mut updated = 0;
        for s in &mut self.slots {
            // the stage clock ticks every second, so a stage feed redraws when the second changes
            let tick = if matches!(s.feed, Feed::Stage(_)) {
                clock_ms_of_day / 1000
            } else {
                0
            };
            if s.last_seq == Some(snap.seq) && s.last_tick == tick {
                continue;
            }
            let size = s.out.size();
            let key = (format!("{:?}{}", s.feed, tick), size);
            let frame = cache
                .entry(key)
                .or_insert_with(|| render_feed(&s.feed, snap, size.0, size.1, clock_ms_of_day));
            match s.out.present(frame, snap.seq) {
                Ok(()) => {
                    s.last_seq = Some(snap.seq);
                    s.last_tick = tick;
                    s.error = None;
                    updated += 1;
                }
                Err(e) => s.error = Some(e.to_string()),
            }
            // an output that can load ahead gets the next slide's picture once per slide
            if s.error.is_none() && s.out.wants_prefetch() && s.prefetched_for != Some(snap.index) {
                s.prefetched_for = Some(snap.index);
                if let Some(next) = &snap.next {
                    let mut ahead = snap.clone();
                    ahead.current = Some(next.clone());
                    ahead.build_step = 0;
                    ahead.build_ms = 0;
                    ahead.backdrop = None;
                    let f = render_feed(&s.feed, &ahead, size.0, size.1, clock_ms_of_day);
                    s.out.prefetch(&f);
                }
            }
        }
        updated
    }
}
