//! The autopilot controller: the armed switch, safety gates, undo, manual override, status.
//!
//! Principles (the owner's): a clear armed/disarmed switch; a visible "where I think we are" with
//! confidence and the reason for the last advance; a short undo window; manual triggers always win
//! and pause autopilot for a moment, after which it resumes from the new place; nothing wild on
//! weak evidence.

use serde::{Deserialize, Serialize};

use crate::follower::Follower;
use crate::model::{Micros, Moved, TimedWord};

#[derive(Clone, Debug)]
pub struct AutopilotConfig {
    /// 0 cautious .. 1 eager: moves the confidence needed to advance (per event).
    pub sensitivity: f32,
    /// Autopilot pauses this long after a manual trigger (or an undo).
    pub manual_pause_us: Micros,
    pub undo_window_us: Micros,
    /// Never advance twice within this time.
    pub min_gap_us: Micros,
}

impl Default for AutopilotConfig {
    fn default() -> Self {
        AutopilotConfig {
            sensitivity: 0.5,
            manual_pause_us: 4_000_000,
            undo_window_us: 6_000_000,
            min_gap_us: 700_000,
        }
    }
}

impl AutopilotConfig {
    /// Confidence needed for a step of one slide.
    pub fn min_confidence(&self) -> f32 {
        (0.45 + (0.5 - self.sensitivity.clamp(0.0, 1.0)) * 0.3).clamp(0.25, 0.9)
    }
}

/// A slide change the autopilot decided on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Advance {
    pub from: Option<usize>,
    pub to: usize,
    pub at_us: Micros,
    /// When the words that caused it were spoken or sung (the recognition delay is `at_us` minus this).
    pub heard_at_us: Micros,
    pub confidence: f32,
    pub why: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Disarmed,
    Armed,
    /// A manual trigger (or undo) paused autopilot until the given time.
    Paused {
        until_us: Micros,
    },
}

/// Everything the operator and stage views show about the autopilot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// The slide on the audience screens.
    pub shown: Option<usize>,
    /// Where the tracker thinks the people on stage are (may be ahead of what is shown).
    pub believed: Option<usize>,
    pub line: Option<usize>,
    pub confidence: f32,
    pub sensitivity: f32,
    pub last_advance: Option<Advance>,
    /// An undo is possible until this time.
    pub undo_until_us: Option<Micros>,
    /// Why the last move was refused, if one was.
    pub last_refusal: Option<String>,
}

pub struct Autopilot<F: Follower> {
    pub follower: F,
    cfg: AutopilotConfig,
    state: State,
    shown: Option<usize>,
    last_advance: Option<Advance>,
    last_advance_at: Option<Micros>,
    undo_until: Option<Micros>,
    last_refusal: Option<String>,
}

impl<F: Follower> Autopilot<F> {
    pub fn new(follower: F, cfg: AutopilotConfig) -> Self {
        Autopilot {
            follower,
            cfg,
            state: State::Disarmed,
            shown: None,
            last_advance: None,
            last_advance_at: None,
            undo_until: None,
            last_refusal: None,
        }
    }

    pub fn config(&self) -> &AutopilotConfig {
        &self.cfg
    }
    pub fn set_sensitivity(&mut self, s: f32) {
        self.cfg.sensitivity = s.clamp(0.0, 1.0);
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn shown(&self) -> Option<usize> {
        self.shown
    }

    /// Autopilot starts following from the slide that is on the screens now.
    pub fn arm(&mut self, shown: Option<usize>) {
        self.shown = shown.or(self.shown);
        if let Some(s) = self.shown {
            self.follower.relocate(s);
        }
        self.state = State::Armed;
        self.last_refusal = None;
    }

    pub fn disarm(&mut self) {
        self.state = State::Disarmed;
    }

    /// The operator showed a slide themselves (key, clicker, remote, rundown). It always wins.
    pub fn manual(&mut self, slide: usize, now: Micros) {
        self.shown = Some(slide);
        self.follower.relocate(slide);
        if self.state != State::Disarmed {
            self.state = State::Paused {
                until_us: now + self.cfg.manual_pause_us,
            };
        }
        self.undo_until = None;
    }

    /// The operator holds the autopilot (it keeps listening but does not move) for `ms`, or until
    /// [`Self::resume`] when `ms` is `None`. Ignored while disarmed.
    pub fn hold(&mut self, now: Micros, ms: Option<u32>) {
        if self.state != State::Disarmed {
            self.state = State::Paused {
                until_us: ms.map_or(Micros::MAX, |m| now + m as u64 * 1000),
            };
        }
    }

    /// End a pause or hold now and follow from the slide on the screens.
    pub fn resume(&mut self) {
        if matches!(self.state, State::Paused { .. }) {
            self.state = State::Armed;
            if let Some(s) = self.shown {
                self.follower.relocate(s);
            }
        }
    }

    /// Take back the last advance if it is recent enough. Returns the slide to show again.
    pub fn undo(&mut self, now: Micros) -> Option<usize> {
        let until = self.undo_until?;
        if now > until {
            return None;
        }
        let adv = self.last_advance.take()?;
        let back = adv.from?;
        self.undo_until = None;
        self.manual(back, now);
        Some(back)
    }

    fn resume_if_due(&mut self, now: Micros) {
        if let State::Paused { until_us } = self.state {
            if now >= until_us {
                self.state = State::Armed;
                if let Some(s) = self.shown {
                    self.follower.relocate(s); // resume from the new place
                }
            }
        }
    }

    fn consider(&mut self, m: Moved, now: Micros) -> Option<Advance> {
        if self.state != State::Armed {
            return None;
        }
        if Some(m.to) == self.shown {
            return None;
        }
        let conf = m.confidence;
        let ok = match self.shown {
            None => conf >= 0.8,
            Some(cur) => {
                let delta = (m.to as isize - cur as isize).unsigned_abs();
                match delta {
                    0 | 1 => conf >= self.cfg.min_confidence(),
                    2 => conf >= self.cfg.min_confidence().max(0.75),
                    _ => conf >= 0.9,
                }
            }
        };
        if !ok {
            self.last_refusal = Some(format!(
                "not sure enough ({:.0}%) to go to slide {}",
                conf * 100.0,
                m.to + 1
            ));
            if let Some(s) = self.shown.filter(|&s| s.abs_diff(m.to) >= 2) {
                self.follower.relocate(s); // disbelieve a far move; it must be earned again
            }
            return None;
        }
        if self
            .last_advance_at
            .is_some_and(|t| now.saturating_sub(t) < self.cfg.min_gap_us)
        {
            self.last_refusal = Some("advanced a moment ago".into());
            return None;
        }
        let adv = Advance {
            from: self.shown,
            to: m.to,
            at_us: now,
            heard_at_us: m.at_us,
            confidence: conf,
            why: m.why,
        };
        self.shown = Some(m.to);
        self.last_advance = Some(adv.clone());
        self.last_advance_at = Some(now);
        self.undo_until = Some(now + self.cfg.undo_window_us);
        self.last_refusal = None;
        Some(adv)
    }

    /// Recognised words arrived; `now` is the show clock. Returns the slide changes to perform.
    pub fn on_words(&mut self, words: &[TimedWord], now: Micros) -> Vec<Advance> {
        self.resume_if_due(now);
        let mut out = vec![];
        for w in words {
            if let Some(m) = self.follower.push(w) {
                out.extend(self.consider(m, now));
            }
        }
        out
    }

    /// Time passes (call at least a few times a second while armed).
    pub fn tick(&mut self, now: Micros) -> Vec<Advance> {
        self.resume_if_due(now);
        let mut out = vec![];
        if let Some(m) = self.follower.tick(now) {
            out.extend(self.consider(m, now));
        }
        out
    }

    pub fn status(&self, now: Micros) -> Status {
        let believed = self.follower.guess();
        Status {
            state: self.state,
            shown: self.shown,
            believed: believed.as_ref().map(|e| e.section),
            line: believed.as_ref().map(|e| e.line),
            confidence: believed.as_ref().map(|e| e.confidence).unwrap_or(0.0),
            sensitivity: self.cfg.sensitivity,
            last_advance: self.last_advance.clone(),
            undo_until_us: self.undo_until.filter(|&u| u >= now),
            last_refusal: self.last_refusal.clone(),
        }
    }
}
