//! Editing a finished recording's edit list: move, trim, add and delete cuts, add, move and
//! delete title spans, with undo and redo. The list stays valid after every edit (strictly
//! increasing cuts on whole frames, no two neighbours on the same scene, nothing past the end),
//! so the exports and the re-render can be run after any step. [`EditSession`] is also a
//! [`Surface`], so a UI edits through the same press shape as everything else.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::edit::{EditEvent, EditList, Origin, TitleEvent};
use crate::project::Project;
use crate::scene::Id;
use crate::time::Micros;
use crate::transition::Transition;
use crate::ui::{Control, PressError, StateView, Surface};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditorError {
    #[error("there is no cut {0}")]
    NoCut(usize),
    #[error("there is no title {0}")]
    NoTitle(usize),
    #[error("the time {0} us is not inside the allowed range {1} to {2} us")]
    OutOfRange(Micros, Micros, Micros),
    #[error("the last cut cannot be deleted")]
    LastCut,
    #[error("there is no scene '{0}'")]
    UnknownScene(String),
    #[error("scene '{0}' is already on there")]
    SameScene(String),
    #[error("title '{0}' already has a span overlapping that time")]
    TitleOverlap(String),
    #[error("a span must end after it starts")]
    EmptySpan,
    #[error("that would delete the whole program")]
    WholeProgram,
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("nothing to redo")]
    NothingToRedo,
}

/// A title shown from `start` to `end`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleSpan {
    pub template: Id,
    pub values: BTreeMap<String, String>,
    pub start: Micros,
    pub end: Micros,
}

#[derive(Clone)]
struct Snapshot {
    list: EditList,
    end: Micros,
    max_end: Micros,
}

pub struct EditSession {
    list: EditList,
    end: Micros,
    /// The recorded length: the end can be trimmed back but not stretched past the material.
    max_end: Micros,
    /// The length of the recording on the recording clock (program length plus what ripple
    /// deletes took out). Never changes.
    source_end: Micros,
    sources: BTreeMap<Id, Option<Id>>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

impl EditSession {
    /// `end` is where the recording stopped. Scenes are read from the project, so an added cut
    /// can only name a scene that exists and credits the right source.
    pub fn new(list: EditList, end: Micros, project: &Project) -> Self {
        let sources = project
            .scenes
            .iter()
            .map(|s| (s.id.clone(), s.primary_source().cloned()))
            .collect();
        let removed = list
            .removed
            .iter()
            .map(|r| r.to_us - r.from_us)
            .sum::<Micros>();
        EditSession {
            list,
            end,
            max_end: end,
            source_end: end + removed,
            sources,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn list(&self) -> &EditList {
        &self.list
    }

    pub fn end(&self) -> Micros {
        self.end
    }

    fn snap(&self, t: Micros) -> Micros {
        self.list.fps.snap(t)
    }

    fn frame(&self) -> Micros {
        self.list.fps.time_of(1).max(1)
    }

    /// Run an edit; when it fails the list is exactly as it was and nothing is added to undo.
    fn edit(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<(), EditorError>,
    ) -> Result<(), EditorError> {
        let before = Snapshot {
            list: self.list.clone(),
            end: self.end,
            max_end: self.max_end,
        };
        match f(self) {
            Ok(()) => {
                self.undo.push(before);
                self.redo.clear();
                Ok(())
            }
            Err(e) => {
                self.list = before.list;
                self.end = before.end;
                self.max_end = before.max_end;
                Err(e)
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> Result<(), EditorError> {
        let prev = self.undo.pop().ok_or(EditorError::NothingToUndo)?;
        self.redo.push(Snapshot {
            list: std::mem::replace(&mut self.list, prev.list),
            end: std::mem::replace(&mut self.end, prev.end),
            max_end: std::mem::replace(&mut self.max_end, prev.max_end),
        });
        Ok(())
    }

    pub fn redo(&mut self) -> Result<(), EditorError> {
        let next = self.redo.pop().ok_or(EditorError::NothingToRedo)?;
        self.undo.push(Snapshot {
            list: std::mem::replace(&mut self.list, next.list),
            end: std::mem::replace(&mut self.end, next.end),
            max_end: std::mem::replace(&mut self.max_end, next.max_end),
        });
        Ok(())
    }

    // ----- cuts -----

    /// Move cut `index` (the start of shot `index`; cut 0 is the start of the program) to `at`.
    /// The time snaps to a frame and must leave every shot at least one frame long.
    pub fn move_cut(&mut self, index: usize, at: Micros) -> Result<(), EditorError> {
        self.edit(|s| s.move_cut_inner(index, at))
    }

    fn move_cut_inner(&mut self, index: usize, at: Micros) -> Result<(), EditorError> {
        if index >= self.list.events.len() {
            return Err(EditorError::NoCut(index));
        }
        let at = self.snap(at);
        let lo = if index == 0 {
            0
        } else {
            self.list.events[index - 1].at + self.frame()
        };
        let hi = self
            .list
            .events
            .get(index + 1)
            .map_or(self.end, |n| n.at)
            .saturating_sub(self.frame());
        if at < lo || at > hi {
            return Err(EditorError::OutOfRange(at, lo, hi));
        }
        self.list.events[index].at = at;
        Ok(())
    }

    /// Where shot `segment` starts, moved to `at` (the same as moving its cut).
    pub fn trim_in(&mut self, segment: usize, at: Micros) -> Result<(), EditorError> {
        self.move_cut(segment, at)
    }

    /// Where shot `segment` ends. For a middle shot this moves the next cut; for the last shot it
    /// moves the end of the program (back from the recorded end, never past it).
    pub fn trim_out(&mut self, segment: usize, at: Micros) -> Result<(), EditorError> {
        if segment >= self.list.events.len() {
            return Err(EditorError::NoCut(segment));
        }
        if segment + 1 < self.list.events.len() {
            return self.move_cut(segment + 1, at);
        }
        self.edit(|s| {
            let at = s.snap(at);
            let lo = s.list.events[segment].at + s.frame();
            if at < lo || at > s.max_end {
                return Err(EditorError::OutOfRange(at, lo, s.max_end));
            }
            s.end = at;
            Ok(())
        })
    }

    /// Remove cut `index`: the shot before it runs on through it (the first shot's removal makes
    /// the next one start at the program start). Neighbours on the same scene merge.
    pub fn delete_cut(&mut self, index: usize) -> Result<(), EditorError> {
        self.edit(|s| {
            if index >= s.list.events.len() {
                return Err(EditorError::NoCut(index));
            }
            if s.list.events.len() == 1 {
                return Err(EditorError::LastCut);
            }
            let removed = s.list.events.remove(index);
            if index == 0 {
                s.list.events[0].at = removed.at;
            }
            s.merge_same_scene();
            Ok(())
        })
    }

    /// Ripple delete: take program time `from_us` up to `to_us` out of the middle and close the
    /// gap. Later cuts, layout changes, speaking changes and titles move earlier by its length;
    /// the program gets that much shorter. Cuts inside the stretch go, and the shot in force at
    /// its end carries on from where it began; a title that overlaps it is shortened to what
    /// is left (one that spans it stays one span, one inside it goes). Times snap to frames. The
    /// whole program cannot be deleted. See [`EditSession::kept_ranges`].
    pub fn delete_range(&mut self, from_us: Micros, to_us: Micros) -> Result<(), EditorError> {
        self.edit(|s| {
            let (f, t) = (s.snap(from_us), s.snap(to_us));
            if f >= t || t > s.end {
                return Err(EditorError::OutOfRange(t, f, s.end));
            }
            if f == 0 && t == s.end {
                return Err(EditorError::WholeProgram);
            }
            let d = t - f;
            let mut spans = Vec::new();
            for sp in s.title_spans() {
                let (a, b) = (sp.start, sp.end);
                let shift = |x: Micros| if x >= t { x - d } else { x.min(f) };
                let (na, nb) = (shift(a), shift(b));
                if nb > na {
                    spans.push(TitleSpan {
                        start: na,
                        end: nb,
                        ..sp
                    });
                }
            }
            let (end, source_end) = (s.end, s.source_end);
            s.list.ripple_delete(f, t, end, source_end);
            s.end -= d;
            s.max_end -= d;
            s.set_spans(spans);
            s.merge_same_scene();
            Ok(())
        })
    }

    /// The stretches of the recording (on the recording clock) the program is made from, in
    /// program order: playing them one after another is the edited program, `end()` long. The
    /// re-render reads media through this.
    pub fn kept_ranges(&self) -> Vec<crate::edit::SourceRange> {
        let mut left = self.end;
        let mut out = Vec::new();
        for r in self.list.kept_ranges(self.source_end) {
            if left == 0 {
                break;
            }
            let len = (r.to_us - r.from_us).min(left);
            out.push(crate::edit::SourceRange {
                from_us: r.from_us,
                to_us: r.from_us + len,
            });
            left -= len;
        }
        out
    }

    /// Cut to `scene` at `at`, inside an existing shot.
    pub fn add_cut(
        &mut self,
        at: Micros,
        scene: &str,
        transition: Transition,
    ) -> Result<(), EditorError> {
        self.edit(|s| {
            let source = s
                .sources
                .get(scene)
                .ok_or_else(|| EditorError::UnknownScene(scene.into()))?
                .clone();
            let at = s.snap(at);
            let segs = s.list.segments(s.end);
            let seg = segs
                .iter()
                .find(|g| at >= g.start && at < g.end)
                .ok_or(EditorError::OutOfRange(at, 0, s.end))?;
            if at < seg.start + s.frame() || at + s.frame() > seg.end {
                return Err(EditorError::OutOfRange(
                    at,
                    seg.start + s.frame(),
                    seg.end.saturating_sub(s.frame()),
                ));
            }
            if seg.scene == scene {
                return Err(EditorError::SameScene(scene.into()));
            }
            let pos = s
                .list
                .events
                .iter()
                .position(|e| e.at > at)
                .unwrap_or(s.list.events.len());
            s.list.events.insert(
                pos,
                EditEvent {
                    at,
                    scene: scene.into(),
                    source,
                    transition,
                    origin: Origin::Manual,
                },
            );
            s.merge_same_scene();
            Ok(())
        })
    }

    /// Change which scene shot `index` shows (its time and transition stay). A shot changed to
    /// its neighbour's scene merges into it.
    pub fn set_shot(&mut self, index: usize, scene: &str) -> Result<(), EditorError> {
        self.edit(|s| {
            let source = s
                .sources
                .get(scene)
                .ok_or_else(|| EditorError::UnknownScene(scene.into()))?
                .clone();
            let e = s
                .list
                .events
                .get_mut(index)
                .ok_or(EditorError::NoCut(index))?;
            if e.scene == scene {
                return Err(EditorError::SameScene(scene.into()));
            }
            e.scene = scene.into();
            e.source = source;
            e.origin = Origin::Manual;
            s.merge_same_scene();
            Ok(())
        })
    }

    /// The edited list as a CMX3600 EDL.
    pub fn to_edl(&self, opts: &crate::edl::EdlOptions) -> String {
        crate::edl::to_cmx3600(&self.list, self.end, opts)
    }

    /// The edited list as FCPXML 1.9.
    pub fn to_fcpxml(&self, opts: &crate::fcpxml::FcpxmlOptions) -> String {
        crate::fcpxml::to_fcpxml(&self.list, self.end, opts)
    }

    /// Change how cut `index` arrives (it keeps its time and scene).
    pub fn set_transition(
        &mut self,
        index: usize,
        transition: Transition,
    ) -> Result<(), EditorError> {
        self.edit(|s| {
            let e = s
                .list
                .events
                .get_mut(index)
                .ok_or(EditorError::NoCut(index))?;
            e.transition = transition;
            Ok(())
        })
    }

    fn merge_same_scene(&mut self) {
        let mut i = 1;
        while i < self.list.events.len() {
            if self.list.events[i].scene == self.list.events[i - 1].scene {
                self.list.events.remove(i);
            } else {
                i += 1;
            }
        }
    }

    // ----- titles -----

    /// The title spans as the editor shows them, in the order they start. A span still up when
    /// the recording ended runs to the end; one that starts at or after the end is not shown.
    pub fn title_spans(&self) -> Vec<TitleSpan> {
        spans_of(&self.list, self.end)
    }

    fn set_spans(&mut self, mut spans: Vec<TitleSpan>) {
        spans.sort_by(|a, b| a.start.cmp(&b.start).then(a.template.cmp(&b.template)));
        let mut ev: Vec<TitleEvent> = Vec::new();
        for s in &spans {
            ev.push(TitleEvent {
                at: s.start,
                template: s.template.clone(),
                values: s.values.clone(),
                shown: true,
            });
            if s.end < self.end {
                ev.push(TitleEvent {
                    at: s.end,
                    template: s.template.clone(),
                    values: BTreeMap::new(),
                    shown: false,
                });
            }
        }
        // a title coming down and the same one going up at one instant: down first
        ev.sort_by_key(|e| (e.at, e.shown));
        self.list.title_events = ev;
    }

    fn check_span(&self, spans: &[TitleSpan], i: usize) -> Result<(), EditorError> {
        let s = &spans[i];
        if s.end <= s.start {
            return Err(EditorError::EmptySpan);
        }
        if s.start >= self.end || s.end > self.max_end {
            return Err(EditorError::OutOfRange(s.start, 0, self.end));
        }
        for (j, o) in spans.iter().enumerate() {
            if j != i && o.template == s.template && o.start < s.end && s.start < o.end {
                return Err(EditorError::TitleOverlap(s.template.clone()));
            }
        }
        Ok(())
    }

    pub fn add_title(
        &mut self,
        template: &str,
        values: BTreeMap<String, String>,
        start: Micros,
        end: Micros,
    ) -> Result<(), EditorError> {
        self.edit(|s| {
            let mut spans = s.title_spans();
            spans.push(TitleSpan {
                template: template.into(),
                values,
                start: s.snap(start),
                end: s.snap(end),
            });
            let last = spans.len() - 1;
            s.check_span(&spans, last)?;
            s.set_spans(spans);
            Ok(())
        })
    }

    /// Move span `index` to `start`, keeping its length unless `end` is given.
    pub fn move_title(
        &mut self,
        index: usize,
        start: Micros,
        end: Option<Micros>,
    ) -> Result<(), EditorError> {
        self.edit(|s| {
            let mut spans = s.title_spans();
            let sp = spans.get_mut(index).ok_or(EditorError::NoTitle(index))?;
            let len = sp.end - sp.start;
            sp.start = s.list.fps.snap(start);
            sp.end = end.map_or(sp.start + len, |e| s.list.fps.snap(e));
            s.check_span(&spans, index)?;
            s.set_spans(spans);
            Ok(())
        })
    }

    pub fn delete_title(&mut self, index: usize) -> Result<(), EditorError> {
        self.edit(|s| {
            let mut spans = s.title_spans();
            if index >= spans.len() {
                return Err(EditorError::NoTitle(index));
            }
            spans.remove(index);
            s.set_spans(spans);
            Ok(())
        })
    }

    /// Every rule the list must keep after any edit. Used by tests; an empty answer is good.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let ev = &self.list.events;
        for w in ev.windows(2) {
            if w[1].at <= w[0].at {
                out.push(format!("cuts out of order at {}", w[1].at));
            }
            if w[1].scene == w[0].scene {
                out.push(format!("two neighbours on '{}'", w[1].scene));
            }
        }
        for e in ev {
            if self.list.fps.snap(e.at) != e.at {
                out.push(format!("cut at {} is not on a frame", e.at));
            }
            if e.at >= self.end {
                out.push(format!("cut at {} is past the end", e.at));
            }
        }
        if self.end > self.max_end {
            out.push("end past the recorded material".into());
        }
        out
    }
}

fn spans_of(list: &EditList, end: Micros) -> Vec<TitleSpan> {
    let mut open: Vec<TitleSpan> = Vec::new();
    let mut done: Vec<TitleSpan> = Vec::new();
    let close = |sp: TitleSpan, at: Micros, done: &mut Vec<TitleSpan>| {
        let e = at.min(end);
        if sp.start < e {
            done.push(TitleSpan { end: e, ..sp });
        }
    };
    for ev in &list.title_events {
        if ev.template.is_empty() {
            for sp in std::mem::take(&mut open) {
                close(sp, ev.at, &mut done);
            }
            continue;
        }
        if let Some(i) = open.iter().position(|o| o.template == ev.template) {
            let sp = open.remove(i);
            close(sp, ev.at, &mut done);
        }
        if ev.shown {
            open.push(TitleSpan {
                template: ev.template.clone(),
                values: ev.values.clone(),
                start: ev.at,
                end,
            });
        }
    }
    for sp in open {
        close(sp, end, &mut done);
    }
    done.sort_by(|a, b| a.start.cmp(&b.start).then(a.template.cmp(&b.template)));
    done
}

// ----- the press surface -----

fn arg<'a, T: Deserialize<'a>>(a: Option<&'a Value>) -> Result<T, PressError> {
    let v = a.ok_or_else(|| PressError::Refused("this press needs an argument".into()))?;
    T::deserialize(v).map_err(|e| PressError::Refused(format!("bad argument: {e}")))
}

#[derive(Deserialize)]
struct CutAt {
    index: usize,
    at: Micros,
}

#[derive(Deserialize)]
struct SegAt {
    segment: usize,
    at: Micros,
}

#[derive(Deserialize)]
struct Index {
    index: usize,
}

#[derive(Deserialize)]
struct AddCut {
    at: Micros,
    scene: String,
    #[serde(default = "cut")]
    transition: Transition,
}

fn cut() -> Transition {
    Transition::Cut
}

#[derive(Deserialize)]
struct Range {
    from_us: Micros,
    to_us: Micros,
}

#[derive(Deserialize)]
struct SetShot {
    index: usize,
    scene: String,
}

#[derive(Deserialize)]
struct SetTransition {
    index: usize,
    transition: Transition,
}

#[derive(Deserialize)]
struct AddTitle {
    template: String,
    #[serde(default)]
    values: BTreeMap<String, String>,
    start: Micros,
    end: Micros,
}

#[derive(Deserialize)]
struct MoveTitle {
    index: usize,
    start: Micros,
    #[serde(default)]
    end: Option<Micros>,
}

fn refuse(e: EditorError) -> PressError {
    PressError::Refused(e.to_string())
}

impl Surface for EditSession {
    fn state(&self) -> StateView {
        let segs = self.list.segments(self.end);
        let spans = self.title_spans();
        let mut items: Vec<Value> = Vec::new();
        for (i, g) in segs.iter().enumerate() {
            items.push(json!({
                "kind": "shot", "index": i, "scene": g.scene, "source": g.source,
                "start": g.start, "end": g.end,
                "transition": serde_json::to_value(&g.transition_in).unwrap_or(Value::Null),
                "origin": serde_json::to_value(g.origin).unwrap_or(Value::Null),
            }));
        }
        for (i, t) in spans.iter().enumerate() {
            items.push(json!({
                "kind": "title", "index": i, "template": t.template, "values": t.values,
                "start": t.start, "end": t.end,
            }));
        }
        StateView {
            title: "Editor".into(),
            status: format!("{} shots, {} titles", segs.len(), spans.len()),
            live: false,
            controls: vec![
                Control::new("edit:undo", "Undo").disabled(!self.can_undo()),
                Control::new("edit:redo", "Redo").disabled(!self.can_redo()),
            ],
            options: vec![],
            items,
            preview: Some(json!({"end": self.end, "fps": self.list.fps})),
        }
    }

    fn press(&mut self, _now: Micros, id: &str, a: Option<&Value>) -> Result<(), PressError> {
        match id {
            "edit:undo" => self.undo().map_err(refuse),
            "edit:redo" => self.redo().map_err(refuse),
            "edit:move_cut" => {
                let v: CutAt = arg(a)?;
                self.move_cut(v.index, v.at).map_err(refuse)
            }
            "edit:trim_in" => {
                let v: SegAt = arg(a)?;
                self.trim_in(v.segment, v.at).map_err(refuse)
            }
            "edit:trim_out" => {
                let v: SegAt = arg(a)?;
                self.trim_out(v.segment, v.at).map_err(refuse)
            }
            "edit:delete_cut" => {
                let v: Index = arg(a)?;
                self.delete_cut(v.index).map_err(refuse)
            }
            "edit:delete_range" => {
                let v: Range = arg(a)?;
                self.delete_range(v.from_us, v.to_us).map_err(refuse)
            }
            "edit:add_cut" => {
                let v: AddCut = arg(a)?;
                self.add_cut(v.at, &v.scene, v.transition).map_err(refuse)
            }
            "edit:set_shot" | "edit:swap_scene" => {
                let v: SetShot = arg(a)?;
                self.set_shot(v.index, &v.scene).map_err(refuse)
            }
            "edit:set_transition" => {
                let v: SetTransition = arg(a)?;
                self.set_transition(v.index, v.transition).map_err(refuse)
            }
            "edit:add_title" => {
                let v: AddTitle = arg(a)?;
                self.add_title(&v.template, v.values, v.start, v.end)
                    .map_err(refuse)
            }
            "edit:move_title" => {
                let v: MoveTitle = arg(a)?;
                self.move_title(v.index, v.start, v.end).map_err(refuse)
            }
            "edit:delete_title" => {
                let v: Index = arg(a)?;
                self.delete_title(v.index).map_err(refuse)
            }
            other => Err(PressError::Unknown(other.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _value: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}
