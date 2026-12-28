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

/// What happened to a bug mark (see `crate::bug`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BugOp {
    /// The mark was added or its settings changed (it says whether it is up).
    Set {
        def: crate::bug::Mark,
    },
    Enable,
    Disable,
    Clear,
}

/// The bug changed, on the program clock. A re-render draws the marks as they were, on the
/// outputs each mark says (a mark not on the recording output is not drawn into a re-render).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BugEvent {
    pub at: Micros,
    pub mark: Id,
    #[serde(flatten)]
    pub op: BugOp,
}

impl BugEvent {
    pub fn describe(&self) -> String {
        let what = match &self.op {
            BugOp::Set { def } => format!("SET {}", if def.enabled { "UP" } else { "DOWN" }),
            BugOp::Enable => "UP".to_string(),
            BugOp::Disable => "DOWN".to_string(),
            BugOp::Clear => "CLEARED".to_string(),
        };
        format!("BUG {} {what}", self.mark)
    }
}

/// What happened to an overlay (see `crate::overlay`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OverlayOp {
    /// Added, or its settings and fields changed.
    Set {
        def: crate::overlay::Overlay,
    },
    Show,
    Hide,
    Clear,
}

/// An overlay was set, shown, hidden or cleared, on the program clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OverlayEvent {
    pub at: Micros,
    pub overlay: Id,
    #[serde(flatten)]
    pub op: OverlayOp,
}

impl OverlayEvent {
    pub fn describe(&self) -> String {
        let what = match &self.op {
            OverlayOp::Set { .. } => "SET",
            OverlayOp::Show => "UP",
            OverlayOp::Hide => "DOWN",
            OverlayOp::Clear => "CLEARED",
        };
        format!("OVERLAY {} {what}", self.overlay)
    }
}

/// What happened to a media clip (a video file with its sound) on the program.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MediaOp {
    /// Playing from `position_us` of the clip (from here on, the clip advances with the show).
    Play {
        position_us: Micros,
    },
    Pause {
        position_us: Micros,
    },
    Stop,
    /// Jumped to `position_us`, in whatever state it was.
    Seek {
        position_us: Micros,
    },
    Volume {
        volume: f32,
    },
    /// Reached its end at `position_us` (the end of its range).
    Ended {
        position_us: Micros,
    },
}

/// A media clip started, paused, jumped, changed volume or ended, on the program clock. A
/// re-render replays the clip's picture and sound from these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaEvent {
    pub at: Micros,
    pub clip: Id,
    #[serde(flatten)]
    pub op: MediaOp,
}

impl MediaEvent {
    /// A line for exports ("CLIP bumper PLAY FROM 0 us").
    pub fn describe(&self) -> String {
        let what = match &self.op {
            MediaOp::Play { position_us } => format!("PLAY FROM {position_us} us"),
            MediaOp::Pause { position_us } => format!("PAUSE AT {position_us} us"),
            MediaOp::Stop => "STOP".to_string(),
            MediaOp::Seek { position_us } => format!("SEEK TO {position_us} us"),
            MediaOp::Volume { volume } => format!("VOLUME {volume:.2}"),
            MediaOp::Ended { position_us } => format!("ENDED AT {position_us} us"),
        };
        format!("CLIP {} {what}", self.clip)
    }
}

/// A stretch of the recorded material, `from_us` up to (not including) `to_us`, on the
/// recording clock (the one the ISO files use, before any ripple delete).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRange {
    pub from_us: Micros,
    pub to_us: Micros,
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
    /// Media clips started, paused, seeked, changed and ended (older files have none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media_events: Vec<MediaEvent>,
    /// Overlays set, shown, hidden and cleared (older files have none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlay_events: Vec<OverlayEvent>,
    /// The bug marks set, shown, hidden and cleared (older files have none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bug_events: Vec<BugEvent>,
    /// Stretches of the recording taken out of the program by ripple deletes, on the recording
    /// clock, sorted, apart and not touching. Every time in the other lists is program time
    /// (after these were taken out). Empty for a list nothing was deleted from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<SourceRange>,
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
            media_events: Vec::new(),
            bug_events: Vec::new(),
            overlay_events: Vec::new(),
            removed: Vec::new(),
        }
    }

    /// The stretches of the recording the program is made from, in order, on the recording
    /// clock: everything from 0 to `source_end` except the ripple-deleted stretches.
    pub fn kept_ranges(&self, source_end: Micros) -> Vec<SourceRange> {
        let mut out = Vec::new();
        let mut at = 0;
        for r in &self.removed {
            let from = r.from_us.min(source_end);
            if from > at {
                out.push(SourceRange {
                    from_us: at,
                    to_us: from,
                });
            }
            at = at.max(r.to_us);
        }
        if source_end > at {
            out.push(SourceRange {
                from_us: at,
                to_us: source_end,
            });
        }
        out
    }

    /// Where program time `p` falls on the recording clock. At the join of two kept stretches
    /// `later` picks the start of the second, otherwise the end of the first.
    fn source_time(&self, p: Micros, source_end: Micros, later: bool) -> Micros {
        let mut acc = 0;
        for r in self.kept_ranges(source_end) {
            let len = r.to_us - r.from_us;
            if p < acc + len || (!later && p == acc + len) {
                return r.from_us + (p - acc);
            }
            acc += len;
        }
        source_end
    }

    /// Take program time `from` up to `to` out and close the gap: cuts, layout changes and
    /// speaking changes after it move earlier by its length; those inside it are dropped, except
    /// that the state in force where it ends (the shot, each scene's layout, who speaks) carries
    /// on from `from`. `end` is the program length before the delete, `source_end` the length of
    /// the recording. The caller has checked `0 <= from < to <= end` on frames; titles are the
    /// caller's (see the editor). The deleted stretch is added to [`EditList::removed`].
    pub fn ripple_delete(&mut self, from: Micros, to: Micros, end: Micros, source_end: Micros) {
        let d = to - from;
        let sf = self.source_time(from, source_end, false);
        let st = self.source_time(to, source_end, true);
        // cuts
        let mut kept: Vec<EditEvent> = Vec::new();
        let mut carry: Option<EditEvent> = None;
        let mut after: Vec<EditEvent> = Vec::new();
        for e in std::mem::take(&mut self.events) {
            if e.at < from {
                kept.push(e);
            } else if e.at <= to {
                carry = Some(e); // the last one up to `to` is the shot in force there
            } else {
                after.push(e);
            }
        }
        // an event at `from` that is not the shot in force at `to` has no length left
        if to < end {
            if let Some(mut c) = carry {
                c.at = from;
                kept.push(c);
            }
        }
        for mut e in after {
            e.at -= d;
            kept.push(e);
        }
        self.events = kept;
        // layout changes: the last per scene up to `to` carries on from `from`
        let mut keep_l: Vec<LayoutEvent> = Vec::new();
        let mut carry_l: Vec<LayoutEvent> = Vec::new();
        let mut after_l: Vec<LayoutEvent> = Vec::new();
        for e in std::mem::take(&mut self.layout_events) {
            if e.at <= from {
                keep_l.push(e);
            } else if e.at <= to {
                carry_l.retain(|c| c.scene != e.scene);
                carry_l.push(e);
            } else {
                after_l.push(e);
            }
        }
        if to < end {
            for mut c in carry_l {
                keep_l.retain(|k| !(k.scene == c.scene && k.at == from));
                c.at = from;
                keep_l.push(c);
            }
        }
        for mut e in after_l {
            e.at -= d;
            keep_l.push(e);
        }
        keep_l.sort_by_key(|e| e.at); // stable: equal times keep their order
        self.layout_events = keep_l;
        // speaking changes: the last per slot up to `to` carries on from `from`
        let mut keep_s: Vec<SpeakingEvent> = Vec::new();
        let mut carry_s: Vec<SpeakingEvent> = Vec::new();
        let mut after_s: Vec<SpeakingEvent> = Vec::new();
        for e in std::mem::take(&mut self.speaking_events) {
            if e.at <= from {
                keep_s.push(e);
            } else if e.at <= to {
                carry_s.retain(|c| c.slot != e.slot);
                carry_s.push(e);
            } else {
                after_s.push(e);
            }
        }
        if to < end {
            for mut c in carry_s {
                keep_s.retain(|k| !(k.slot == c.slot && k.at == from));
                c.at = from;
                keep_s.push(c);
            }
        }
        for mut e in after_s {
            e.at -= d;
            keep_s.push(e);
        }
        keep_s.sort_by_key(|e| e.at);
        self.speaking_events = keep_s;
        // media clips: what each was doing where the range ends carries on from `from`, with the
        // position it had there
        let mut clips: Vec<Id> = Vec::new();
        for e in &self.media_events {
            if !clips.contains(&e.clip) {
                clips.push(e.clip.clone());
            }
        }
        let mut media: Vec<MediaEvent> = Vec::new();
        for clip in &clips {
            for e in self.media_events.iter().filter(|e| &e.clip == clip) {
                if e.at <= from {
                    media.push(e.clone());
                } else if e.at > to {
                    media.push(MediaEvent {
                        at: e.at - d,
                        ..e.clone()
                    });
                }
            }
            if to < end
                && self
                    .media_events
                    .iter()
                    .any(|e| &e.clip == clip && e.at > from && e.at <= to)
            {
                if let Some((state, pos, vol)) = self.media_at(clip, to) {
                    let op = match state {
                        "playing" => MediaOp::Play { position_us: pos },
                        "paused" => MediaOp::Pause { position_us: pos },
                        "ended" => MediaOp::Ended { position_us: pos },
                        _ => MediaOp::Stop,
                    };
                    media.push(MediaEvent {
                        at: from,
                        clip: clip.clone(),
                        op,
                    });
                    if let Some(volume) = vol {
                        media.push(MediaEvent {
                            at: from,
                            clip: clip.clone(),
                            op: MediaOp::Volume { volume },
                        });
                    }
                }
            }
        }
        media.sort_by_key(|e| e.at);
        self.media_events = media;
        // bug marks: how they stood where the range ends carries on from `from`
        if !self.bug_events.is_empty() {
            let state = self.bug_at(to);
            let mut ids: Vec<Id> = Vec::new();
            for e in &self.bug_events {
                if !ids.contains(&e.mark) {
                    ids.push(e.mark.clone());
                }
            }
            let mut bugs: Vec<BugEvent> = Vec::new();
            for e in std::mem::take(&mut self.bug_events) {
                if e.at <= from {
                    bugs.push(e);
                } else if e.at > to {
                    bugs.push(BugEvent { at: e.at - d, ..e });
                }
            }
            if to < end {
                for id in &ids {
                    let op = match state.iter().find(|m| &m.id == id) {
                        Some(m) => BugOp::Set { def: m.clone() },
                        None => BugOp::Clear,
                    };
                    bugs.push(BugEvent {
                        at: from,
                        mark: id.clone(),
                        op,
                    });
                }
            }
            bugs.sort_by_key(|e| e.at);
            self.bug_events = bugs;
        }
        // overlays: how they stood where the range ends carries on from `from`
        if !self.overlay_events.is_empty() {
            let state = self.overlay_at(to);
            let mut ids: Vec<Id> = Vec::new();
            for e in &self.overlay_events {
                if !ids.contains(&e.overlay) {
                    ids.push(e.overlay.clone());
                }
            }
            let mut ov: Vec<OverlayEvent> = Vec::new();
            for e in std::mem::take(&mut self.overlay_events) {
                if e.at <= from {
                    ov.push(e);
                } else if e.at > to {
                    ov.push(OverlayEvent { at: e.at - d, ..e });
                }
            }
            if to < end {
                for id in &ids {
                    match state.iter().find(|(o, _)| &o.id == id) {
                        Some((def, on)) => {
                            ov.push(OverlayEvent {
                                at: from,
                                overlay: id.clone(),
                                op: OverlayOp::Set { def: def.clone() },
                            });
                            ov.push(OverlayEvent {
                                at: from,
                                overlay: id.clone(),
                                op: if *on {
                                    OverlayOp::Show
                                } else {
                                    OverlayOp::Hide
                                },
                            });
                        }
                        None => ov.push(OverlayEvent {
                            at: from,
                            overlay: id.clone(),
                            op: OverlayOp::Clear,
                        }),
                    }
                }
            }
            ov.sort_by_key(|e| e.at);
            self.overlay_events = ov;
        }
        // the recording clock
        self.removed.push(SourceRange {
            from_us: sf,
            to_us: st,
        });
        self.removed.sort_by_key(|r| r.from_us);
        let mut merged: Vec<SourceRange> = Vec::new();
        for r in std::mem::take(&mut self.removed) {
            match merged.last_mut() {
                Some(l) if r.from_us <= l.to_us => l.to_us = l.to_us.max(r.to_us),
                _ => merged.push(r),
            }
        }
        self.removed = merged;
    }

    pub fn record_overlay(&mut self, ev: OverlayEvent) {
        self.overlay_events.push(ev);
    }

    /// The overlays as they were at `t`, each with its settings and whether it was on air.
    pub fn overlay_at(&self, t: Micros) -> Vec<(crate::overlay::Overlay, bool)> {
        let mut state: Vec<(crate::overlay::Overlay, bool)> = Vec::new();
        for e in self.overlay_events.iter().filter(|e| e.at <= t) {
            match &e.op {
                OverlayOp::Set { def } => match state.iter_mut().find(|(o, _)| o.id == e.overlay) {
                    Some(slot) => slot.0 = def.clone(),
                    None => state.push((def.clone(), false)),
                },
                OverlayOp::Show => {
                    if let Some(slot) = state.iter_mut().find(|(o, _)| o.id == e.overlay) {
                        slot.1 = true;
                    }
                }
                OverlayOp::Hide => {
                    if let Some(slot) = state.iter_mut().find(|(o, _)| o.id == e.overlay) {
                        slot.1 = false;
                    }
                }
                OverlayOp::Clear => state.retain(|(o, _)| o.id != e.overlay),
            }
        }
        state
    }

    /// The overlays to draw in a re-render at program time `t`, bottom first (in the order they
    /// went up): only those on the recording output, each in the animation phase it was in at `t`
    /// (a countdown counts from its last show; holds and zero-hides take it down by themselves, as
    /// they did live). Gone once its out animation has ended.
    pub fn overlay_draws_at(
        &self,
        t: Micros,
        safe: crate::bug::SafeArea,
    ) -> Vec<crate::overlay::OverlayDraw> {
        self.overlay_draws_at_stage(t, safe, self.stage_at(t))
    }

    /// The stage on air at `t` by this edit list, and how far a transition into it has got (the
    /// same rule the live program uses, see `crate::overlay::StageView`).
    pub fn stage_at(&self, t: Micros) -> crate::overlay::StageView<'_> {
        let Some(i) = self.events.iter().rposition(|e| e.at <= t) else {
            return crate::overlay::StageView::settled(None);
        };
        let ev = &self.events[i];
        let elapsed = t - ev.at;
        let dur = ev.transition.duration_us();
        if i > 0 && dur > 0 && elapsed < dur {
            return crate::overlay::StageView {
                from: Some(self.events[i - 1].scene.as_str()),
                to: Some(ev.scene.as_str()),
                progress: elapsed as f32 / dur as f32,
            };
        }
        crate::overlay::StageView::settled(Some(ev.scene.as_str()))
    }

    /// [`EditList::overlay_draws_at`] with the stage view given: an overlay that belongs to a
    /// stage is drawn only while that stage is (or is going to or from) the program.
    pub fn overlay_draws_at_stage(
        &self,
        t: Micros,
        safe: crate::bug::SafeArea,
        view: crate::overlay::StageView<'_>,
    ) -> Vec<crate::overlay::OverlayDraw> {
        use crate::overlay::{Overlay, OverlayRt};
        let mut live: Vec<(Overlay, Option<OverlayRt>)> = Vec::new();
        for e in self.overlay_events.iter().filter(|e| e.at <= t) {
            match &e.op {
                OverlayOp::Set { def } => match live.iter_mut().find(|(o, _)| o.id == e.overlay) {
                    Some(slot) => slot.0 = def.clone(),
                    None => live.push((def.clone(), None)),
                },
                OverlayOp::Show => {
                    if let Some(slot) = live.iter_mut().find(|(o, _)| o.id == e.overlay) {
                        slot.1 = Some(OverlayRt {
                            shown_at: e.at,
                            hiding_at: None,
                        });
                    }
                }
                OverlayOp::Hide => {
                    if let Some(slot) = live.iter_mut().find(|(o, _)| o.id == e.overlay) {
                        if let Some(rt) = slot.1.as_mut() {
                            if rt.hiding_at.is_none() {
                                rt.hiding_at = Some(e.at);
                            }
                        }
                    }
                }
                OverlayOp::Clear => live.retain(|(o, _)| o.id != e.overlay),
            }
        }
        let mut out: Vec<(Micros, crate::overlay::OverlayDraw)> = Vec::new();
        for (o, rt) in live {
            let Some(mut rt) = rt else { continue };
            if !o.outputs.recording {
                continue;
            }
            if rt.hiding_at.is_none() {
                if let Some(at) = rt.auto_hide_at(&o, None).filter(|a| *a <= t) {
                    rt.hiding_at = Some(at);
                }
            }
            let share = view.weight(o.scene.as_deref());
            if share <= 0.0 {
                continue;
            }
            if let Some(mut d) = rt.draw(&o, t, None, safe) {
                d.alpha *= share;
                out.push((rt.shown_at, d));
            }
        }
        out.sort_by_key(|(at, _)| *at);
        out.into_iter().map(|(_, d)| d).collect()
    }

    pub fn record_bug(&mut self, ev: BugEvent) {
        self.bug_events.push(ev);
    }

    /// The marks as they were at `t`: each with its settings and whether it was up.
    pub fn bug_at(&self, t: Micros) -> Vec<crate::bug::Mark> {
        let mut marks: Vec<crate::bug::Mark> = Vec::new();
        for e in self.bug_events.iter().filter(|e| e.at <= t) {
            match &e.op {
                BugOp::Set { def } => {
                    marks.retain(|m| m.id != e.mark);
                    marks.push(def.clone());
                }
                BugOp::Enable | BugOp::Disable => {
                    if let Some(m) = marks.iter_mut().find(|m| m.id == e.mark) {
                        m.enabled = e.op == BugOp::Enable;
                    }
                }
                BugOp::Clear => marks.retain(|m| m.id != e.mark),
            }
        }
        marks
    }

    pub fn record_media(&mut self, ev: MediaEvent) {
        self.media_events.push(ev);
    }

    /// Where `clip` is at `t`: `(state, position_us, volume)` with state `playing`, `paused`,
    /// `idle` or `ended`, the position it would show (not wrapped for a looping clip). `None`
    /// when nothing happened to the clip up to `t`.
    pub fn media_at(&self, clip: &str, t: Micros) -> Option<(&'static str, Micros, Option<f32>)> {
        let mut st: Option<(&'static str, Micros, Micros)> = None; // state, base position, base time
        let mut vol = None;
        for e in self
            .media_events
            .iter()
            .filter(|e| e.clip == clip && e.at <= t)
        {
            match &e.op {
                MediaOp::Play { position_us } => st = Some(("playing", *position_us, e.at)),
                MediaOp::Pause { position_us } => st = Some(("paused", *position_us, e.at)),
                MediaOp::Stop => st = Some(("idle", 0, e.at)),
                MediaOp::Ended { position_us } => st = Some(("ended", *position_us, e.at)),
                MediaOp::Seek { position_us } => {
                    let state = st.map_or("paused", |s| s.0);
                    st = Some((
                        if state == "idle" || state == "ended" {
                            "paused"
                        } else {
                            state
                        },
                        *position_us,
                        e.at,
                    ));
                }
                MediaOp::Volume { volume } => vol = Some(*volume),
            }
        }
        st.map(|(state, pos, at)| {
            let p = if state == "playing" {
                pos + (t - at)
            } else {
                pos
            };
            (state, p, vol)
        })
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
        "speaker",
        "cam2",
        Transition::Fade {
            duration_us: secs(1),
        },
        Origin::Auto,
    ))
    .unwrap();
    l.record(ev(secs(9), "group", "cam3", Transition::Cut, Origin::Cue))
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
        "speaker",
        "pip-br",
        500_000,
        Easing::EaseInOut,
        Origin::Cue,
    ))
    .unwrap();
    l.record_layout(ev(
        secs(10),
        "group",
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
            scene: "group".into(),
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
            scene: "speaker".into(),
            layout: "x".into(),
            duration_us: 0,
            easing: crate::layout::Easing::Linear,
            origin: Origin::Manual,
        };
        assert_eq!(l.record_layout(late), Err(EditError::OutOfOrder(secs(5))));
        let same = LayoutEvent {
            at: secs(10),
            scene: "group".into(),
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
