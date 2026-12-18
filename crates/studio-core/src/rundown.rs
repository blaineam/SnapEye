//! The rundown: an ordered list of cues, stepped with advance, back and jump, optionally on timers.

use serde::{Deserialize, Serialize};

use crate::scene::Id;
use crate::time::Micros;
use crate::transition::Transition;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CueAction {
    /// Switch the program to a scene.
    Scene {
        scene: Id,
        #[serde(default)]
        transition: Option<Transition>,
    },
    /// Show a title from a template with these field values.
    Title {
        template: Id,
        #[serde(default)]
        values: std::collections::BTreeMap<String, String>,
    },
    HideTitle,
    /// Switch a scene's layout (the program's when `scene` is absent), with a motion.
    Layout {
        #[serde(default)]
        scene: Option<Id>,
        layout: Id,
        #[serde(default)]
        motion: Option<crate::layout::LayoutMove>,
    },
    /// A command for the slides and songs engine, opaque here (its own `Action` JSON, for example
    /// `{"type": "next"}`); the host takes it with `Studio::take_host_cues`.
    Slides {
        action: serde_json::Value,
    },
    Standby,
    Resume,
    Record {
        on: bool,
    },
    /// Start or stop a music bed (a media source id).
    Music {
        source: Id,
        on: bool,
    },
    /// Control a media clip (a source of kind `media`): play, pause, stop, restart, seek, volume.
    Media {
        clip: Id,
        command: crate::media::MediaCommand,
    },
    /// Put an overlay from the library up or down.
    Overlay {
        overlay: Id,
        on: bool,
    },
    /// Put a bug mark up or down (every mark when `mark` is absent), with its fade.
    Bug {
        #[serde(default)]
        mark: Option<Id>,
        on: bool,
    },
    /// A command for something outside the engine, named by `target` (`camera`, `audio`,
    /// `stream`, `ndi`, ...) with its own payload (for example `{"type":"preset","camera":"cam1",
    /// "preset":2}` for a camera preset, a mixer snapshot, a stream or NDI trigger). The host takes
    /// it with `Studio::take_host_cues`, like the slides engine's commands.
    Host {
        target: String,
        #[serde(default)]
        action: serde_json::Value,
    },
    /// A note for the operator; does nothing on air.
    Note {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub id: Id,
    pub name: String,
    pub actions: Vec<CueAction>,
    /// Advance to the next cue this long after this one fires (a scripted show).
    #[serde(default)]
    pub timer_us: Option<Micros>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rundown {
    pub cues: Vec<Cue>,
}

/// A cue that has just fired and what to do for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Fired {
    pub cue: Id,
    pub index: usize,
    pub actions: Vec<CueAction>,
    pub at: Micros,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RundownError {
    #[error("no cue called '{0}'")]
    NoSuchCue(String),
}

/// Runs a rundown. `cursor` is the cue that fired last. `armed` is a cue chosen by hand to fire
/// next (by id, so it survives an edit); without one the next cue is the one after the cursor.
#[derive(Clone, Debug)]
pub struct Runner {
    rundown: Rundown,
    cursor: Option<usize>,
    fired_at: Micros,
    paused: bool,
    armed: Option<Id>,
}

impl Runner {
    pub fn new(rundown: Rundown) -> Self {
        Runner {
            rundown,
            cursor: None,
            fired_at: 0,
            paused: false,
            armed: None,
        }
    }

    /// Replace the cues (the editor changed them), keeping the place in the show.
    pub fn set_rundown(&mut self, rundown: Rundown) {
        self.cursor = self.cursor.filter(|c| *c < rundown.cues.len());
        self.rundown = rundown;
        self.settle_armed();
    }

    /// Put the place in the show on cue `cursor` (the one that fired last), or before the first.
    pub fn set_cursor(&mut self, cursor: Option<usize>) {
        self.cursor = cursor.filter(|c| *c < self.rundown.cues.len());
        self.settle_armed();
    }

    /// Choose the cue `go` fires next without firing anything (`None` for the plain order again).
    /// Choosing the cue that is next anyway leaves nothing chosen, so there is no hidden state.
    pub fn arm(&mut self, index: Option<usize>) {
        self.armed = index
            .and_then(|i| self.rundown.cues.get(i))
            .map(|c| c.id.clone());
        self.settle_armed();
    }

    /// Index of the cue chosen by hand to fire next, if one is.
    pub fn armed(&self) -> Option<usize> {
        let id = self.armed.as_ref()?;
        self.rundown.cues.iter().position(|c| &c.id == id)
    }

    /// Forget a chosen cue that is gone, or that is the next one anyway.
    fn settle_armed(&mut self) {
        match self.armed() {
            Some(i) if Some(i) != self.following() => {}
            _ => self.armed = None,
        }
    }

    /// The cue after the cursor.
    fn following(&self) -> Option<usize> {
        let n = self.cursor.map_or(0, |c| c + 1);
        (n < self.rundown.cues.len()).then_some(n)
    }

    /// Start the current cue's timer again from `now` (its time was just set or changed).
    pub fn restart_timer(&mut self, now: Micros) {
        self.fired_at = now;
    }

    pub fn rundown(&self) -> &Rundown {
        &self.rundown
    }

    /// Index of the cue that fired last.
    pub fn current(&self) -> Option<usize> {
        self.cursor
    }

    /// Index of the cue `go` would fire: the one chosen by hand, else the one after the cursor.
    pub fn next(&self) -> Option<usize> {
        self.armed().or_else(|| self.following())
    }

    fn fire(&mut self, index: usize, at: Micros) -> Fired {
        self.armed = None;
        self.cursor = Some(index);
        self.fired_at = at;
        let c = &self.rundown.cues[index];
        Fired {
            cue: c.id.clone(),
            index,
            actions: c.actions.clone(),
            at,
        }
    }

    /// Fire the next cue. `None` at the end of the rundown.
    pub fn go(&mut self, now: Micros) -> Option<Fired> {
        let n = self.next()?;
        Some(self.fire(n, now))
    }

    /// Step back and fire the previous cue again. `None` if there is none.
    pub fn back(&mut self, now: Micros) -> Option<Fired> {
        let c = self.cursor?;
        let p = c.checked_sub(1)?;
        Some(self.fire(p, now))
    }

    pub fn jump(&mut self, cue: &str, now: Micros) -> Result<Fired, RundownError> {
        let i = self
            .rundown
            .cues
            .iter()
            .position(|c| c.id == cue)
            .ok_or_else(|| RundownError::NoSuchCue(cue.into()))?;
        Ok(self.fire(i, now))
    }

    /// Back to before the first cue.
    pub fn reset(&mut self) {
        self.cursor = None;
        self.armed = None;
    }

    pub fn set_paused(&mut self, paused: bool, now: Micros) {
        if self.paused && !paused {
            // Timers restart when resumed rather than firing at once.
            self.fired_at = now;
        }
        self.paused = paused;
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Fire every timed cue that has come due by `now`, in order, each at its due time.
    pub fn tick(&mut self, now: Micros) -> Vec<Fired> {
        let mut out = Vec::new();
        while !self.paused {
            let Some(c) = self.cursor else { break };
            let Some(timer) = self.rundown.cues[c].timer_us else {
                break;
            };
            let due = self.fired_at.saturating_add(timer);
            if due > now {
                break;
            }
            match self.go(due) {
                Some(f) => out.push(f),
                None => break,
            }
        }
        out
    }

    /// Time until the next timed cue, if one is pending.
    pub fn time_to_next(&self, now: Micros) -> Option<Micros> {
        if self.paused {
            return None;
        }
        let timer = self.rundown.cues.get(self.cursor?)?.timer_us?;
        self.next()?;
        Some(self.fired_at.saturating_add(timer).saturating_sub(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(id: &str, timer: Option<Micros>) -> Cue {
        Cue {
            id: id.into(),
            name: id.into(),
            actions: vec![CueAction::Scene {
                scene: id.into(),
                transition: None,
            }],
            timer_us: timer,
        }
    }

    fn runner(timers: [Option<Micros>; 4]) -> Runner {
        Runner::new(Rundown {
            cues: ["a", "b", "c", "d"]
                .iter()
                .zip(timers)
                .map(|(i, t)| cue(i, t))
                .collect(),
        })
    }

    #[test]
    fn go_walks_to_the_end_then_stops() {
        let mut r = runner([None; 4]);
        let ids: Vec<_> = std::iter::from_fn(|| r.go(0)).map(|f| f.cue).collect();
        assert_eq!(ids, ["a", "b", "c", "d"]);
        assert!(r.go(0).is_none());
        assert_eq!(r.current(), Some(3));
        assert_eq!(r.next(), None);
    }

    #[test]
    fn back_refires_the_previous_cue() {
        let mut r = runner([None; 4]);
        assert!(r.back(0).is_none());
        r.go(0);
        assert!(r.back(0).is_none(), "nothing before the first");
        r.go(0);
        r.go(0);
        assert_eq!(r.back(5).unwrap().cue, "b");
        assert_eq!(r.next(), Some(2));
    }

    #[test]
    fn jump_goes_anywhere_and_rejects_unknown() {
        let mut r = runner([None; 4]);
        assert_eq!(r.jump("c", 7).unwrap().index, 2);
        assert_eq!(r.go(8).unwrap().cue, "d");
        assert_eq!(r.jump("zzz", 9), Err(RundownError::NoSuchCue("zzz".into())));
    }

    #[test]
    fn timers_advance_by_themselves_and_catch_up_exactly() {
        let mut r = runner([Some(1000), Some(2000), None, None]);
        r.go(0);
        assert!(r.tick(999).is_empty());
        let f = r.tick(10_000);
        assert_eq!(
            f.iter().map(|f| (f.cue.as_str(), f.at)).collect::<Vec<_>>(),
            [("b", 1000), ("c", 3000)]
        );
        assert!(r.tick(99_999).is_empty(), "c has no timer");
    }

    #[test]
    fn pausing_stops_timers_and_resume_restarts_them() {
        let mut r = runner([Some(1000), None, None, None]);
        r.go(0);
        r.set_paused(true, 500);
        assert!(r.tick(5000).is_empty());
        assert_eq!(r.time_to_next(5000), None);
        r.set_paused(false, 5000);
        assert!(r.tick(5999).is_empty());
        assert_eq!(r.tick(6000).len(), 1);
    }

    #[test]
    fn time_to_next_counts_down() {
        let mut r = runner([Some(1000), None, None, None]);
        r.go(100);
        assert_eq!(r.time_to_next(400), Some(700));
    }

    #[test]
    fn timer_on_last_cue_does_nothing() {
        let mut r = runner([None, None, None, Some(1)]);
        r.jump("d", 0).unwrap();
        assert!(r.tick(100).is_empty());
        assert_eq!(r.time_to_next(0), None);
    }

    #[test]
    fn an_armed_cue_fires_next_and_is_then_forgotten() {
        let mut r = runner([None; 4]);
        r.go(0);
        r.arm(Some(3));
        assert_eq!(r.current(), Some(0), "choosing fires nothing");
        assert_eq!((r.armed(), r.next()), (Some(3), Some(3)));
        assert_eq!(r.go(1).unwrap().cue, "d");
        assert_eq!(
            (r.armed(), r.next()),
            (None, None),
            "the end, plain order again"
        );
    }

    #[test]
    fn arming_the_cue_that_is_next_anyway_or_nothing_leaves_plain_order() {
        let mut r = runner([None; 4]);
        r.go(0);
        r.arm(Some(1));
        assert_eq!((r.armed(), r.next()), (None, Some(1)));
        r.arm(Some(3));
        r.arm(None);
        assert_eq!((r.armed(), r.next()), (None, Some(1)));
        r.arm(Some(99));
        assert_eq!(r.armed(), None, "no such cue");
    }

    #[test]
    fn an_armed_cue_survives_a_reorder_by_id_and_falls_back_when_removed() {
        let mut r = runner([None; 4]);
        r.go(0);
        r.arm(Some(3));
        let mut moved = r.rundown().clone();
        let d = moved.cues.remove(3);
        moved.cues.insert(2, d);
        r.set_rundown(moved.clone());
        assert_eq!(r.next(), Some(2), "still d, at its new place");
        moved.cues.remove(2);
        r.set_rundown(moved);
        assert_eq!(
            (r.armed(), r.next()),
            (None, Some(1)),
            "d is gone: the cue after the cursor"
        );
    }

    #[test]
    fn a_timer_fires_the_armed_cue() {
        let mut r = runner([Some(1000), None, None, None]);
        r.go(0);
        r.arm(Some(2));
        assert_eq!(r.time_to_next(400), Some(600));
        let f = r.tick(1000);
        assert_eq!(f.iter().map(|f| f.cue.as_str()).collect::<Vec<_>>(), ["c"]);
    }

    #[test]
    fn arming_at_the_end_makes_go_work_again_and_back_clears_it() {
        let mut r = runner([None; 4]);
        r.jump("d", 0).unwrap();
        assert_eq!(r.next(), None);
        r.arm(Some(0));
        assert_eq!(r.next(), Some(0));
        assert_eq!(
            r.back(1).unwrap().cue,
            "c",
            "the cue before the one that fired last"
        );
        assert_eq!((r.armed(), r.next()), (None, Some(3)));
        r.arm(Some(0));
        assert_eq!(r.go(2).unwrap().cue, "a");
    }

    #[test]
    fn a_timer_set_again_counts_from_then() {
        let mut r = runner([Some(1000), None, None, None]);
        r.go(0);
        r.restart_timer(60_000);
        assert!(r.tick(60_999).is_empty());
        assert_eq!(r.tick(61_000).len(), 1);
    }

    #[test]
    fn rundown_json_round_trips() {
        let r = Rundown {
            cues: vec![cue("a", Some(5))],
        };
        let j = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Rundown>(&j).unwrap(), r);
    }
}
