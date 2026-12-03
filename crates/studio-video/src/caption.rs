//! The caption layer: timed caption cues burned into the program as styled text on a plate.
//!
//! Cues arrive on the undelayed show clock from the caption engine. Burned into the delayed stream
//! output, the layer shifts every cue later by the delay (`shift_us`) so the words line up with the
//! speech in the picture; burned into the live program (the local recording) the shift is zero. Everything here is a pure function of the time, so the same
//! cues draw the same pixels live and in a re-render.

use serde::{Deserialize, Serialize};
use studio_core::scene::Rect;
use studio_core::time::Micros;

use crate::frame::Frame;
use crate::titleraster::blit_text;

/// One caption: shown from `start` until `end` (show-clock microseconds, undelayed).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptionCue {
    /// Replacement key: a cue with the same non-zero `id` replaces the earlier one (a provisional
    /// caption becoming final). Zero means no id; then the start is the key.
    #[serde(default)]
    pub id: u64,
    pub start: Micros,
    pub end: Micros,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionPosition {
    Bottom,
    Middle,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaptionStyle {
    /// Height of a text line as a percentage of the canvas height.
    pub text_height_pct: f32,
    pub text_rgba: [u8; 4],
    /// The plate behind the text; alpha 0 for none.
    pub plate_rgba: [u8; 4],
    pub position: CaptionPosition,
    /// Distance kept clear of every edge, as a fraction of the canvas (title-safe is 0.05).
    pub safe_margin: f32,
    /// The widest a line may be, as a fraction of the canvas width inside the safe area.
    pub max_width: f32,
    pub max_lines: usize,
    pub fade_us: Micros,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        CaptionStyle {
            text_height_pct: 5.0,
            text_rgba: [255, 255, 255, 255],
            plate_rgba: [0, 0, 0, 190],
            position: CaptionPosition::Bottom,
            safe_margin: 0.05,
            max_width: 0.8,
            max_lines: 2,
            fade_us: 150_000,
        }
    }
}

/// A caption ready to draw: a picture, where it goes, and how opaque it is right now.
pub struct RenderedCaption {
    pub frame: Frame,
    pub rect: Rect,
    pub alpha: f32,
}

#[derive(Clone, Debug, Default)]
pub struct CaptionLayer {
    pub style: CaptionStyle,
    pub cues: Vec<CaptionCue>,
    /// How much later than the show clock the audience sees the program (the delay).
    pub shift_us: Micros,
}

/// Greedy word wrap to `max_chars` columns; a word longer than a line is split. When there are
/// more than `max_lines`, the newest lines are kept (captions scroll up).
pub fn wrap(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let max_chars = max_chars.max(1);
    let mut lines: Vec<String> = Vec::new();
    // An explicit line break in the cue always starts a new line.
    for para in text.split('\n') {
        wrap_para(para, max_chars, &mut lines);
    }
    let keep = max_lines.max(1);
    if lines.len() > keep {
        lines.drain(..lines.len() - keep);
    }
    lines
}

fn wrap_para(text: &str, max_chars: usize, lines: &mut Vec<String>) {
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let mut word = word.to_string();
        while word.chars().count() > max_chars {
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            let head: String = word.chars().take(max_chars).collect();
            word = word.chars().skip(max_chars).collect();
            lines.push(head);
        }
        let need = if cur.is_empty() { 0 } else { 1 } + word.chars().count();
        if cur.chars().count() + need > max_chars {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
}

impl CaptionLayer {
    pub fn new(style: CaptionStyle, shift_us: Micros) -> Self {
        CaptionLayer {
            style,
            cues: Vec::new(),
            shift_us,
        }
    }

    /// Add a cue. A cue with the same start replaces the earlier one (a growing hypothesis).
    pub fn push(&mut self, cue: CaptionCue) {
        let same = |c: &CaptionCue| {
            if cue.id != 0 {
                c.id == cue.id
            } else {
                c.id == 0 && c.start == cue.start
            }
        };
        match self.cues.iter_mut().find(|c| same(c)) {
            Some(c) => *c = cue,
            None => self.cues.push(cue),
        }
        self.cues.sort_by_key(|c| c.start);
    }

    /// The same cues on a recording's clock (zero at `start`), for a re-render.
    pub fn rebased(&self, start: Micros) -> CaptionLayer {
        CaptionLayer {
            style: self.style,
            shift_us: self.shift_us,
            cues: self
                .cues
                .iter()
                .filter(|c| c.end > start)
                .map(|c| CaptionCue {
                    id: c.id,
                    start: c.start.saturating_sub(start),
                    end: c.end - start,
                    text: c.text.clone(),
                })
                .collect(),
        }
    }

    /// The cue on air at `t` and how opaque it is. When cues overlap the one that started last
    /// wins.
    pub fn active(&self, t: Micros) -> Option<(&CaptionCue, f32)> {
        let cue = self
            .cues
            .iter()
            .rev()
            .find(|c| c.start + self.shift_us <= t && t < c.end + self.shift_us)?;
        let (s, e) = (cue.start + self.shift_us, cue.end + self.shift_us);
        let fade = self.style.fade_us.max(1) as f32;
        let a_in = ((t - s) as f32 / fade).min(1.0);
        let a_out = ((e - t) as f32 / fade).min(1.0);
        Some((cue, a_in.min(a_out).clamp(0.0, 1.0)))
    }

    /// Draw the caption for time `t` on a canvas of this size, or `None` when nothing is on air.
    pub fn render(&self, t: Micros, canvas_w: u32, canvas_h: u32) -> Option<RenderedCaption> {
        let (cue, alpha) = self.active(t)?;
        let st = &self.style;
        let scale = ((canvas_h as f32 * st.text_height_pct / 100.0) / 8.0)
            .round()
            .max(1.0) as u32;
        let glyph = 8 * scale;
        let pad = scale * 3;
        let margin_px = (st.safe_margin * canvas_w.min(canvas_h) as f32) as u32;
        let avail = (canvas_w as f32 * st.max_width)
            .min((canvas_w - 2 * margin_px.min(canvas_w / 2)) as f32);
        let max_chars = (((avail as u32).saturating_sub(2 * pad)) / glyph).max(1) as usize;
        let lines = wrap(&cue.text, max_chars, st.max_lines);
        if lines.is_empty() {
            return None;
        }
        let widest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u32;
        let line_h = glyph + scale * 2;
        let w = widest * glyph + 2 * pad;
        let h = lines.len() as u32 * line_h - scale * 2 + 2 * pad;
        let mut f = Frame::solid(w, h, st.plate_rgba, 0);
        for (i, line) in lines.iter().enumerate() {
            // Centre each line on the plate.
            let lw = line.chars().count() as u32 * glyph;
            blit_text(
                &mut f,
                line,
                pad + (widest * glyph - lw) / 2,
                pad + i as u32 * line_h,
                scale,
                st.text_rgba,
            );
        }
        let (cw, ch) = (canvas_w as f32, canvas_h as f32);
        let (rw, rh) = (w as f32 / cw, h as f32 / ch);
        let m = st.safe_margin;
        let y = match st.position {
            CaptionPosition::Bottom => 1.0 - m - rh,
            CaptionPosition::Top => m,
            CaptionPosition::Middle => (1.0 - rh) / 2.0,
        };
        // Whole pixels, centred, so the picture is copied 1:1.
        let x_px = ((canvas_w - w.min(canvas_w)) / 2) as f32;
        let y_px = (y * ch).round();
        Some(RenderedCaption {
            frame: f,
            rect: Rect {
                x: x_px / cw,
                y: y_px / ch,
                w: rw,
                h: rh,
            },
            alpha,
        })
    }
}

/// Where each recorded cue lands in an edited output. `kept` are the stretches of the recording
/// that survive, in order (source times); the output is those stretches laid end to end. A cue
/// keeps its text: the part inside a kept stretch is moved to output time, the part outside is
/// dropped (a cue spanning a removed stretch becomes one cue per kept part it touches), and a cue
/// wholly in a removed stretch disappears. A cue that was replaced by a later one with the same
/// id is already gone, and overlaps are resolved by ending the earlier cue where the next starts.
/// The result is sorted, inside `0..total`, and has no overlaps.
pub fn remap_cues(cues: &[CaptionCue], kept: &[(Micros, Micros)]) -> Vec<CaptionCue> {
    // Normalise the kept stretches: sorted, merged, no empties.
    let mut ranges: Vec<(Micros, Micros)> = kept.iter().copied().filter(|(a, b)| a < b).collect();
    ranges.sort();
    let mut merged: Vec<(Micros, Micros)> = Vec::new();
    for (a, b) in ranges {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    // A later cue with the same non-zero id replaces the earlier one.
    let mut latest: Vec<&CaptionCue> = Vec::new();
    for c in cues {
        if c.id != 0 {
            latest.retain(|x| x.id != c.id);
        }
        latest.push(c);
    }
    let mut out: Vec<CaptionCue> = Vec::new();
    for c in latest {
        let mut offset = 0;
        for &(a, b) in &merged {
            let (s, e) = (c.start.max(a), c.end.min(b));
            if s < e {
                out.push(CaptionCue {
                    id: c.id,
                    start: offset + (s - a),
                    end: offset + (e - a),
                    text: c.text.clone(),
                });
            }
            offset += b - a;
        }
    }
    out.sort_by_key(|c| (c.start, c.end));
    let mut i = 0;
    while i + 1 < out.len() {
        if out[i].end > out[i + 1].start {
            out[i].end = out[i + 1].start;
        }
        if out[i].end <= out[i].start {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}
