//! The edit list: every switch of the program with its time, kept so a mix can be changed after
//! the fact. Times are on the same clock as the ISO recordings, which all start at zero.

use serde::{Deserialize, Serialize};

use crate::scene::Id;
use crate::time::{Fps, Micros};
use crate::transition::Transition;

pub const EDIT_LIST_VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Manual,
    Auto,
    Cue,
    Voice,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditEvent {
    pub at: Micros,
    pub scene: Id,
    /// The recorded source the scene is credited to (see `Scene::primary_source`).
    pub source: Option<Id>,
    #[serde(default = "cut")]
    pub transition: Transition,
    pub origin: Origin,
}

fn cut() -> Transition {
    Transition::Cut
}

/// A layout change inside a scene: from `at` the scene shows `layout`, arriving with the given
/// motion. It does not switch the scene, so it is kept apart from [`EditEvent`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutEvent {
    pub at: Micros,
    pub scene: Id,
    pub layout: Id,
    pub duration_us: Micros,
    #[serde(default)]
    pub easing: crate::layout::Easing,
    pub origin: Origin,
}

/// A tile's person started or stopped speaking (for the speaking highlight in a re-render).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakingEvent {
    pub at: Micros,
    pub slot: Id,
    pub speaking: bool,
}

/// A title went on air (`shown`, with the values that filled it) or came off. A re-render draws
/// the titles that were up at each moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleEvent {
    pub at: Micros,
    pub template: Id,
    #[serde(default)]
    pub values: std::collections::BTreeMap<String, String>,
    pub shown: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditList {
    pub version: u32,
    pub fps: Fps,
    pub events: Vec<EditEvent>,
    /// Layout changes (version 2). Version 1 files have none.
    #[serde(default)]
    pub layout_events: Vec<LayoutEvent>,
    /// Who was speaking when, by layout slot (version 2).
    #[serde(default)]
    pub speaking_events: Vec<SpeakingEvent>,
    /// Titles shown and hidden (older version 2 files have none).
    #[serde(default)]
    pub title_events: Vec<TitleEvent>,
}

/// A stretch of program between two switches.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub scene: Id,
    pub source: Option<Id>,
    pub start: Micros,
    pub end: Micros,
    pub transition_in: Transition,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("a switch at {0} µs is earlier than the one before it")]
    OutOfOrder(Micros),
    #[error("this edit list is version {0}, newer than this app understands")]
    TooNew(u32),
    #[error("not a valid edit list: {0}")]
    Invalid(String),
}

impl EditList {
    pub fn new(fps: Fps) -> Self {
        EditList {
            version: EDIT_LIST_VERSION,
            fps,
            events: Vec::new(),
            layout_events: Vec::new(),
            speaking_events: Vec::new(),
            title_events: Vec::new(),
        }
    }

    /// Note a title going up or coming down.
    pub fn record_title(&mut self, ev: TitleEvent) {
        self.title_events.push(ev);
    }

    /// The titles up at `t`, in the order they went up, with their values. A title shown again
    /// replaces its earlier showing; hiding with an empty template name takes every title down.
    pub fn titles_at(&self, t: Micros) -> Vec<(&Id, &std::collections::BTreeMap<String, String>)> {
        let mut up: Vec<(&Id, &std::collections::BTreeMap<String, String>)> = Vec::new();
        for ev in self.title_events.iter().filter(|e| e.at <= t) {
            if ev.template.is_empty() {
                up.clear();
                continue;
            }
            up.retain(|(id, _)| **id != ev.template);
            if ev.shown {
                up.push((&ev.template, &ev.values));
            }
        }
        up
    }

    /// Add a switch. Returns `Ok(false)` when it changes nothing (same scene as now); a switch at
    /// exactly the same time as the last replaces it.
    pub fn record(&mut self, ev: EditEvent) -> Result<bool, EditError> {
        if let Some(last) = self.events.last() {
            if ev.at < last.at {
                return Err(EditError::OutOfOrder(ev.at));
            }
            if ev.at == last.at {
                self.events.pop();
            } else if last.scene == ev.scene {
                return Ok(false);
            }
        }
        if self.events.last().is_some_and(|l| l.scene == ev.scene) {
            return Ok(false);
        }
        self.events.push(ev);
        Ok(true)
    }

    /// Add a layout change. Out-of-order times are refused; one at the same time as the last for
    /// the same scene replaces it.
    pub fn record_layout(&mut self, ev: LayoutEvent) -> Result<(), EditError> {
        if let Some(last) = self.layout_events.last() {
            if ev.at < last.at {
                return Err(EditError::OutOfOrder(ev.at));
            }
            if ev.at == last.at && ev.scene == last.scene {
                self.layout_events.pop();
            }
        }
        self.layout_events.push(ev);
        Ok(())
    }

    /// Note that a slot's speaker started or stopped. Repeats and out-of-order reports are ignored.
    pub fn record_speaking(&mut self, ev: SpeakingEvent) {
        if self.speaking_events.last().is_some_and(|l| ev.at < l.at) {
            return;
        }
        let now_on = self
            .speaking_events
            .iter()
            .rev()
            .find(|x| x.slot == ev.slot)
            .is_some_and(|x| x.speaking);
        if now_on != ev.speaking {
            self.speaking_events.push(ev);
        }
    }

    /// The slots speaking at `t`.
    pub fn speaking_at(&self, t: Micros) -> Vec<&Id> {
        let mut out: Vec<&Id> = vec![];
        for e in self.speaking_events.iter().filter(|e| e.at <= t) {
            out.retain(|s| **s != e.slot);
            if e.speaking {
                out.push(&e.slot);
            }
        }
        out
    }

    /// The shots, each running until the next switch; the last one until `end`.
    pub fn segments(&self, end: Micros) -> Vec<Segment> {
        let mut out = Vec::new();
        for (i, e) in self.events.iter().enumerate() {
            let stop = self.events.get(i + 1).map_or(end, |n| n.at);
            if stop <= e.at {
                continue;
            }
            out.push(Segment {
                scene: e.scene.clone(),
                source: e.source.clone(),
                start: e.at,
                end: stop,
                transition_in: e.transition.clone(),
                origin: e.origin,
            });
        }
        out
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("an edit list is always serialisable")
    }

    pub fn from_json(s: &str) -> Result<Self, EditError> {
        let l: EditList = serde_json::from_str(s).map_err(|e| EditError::Invalid(e.to_string()))?;
        if l.version > EDIT_LIST_VERSION {
            return Err(EditError::TooNew(l.version));
        }
        if let Some(w) = l.events.windows(2).find(|w| w[1].at < w[0].at) {
            return Err(EditError::OutOfOrder(w[1].at));
        }
        if let Some(w) = l.layout_events.windows(2).find(|w| w[1].at < w[0].at) {
            return Err(EditError::OutOfOrder(w[1].at));
        }
        Ok(l)
    }
}

#[cfg(test)]
pub(crate) fn sample() -> EditList {
    use crate::time::secs;
    let mut l = EditList::new(Fps::F25);
    let ev = |at, scene: &str, source: &str, t, o| EditEvent {
        at,
        scene: scene.into(),
        source: Some(source.into()),
        transition: t,
        origin: o,
    };
    l.record(ev(0, "wide", "cam1", Transition::Cut, Origin::Manual))
        .unwrap();
    l.record(ev(
        secs(4),
        "pastor",
        "cam2",
        Transition::Fade {
            duration_us: secs(1),
        },
        Origin::Auto,
    ))
    .unwrap();
    l.record(ev(secs(9), "choir", "cam3", Transition::Cut, Origin::Cue))
        .unwrap();
    l.record(ev(
        secs(12),
        "slides",
        "screen",
        Transition::Wipe {
            duration_us: 600_000,
            direction: crate::transition::Direction::Left,
            softness: 0.1,
        },
        Origin::Cue,
    ))
    .unwrap();
    l
}

#[cfg(test)]
pub(crate) fn sample_with_layouts() -> EditList {
    use crate::layout::Easing;
    use crate::time::secs;
    let mut l = sample();
    let ev = |at, scene: &str, layout: &str, d, easing, o| LayoutEvent {
        at,
        scene: scene.into(),
        layout: layout.into(),
        duration_us: d,
        easing,
        origin: o,
    };
    l.record_layout(ev(
        secs(6),
        "pastor",
        "pip-br",
        500_000,
        Easing::EaseInOut,
        Origin::Cue,
    ))
    .unwrap();
    l.record_layout(ev(
        secs(10),
        "choir",
        "gallery-4",
        0,
        Easing::Linear,
        Origin::Manual,
    ))
    .unwrap();
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::secs;

    #[test]
    fn segments_run_to_the_next_switch_and_the_end() {
        let s = sample().segments(secs(20));
        assert_eq!(
            s.iter().map(|s| (s.start, s.end)).collect::<Vec<_>>(),
            [
                (0, secs(4)),
                (secs(4), secs(9)),
                (secs(9), secs(12)),
                (secs(12), secs(20))
            ]
        );
    }

    #[test]
    fn out_of_order_is_refused_and_same_time_replaces() {
        let mut l = sample();
        let mk = |at, scene: &str| EditEvent {
            at,
            scene: scene.into(),
            source: None,
            transition: Transition::Cut,
            origin: Origin::Manual,
        };
        assert_eq!(
            l.record(mk(secs(5), "x")),
            Err(EditError::OutOfOrder(secs(5)))
        );
        assert_eq!(l.record(mk(secs(12), "other")), Ok(true));
        assert_eq!(l.events.last().unwrap().scene, "other");
        assert_eq!(l.events.len(), 4);
    }

    #[test]
    fn switching_to_what_is_already_on_is_ignored() {
        let mut l = sample();
        let n = l.events.len();
        let ev = EditEvent {
            at: secs(13),
            scene: "slides".into(),
            source: None,
            transition: Transition::Cut,
            origin: Origin::Manual,
        };
        assert_eq!(l.record(ev), Ok(false));
        assert_eq!(l.events.len(), n);
    }

    #[test]
    fn replacing_at_the_same_time_with_the_previous_scene_collapses() {
        let mut l = sample();
        let ev = EditEvent {
            at: secs(12),
            scene: "choir".into(),
            source: None,
            transition: Transition::Cut,
            origin: Origin::Manual,
        };
        assert_eq!(l.record(ev), Ok(false));
        assert_eq!(l.events.len(), 3);
    }

    #[test]
    fn json_round_trip_and_version_guard() {
        let l = sample();
        assert_eq!(EditList::from_json(&l.to_json()).unwrap(), l);
        let newer = l.to_json().replace("\"version\": 2", "\"version\": 99");
        assert_eq!(EditList::from_json(&newer), Err(EditError::TooNew(99)));
        // a version 1 file (no layout events) still loads
        let v1 = l
            .to_json()
            .replace("\"version\": 2", "\"version\": 1")
            .replace("\"layout_events\": [],", "");
        assert_eq!(EditList::from_json(&v1).unwrap().layout_events, vec![]);
        assert!(matches!(
            EditList::from_json("{"),
            Err(EditError::Invalid(_))
        ));
    }

    #[test]
    fn layout_events_keep_order_replace_at_the_same_time_and_round_trip() {
        let mut l = sample_with_layouts();
        assert_eq!(EditList::from_json(&l.to_json()).unwrap(), l);
        let late = LayoutEvent {
            at: secs(5),
            scene: "pastor".into(),
            layout: "x".into(),
            duration_us: 0,
            easing: crate::layout::Easing::Linear,
            origin: Origin::Manual,
        };
        assert_eq!(l.record_layout(late), Err(EditError::OutOfOrder(secs(5))));
        let same = LayoutEvent {
            at: secs(10),
            scene: "choir".into(),
            layout: "side-by-side".into(),
            duration_us: 0,
            easing: crate::layout::Easing::Linear,
            origin: Origin::Manual,
        };
        l.record_layout(same).unwrap();
        assert_eq!(l.layout_events.len(), 2);
        assert_eq!(l.layout_events[1].layout, "side-by-side");
        // a layout change is not a scene switch: segments are unchanged
        assert_eq!(
            l.segments(secs(20)).len(),
            sample().segments(secs(20)).len()
        );
    }

    #[test]
    fn unsorted_files_are_rejected() {
        let mut l = sample();
        l.events.swap(1, 2);
        assert!(matches!(
            EditList::from_json(&l.to_json()),
            Err(EditError::OutOfOrder(_))
        ));
    }
}
