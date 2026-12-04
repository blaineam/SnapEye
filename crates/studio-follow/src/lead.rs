//! Lead logic: the stage (confidence) view shows the next slide before the audience sees it, and
//! the audience screens advance when the tracker says the lyrics or presenter have reached it,
//! accounting for the program delay when the slides are added to the delayed program feed.

use serde::{Deserialize, Serialize};

use crate::model::Micros;

#[derive(Clone, Debug)]
pub struct LeadConfig {
    /// Show the next slide on the stage view this long before the current one is expected to end.
    /// `None`: as soon as the current slide is reached.
    pub stage_lead_us: Option<Micros>,
    /// How far the program feed is delayed behind the room.
    pub program_delay_us: Micros,
    /// True when slides are mixed into the program before its delay buffer (they are delayed with
    /// the cameras, so they advance when the words are sung). False when they are layered on the
    /// already-delayed program: they must wait the delay too, or viewers see them early.
    pub slides_before_delay: bool,
}

impl Default for LeadConfig {
    fn default() -> Self {
        LeadConfig {
            stage_lead_us: Some(4_000_000),
            program_delay_us: 0,
            slides_before_delay: true,
        }
    }
}

/// When each output should show a slide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub slide: usize,
    /// For the screens in the room (never earlier than now).
    pub room_due_us: Micros,
    /// For the program feed.
    pub program_due_us: Micros,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageView {
    pub current: usize,
    pub next: Option<usize>,
    pub after: Option<usize>,
}

pub struct LeadPlanner {
    cfg: LeadConfig,
    slides: usize,
    /// Smoothed time per line, learned as the lines go by.
    line_us: f32,
    last_line: Option<(usize, usize, Micros)>,
}

impl LeadPlanner {
    pub fn new(cfg: LeadConfig, slides: usize) -> Self {
        LeadPlanner {
            cfg,
            slides,
            line_us: 4_000_000.0,
            last_line: None,
        }
    }

    /// When the audience outputs advance to `slide`, given that the words were heard at
    /// `heard_at_us` and recognised at `now`.
    pub fn schedule(&self, slide: usize, heard_at_us: Micros, now: Micros) -> Schedule {
        let program = if self.cfg.slides_before_delay {
            heard_at_us
        } else {
            heard_at_us + self.cfg.program_delay_us
        };
        Schedule {
            slide,
            room_due_us: now.max(heard_at_us),
            program_due_us: now.max(program),
        }
    }

    /// The tracker's place moved to `line` of `lines` in `slide` at `now`: learn the singing speed.
    pub fn observe(&mut self, slide: usize, line: usize, now: Micros) {
        if let Some((s, l, t)) = self.last_line {
            if s == slide && line == l + 1 {
                let d = now.saturating_sub(t) as f32;
                if (500_000.0..20_000_000.0).contains(&d) {
                    self.line_us = 0.7 * self.line_us + 0.3 * d;
                }
            }
        }
        if self.last_line.map(|x| (x.0, x.1)) != Some((slide, line)) {
            self.last_line = Some((slide, line, now));
        }
    }

    /// Expected time until the current slide ends, from where in it we are.
    pub fn time_left_us(&self, line: usize, lines: usize, since_line_start_us: Micros) -> Micros {
        let lines_left = lines.saturating_sub(line + 1) as f32;
        let in_line = (self.line_us - since_line_start_us as f32).max(0.0);
        (lines_left * self.line_us + in_line) as Micros
    }

    /// What the stage view shows now.
    pub fn stage(&self, current: usize, line: usize, lines: usize, now: Micros) -> StageView {
        let since = self
            .last_line
            .filter(|x| x.0 == current && x.1 == line)
            .map(|x| now.saturating_sub(x.2))
            .unwrap_or(0);
        let show_next = match self.cfg.stage_lead_us {
            None => true,
            Some(lead) => self.time_left_us(line, lines, since) <= lead,
        };
        let next = (current + 1 < self.slides).then_some(current + 1);
        StageView {
            current,
            next: if show_next { next } else { None },
            after: if show_next && current + 2 < self.slides {
                Some(current + 2)
            } else {
                None
            },
        }
    }
}
