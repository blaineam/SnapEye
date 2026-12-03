//! The switcher: program and preview, transitions in flight, the rundown, titles on air, standby,
//! and the edit list of a recording. Drives everything else in this crate through one
//! [`Studio`] that clients reach with the state/press [`Surface`].

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::edit::{EditEvent, EditList, Origin};
use crate::project::Project;
use crate::rundown::{CueAction, Fired, Runner};
use crate::scene::Id;
use crate::time::Micros;
use crate::title::{TitleLook, TitlePlayer};
use crate::transition::{Direction, Transition, TransitionFrame};
use crate::ui::{Control, OptionView, PressError, StateView, Surface};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StudioError {
    #[error("no scene called '{0}'")]
    UnknownScene(String),
    #[error("no title template called '{0}'")]
    UnknownTitle(String),
    #[error("add a scene called 'standby' (or set extensions.studio.standby_scene) first")]
    NoStandbyScene,
    #[error("already on standby")]
    AlreadyStandby,
    #[error("not on standby")]
    NotStandby,
    #[error("already recording")]
    AlreadyRecording,
    #[error("not recording")]
    NotRecording,
    #[error("{0}")]
    Title(#[from] crate::title::TitleError),
}

#[derive(Clone, Debug)]
struct Active {
    from: Option<Id>,
    to: Id,
    start: Micros,
    transition: Transition,
}

struct Recording {
    started_at: Micros,
    edit: EditList,
}

/// A scene went to the program or the preview: what a camera rig, a light desk or a lyrics
/// source wants to react to (recall a shot, change a preset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneChange {
    pub at: Micros,
    pub scene: Id,
    pub target: SceneTarget,
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneTarget {
    Program,
    Preview,
}

pub struct Studio {
    changes: Vec<SceneChange>,
    project: Project,
    preview: Option<Id>,
    program: Option<Id>,
    active: Option<Active>,
    runner: Runner,
    titles: Vec<TitlePlayer>,
    recording: Option<Recording>,
    last_edit: Option<EditList>,
    standby_return: Option<Id>,
    on_standby: bool,
    transition: Transition,
    message: String,
}

impl Studio {
    pub fn new(project: Project) -> Self {
        let transition = project.default_transition.clone();
        let runner = Runner::new(project.rundown.clone());
        Studio {
            changes: vec![],
            project,
            preview: None,
            program: None,
            active: None,
            runner,
            titles: vec![],
            recording: None,
            last_edit: None,
            standby_return: None,
            on_standby: false,
            transition,
            message: String::new(),
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }
    pub fn program(&self) -> Option<&Id> {
        self.program.as_ref()
    }
    pub fn preview(&self) -> Option<&Id> {
        self.preview.as_ref()
    }
    pub fn on_standby(&self) -> bool {
        self.on_standby
    }
    pub fn recording(&self) -> bool {
        self.recording.is_some()
    }
    /// The edit list of the recording in progress, or the one that just ended.
    pub fn edit_list(&self) -> Option<&EditList> {
        self.recording
            .as_ref()
            .map(|r| &r.edit)
            .or(self.last_edit.as_ref())
    }
    pub fn runner(&self) -> &Runner {
        &self.runner
    }
    pub fn set_default_transition(&mut self, t: Transition) {
        self.transition = t;
    }

    fn has_scene(&self, id: &str) -> Result<(), StudioError> {
        self.project
            .scene(id)
            .map(|_| ())
            .ok_or_else(|| StudioError::UnknownScene(id.into()))
    }

    pub fn set_preview(&mut self, scene: &str) -> Result<(), StudioError> {
        self.has_scene(scene)?;
        self.preview = Some(scene.into());
        Ok(())
    }

    /// Keeps the queue bounded when nobody drains it (the oldest are dropped).
    fn note_change(&mut self, c: SceneChange) {
        if self.changes.len() >= 1024 {
            self.changes.remove(0);
        }
        self.changes.push(c);
    }

    /// Everything that went to the program or the preview since the last call, oldest first. The
    /// host calls this after each tick or press and tells whatever follows the scenes.
    pub fn take_scene_changes(&mut self) -> Vec<SceneChange> {
        std::mem::take(&mut self.changes)
    }

    /// Put a scene on the program with a transition (the default one when `None`).
    pub fn switch(
        &mut self,
        now: Micros,
        scene: &str,
        transition: Option<Transition>,
        origin: Origin,
    ) -> Result<(), StudioError> {
        self.has_scene(scene)?;
        if self.program.as_deref() == Some(scene) {
            return Ok(());
        }
        let transition = if self.program.is_none() {
            Transition::Cut
        } else {
            transition.unwrap_or_else(|| self.transition.clone())
        };
        self.active = (transition != Transition::Cut).then(|| Active {
            from: self.program.clone(),
            to: scene.into(),
            start: now,
            transition: transition.clone(),
        });
        self.program = Some(scene.into());
        self.note_change(SceneChange {
            at: now,
            scene: scene.into(),
            target: SceneTarget::Program,
            origin,
        });
        if let Some(rec) = &mut self.recording {
            let source = self
                .project
                .scene(scene)
                .and_then(|s| s.primary_source().cloned());
            let at = now.saturating_sub(rec.started_at);
            // A switch before the recording's first millisecond is the same instant.
            let _ = rec.edit.record(EditEvent {
                at,
                scene: scene.into(),
                source,
                transition,
                origin,
            });
        }
        Ok(())
    }

    /// Swap preview and program with the current transition.
    pub fn take(&mut self, now: Micros, origin: Origin) -> Result<(), StudioError> {
        let Some(next) = self.preview.clone() else {
            return Ok(());
        };
        let old = self.program.clone();
        self.switch(now, &next, None, origin)?;
        self.preview = old;
        Ok(())
    }

    pub fn cut(&mut self, now: Micros, origin: Origin) -> Result<(), StudioError> {
        let Some(next) = self.preview.clone() else {
            return Ok(());
        };
        let old = self.program.clone();
        self.switch(now, &next, Some(Transition::Cut), origin)?;
        self.preview = old;
        Ok(())
    }

    pub fn start_recording(&mut self, now: Micros) -> Result<(), StudioError> {
        if self.recording.is_some() {
            return Err(StudioError::AlreadyRecording);
        }
        let mut edit = EditList::new(self.project.fps);
        if let Some(p) = &self.program {
            let source = self
                .project
                .scene(p)
                .and_then(|s| s.primary_source().cloned());
            let _ = edit.record(EditEvent {
                at: 0,
                scene: p.clone(),
                source,
                transition: Transition::Cut,
                origin: Origin::Manual,
            });
        }
        self.recording = Some(Recording {
            started_at: now,
            edit,
        });
        self.last_edit = None;
        Ok(())
    }

    /// Stop recording; returns the edit list and the recording's length.
    pub fn stop_recording(&mut self, now: Micros) -> Result<(EditList, Micros), StudioError> {
        let rec = self.recording.take().ok_or(StudioError::NotRecording)?;
        self.last_edit = Some(rec.edit.clone());
        Ok((rec.edit, now.saturating_sub(rec.started_at)))
    }

    fn standby_scene(&self) -> Option<Id> {
        self.project
            .extensions
            .get("studio")
            .and_then(|s| s.get("standby_scene"))
            .and_then(Value::as_str)
            .map(String::from)
            .or_else(|| self.project.scene("standby").map(|s| s.id.clone()))
            .filter(|id| self.project.scene(id).is_some())
    }

    /// Cut to the standby scene, remembering what was on.
    pub fn standby(&mut self, now: Micros, origin: Origin) -> Result<(), StudioError> {
        if self.on_standby {
            return Err(StudioError::AlreadyStandby);
        }
        let scene = self.standby_scene().ok_or(StudioError::NoStandbyScene)?;
        self.standby_return = self.program.clone();
        self.switch(now, &scene, Some(Transition::Cut), origin)?;
        self.on_standby = true;
        Ok(())
    }

    /// Return to the scene that was on before standby.
    pub fn resume(&mut self, now: Micros, origin: Origin) -> Result<(), StudioError> {
        if !self.on_standby {
            return Err(StudioError::NotStandby);
        }
        self.on_standby = false;
        if let Some(back) = self.standby_return.take() {
            self.switch(now, &back, None, origin)?;
        }
        Ok(())
    }

    pub fn show_title(
        &mut self,
        now: Micros,
        template: &str,
        values: BTreeMap<String, String>,
    ) -> Result<(), StudioError> {
        let t = self
            .project
            .titles
            .iter()
            .find(|t| t.id == template)
            .ok_or_else(|| StudioError::UnknownTitle(template.into()))?;
        t.render(&values)?;
        let mut p = TitlePlayer::new(t, values);
        p.show(now);
        self.titles.retain(|x| x.template != template);
        self.titles.push(p);
        Ok(())
    }

    pub fn hide_titles(&mut self, now: Micros) {
        for t in &mut self.titles {
            t.hide(now);
        }
    }

    /// The titles to draw now, with their rendered HTML and animation.
    pub fn title_looks(&mut self, now: Micros) -> Vec<(String, TitleLook)> {
        let mut out = Vec::new();
        for p in &mut self.titles {
            let look = p.look(now);
            if look.visible {
                let html = self
                    .project
                    .titles
                    .iter()
                    .find(|t| t.id == p.template)
                    .and_then(|t| t.render(&p.values).ok())
                    .unwrap_or_default();
                out.push((html, look));
            }
        }
        self.titles.retain(TitlePlayer::on_air);
        out
    }

    pub fn apply(
        &mut self,
        now: Micros,
        action: &CueAction,
        origin: Origin,
    ) -> Result<(), StudioError> {
        match action {
            CueAction::Scene { scene, transition } => {
                self.switch(now, scene, transition.clone(), origin)
            }
            CueAction::Title { template, values } => self.show_title(now, template, values.clone()),
            CueAction::HideTitle => {
                self.hide_titles(now);
                Ok(())
            }
            CueAction::Standby => self.standby(now, origin),
            CueAction::Resume => self.resume(now, origin),
            CueAction::Record { on: true } => self.start_recording(now),
            CueAction::Record { on: false } => self.stop_recording(now).map(|_| ()),
            CueAction::Music { .. } | CueAction::Note { .. } => Ok(()),
        }
    }

    fn run(&mut self, now: Micros, fired: Option<Fired>) -> Result<(), StudioError> {
        if let Some(f) = fired {
            self.message = format!(
                "Cue: {}",
                self.project
                    .rundown
                    .cues
                    .get(f.index)
                    .map_or("", |c| c.name.as_str())
            );
            for a in &f.actions {
                self.apply(f.at.max(now.min(f.at)), a, Origin::Cue)?;
            }
        }
        Ok(())
    }

    pub fn go(&mut self, now: Micros) -> Result<(), StudioError> {
        let f = self.runner.go(now);
        self.run(now, f)
    }
    pub fn back(&mut self, now: Micros) -> Result<(), StudioError> {
        let f = self.runner.back(now);
        self.run(now, f)
    }

    /// Advance the clock: fires timed cues that are due.
    pub fn tick(&mut self, now: Micros) -> Result<(), StudioError> {
        for f in self.runner.tick(now) {
            self.run(now, Some(f))?;
        }
        if let Some(a) = &self.active {
            if now.saturating_sub(a.start) >= a.transition.duration_us() {
                self.active = None;
            }
        }
        Ok(())
    }

    /// What the compositor should draw for a transition in flight: the outgoing and incoming
    /// scenes and the parameters between them.
    pub fn transition_frame(&self, now: Micros) -> Option<(Option<&Id>, &Id, TransitionFrame)> {
        let a = self.active.as_ref()?;
        Some((
            a.from.as_ref(),
            &a.to,
            a.transition.frame(now.saturating_sub(a.start)),
        ))
    }
}

fn kind_of(t: &Transition) -> &'static str {
    match t {
        Transition::Cut => "cut",
        Transition::Fade { .. } => "fade",
        Transition::Dip { .. } => "dip",
        Transition::Slide { .. } => "slide",
        Transition::Wipe { .. } => "wipe",
        Transition::Stinger { .. } => "stinger",
    }
}

fn rebuild(kind: &str, duration_us: Micros, old: &Transition) -> Option<Transition> {
    Some(match kind {
        "cut" => Transition::Cut,
        "fade" => Transition::Fade { duration_us },
        "dip" => Transition::Dip {
            duration_us,
            color: [0, 0, 0],
        },
        "slide" => Transition::Slide {
            duration_us,
            direction: Direction::Left,
        },
        "wipe" => Transition::Wipe {
            duration_us,
            direction: Direction::Left,
            softness: 0.1,
        },
        "stinger" if matches!(old, Transition::Stinger { .. }) => old.clone(),
        _ => return None,
    })
}

impl Surface for Studio {
    fn state(&self) -> StateView {
        let p = &self.project;
        let name_of = |id: &Option<Id>| {
            id.as_ref()
                .and_then(|i| p.scene(i))
                .map_or("nothing", |s| s.name.as_str())
        };
        let mut controls: Vec<Control> = p
            .scenes
            .iter()
            .map(|s| {
                Control::new(format!("preview:{}", s.id), s.name.clone())
                    .active(self.preview.as_deref() == Some(&s.id))
            })
            .collect();
        controls.push(
            Control::new("take", "Take")
                .primary()
                .disabled(self.preview.is_none()),
        );
        controls.push(Control::new("cut", "Cut").disabled(self.preview.is_none()));
        controls.push(Control::new("go", "Next cue").disabled(self.runner.next().is_none()));
        controls.push(Control::new("back", "Previous cue"));
        controls.push(
            Control::new(
                "record",
                if self.recording.is_some() {
                    "Stop recording"
                } else {
                    "Record"
                },
            )
            .active(self.recording.is_some()),
        );
        controls.push(
            Control::new(
                "standby",
                if self.on_standby { "Resume" } else { "Standby" },
            )
            .active(self.on_standby),
        );
        controls.push(Control::new("title_off", "Hide titles").disabled(self.titles.is_empty()));
        for t in &p.titles {
            controls.push(Control::new(format!("title:{}", t.id), t.name.clone()));
        }
        let mut items: Vec<Value> = p
            .scenes
            .iter()
            .map(|s| json!({"kind": "scene", "id": s.id, "name": s.name, "program": self.program.as_deref() == Some(&s.id), "preview": self.preview.as_deref() == Some(&s.id)}))
            .collect();
        for (i, c) in self.runner.rundown().cues.iter().enumerate() {
            items.push(json!({"kind": "cue", "id": c.id, "name": c.name, "current": self.runner.current() == Some(i), "next": self.runner.next() == Some(i)}));
        }
        let status = if !self.message.is_empty() {
            self.message.clone()
        } else if self.on_standby {
            "On standby".into()
        } else {
            format!("Program: {}", name_of(&self.program))
        };
        StateView {
            title: p.name.clone(),
            status,
            live: self.recording.is_some(),
            controls,
            options: vec![
                OptionView::select(
                    "transition",
                    "Transition",
                    kind_of(&self.transition),
                    &[
                        ("cut", "Cut"),
                        ("fade", "Fade"),
                        ("dip", "Dip to black"),
                        ("slide", "Slide"),
                        ("wipe", "Wipe"),
                    ],
                ),
                OptionView::range(
                    "duration_ms",
                    "Transition length (ms)",
                    (self.transition.duration_us() / 1000) as f64,
                    0.0,
                    3000.0,
                ),
            ],
            items,
            preview: Some(json!({"program": self.program, "preview": self.preview})),
        }
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        self.message.clear();
        let r = match id {
            "take" => self.take(now, Origin::Manual),
            "cut" => self.cut(now, Origin::Manual),
            "go" => self.go(now),
            "back" => self.back(now),
            "record" => {
                if self.recording.is_some() {
                    self.stop_recording(now).map(|_| ())
                } else {
                    self.start_recording(now)
                }
            }
            "standby" => {
                if self.on_standby {
                    self.resume(now, Origin::Manual)
                } else {
                    self.standby(now, Origin::Manual)
                }
            }
            "title_off" => {
                self.hide_titles(now);
                Ok(())
            }
            _ => {
                if let Some(s) = id.strip_prefix("preview:") {
                    self.set_preview(s).map(|()| {
                        self.note_change(SceneChange {
                            at: now,
                            scene: s.into(),
                            target: SceneTarget::Preview,
                            origin: Origin::Manual,
                        })
                    })
                } else if let Some(t) = id.strip_prefix("title:") {
                    let values = arg
                        .and_then(Value::as_object)
                        .map(|o| {
                            o.iter()
                                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                                .collect()
                        })
                        .unwrap_or_default();
                    self.show_title(now, t, values)
                } else if let Some(c) = id.strip_prefix("cue:") {
                    let f = self
                        .runner
                        .jump(c, now)
                        .map_err(|e| PressError::Refused(e.to_string()))?;
                    self.run(now, Some(f))
                } else {
                    return Err(PressError::Unknown(id.into()));
                }
            }
        };
        r.map_err(|e| PressError::Refused(e.to_string()))
    }

    fn set_option(&mut self, _now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        let bad = || PressError::Refused(format!("bad value for '{id}'"));
        match id {
            "transition" => {
                let kind = value.as_str().ok_or_else(bad)?;
                self.transition =
                    rebuild(kind, self.transition.duration_us().max(1), &self.transition)
                        .ok_or_else(bad)?;
                Ok(())
            }
            "duration_ms" => {
                let ms = value
                    .as_f64()
                    .filter(|m| (0.0..=60_000.0).contains(m))
                    .ok_or_else(bad)?;
                let kind = kind_of(&self.transition);
                if kind != "cut" && kind != "stinger" {
                    self.transition =
                        rebuild(kind, (ms * 1000.0) as Micros, &self.transition).ok_or_else(bad)?;
                }
                Ok(())
            }
            _ => Err(PressError::Unknown(id.into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rundown::Cue;
    use crate::scene::{Layer, Scene, Source, SourceKind};
    use crate::time::{ms, secs};
    use crate::ui::dispatch;

    fn project() -> Project {
        let mut p = Project::new("Test");
        for (id, scene) in [("cam1", "wide"), ("cam2", "pastor"), ("cam3", "standby")] {
            p.sources.push(Source {
                id: id.into(),
                name: id.into(),
                kind: SourceKind::Camera { device: id.into() },
            });
            p.scenes.push(Scene {
                id: scene.into(),
                name: scene.to_uppercase(),
                layers: vec![Layer::full(id)],
            });
        }
        let scene = |s: &str| CueAction::Scene {
            scene: s.into(),
            transition: None,
        };
        p.rundown.cues = vec![
            Cue {
                id: "c1".into(),
                name: "Open".into(),
                actions: vec![scene("wide")],
                timer_us: Some(secs(2)),
            },
            Cue {
                id: "c2".into(),
                name: "Speaker".into(),
                actions: vec![
                    scene("pastor"),
                    CueAction::Title {
                        template: "lower-third".into(),
                        values: [("name".to_string(), "Ann".to_string())].into(),
                    },
                ],
                timer_us: None,
            },
        ];
        p
    }

    #[test]
    fn preview_then_take_swaps_and_the_first_switch_is_a_cut() {
        let mut s = Studio::new(project());
        s.set_preview("wide").unwrap();
        s.take(0, Origin::Manual).unwrap();
        assert_eq!(s.program().map(String::as_str), Some("wide"));
        assert!(
            s.transition_frame(0).is_none(),
            "the first thing on air has nothing to fade from"
        );
        s.set_preview("pastor").unwrap();
        s.take(secs(1), Origin::Manual).unwrap();
        assert_eq!(s.preview().map(String::as_str), Some("wide"));
        let (from, to, f) = s.transition_frame(secs(1) + ms(250)).unwrap();
        assert_eq!((from.unwrap().as_str(), to.as_str()), ("wide", "pastor"));
        assert!((f.incoming.alpha - 0.5).abs() < 1e-5);
        s.tick(secs(2)).unwrap();
        assert!(s.transition_frame(secs(2)).is_none());
    }

    #[test]
    fn unknown_scenes_are_refused() {
        let mut s = Studio::new(project());
        assert_eq!(
            s.set_preview("nope"),
            Err(StudioError::UnknownScene("nope".into()))
        );
        assert!(s.switch(0, "nope", None, Origin::Manual).is_err());
    }

    #[test]
    fn recording_logs_every_switch_with_recording_relative_times() {
        let mut s = Studio::new(project());
        s.switch(0, "wide", None, Origin::Manual).unwrap();
        s.start_recording(secs(10)).unwrap();
        s.switch(secs(14), "pastor", Some(Transition::Cut), Origin::Auto)
            .unwrap();
        s.switch(secs(20), "wide", None, Origin::Manual).unwrap();
        let (l, len) = s.stop_recording(secs(25)).unwrap();
        assert_eq!(len, secs(15));
        let v: Vec<_> = l
            .events
            .iter()
            .map(|e| {
                (
                    e.at,
                    e.scene.as_str(),
                    e.source.as_deref().unwrap(),
                    e.origin,
                )
            })
            .collect();
        assert_eq!(
            v,
            [
                (0, "wide", "cam1", Origin::Manual),
                (secs(4), "pastor", "cam2", Origin::Auto),
                (secs(10), "wide", "cam1", Origin::Manual)
            ]
        );
        assert_eq!(s.stop_recording(0), Err(StudioError::NotRecording));
        assert!(s.edit_list().is_some(), "kept after stopping");
    }

    #[test]
    fn standby_remembers_and_resume_returns() {
        let mut s = Studio::new(project());
        s.switch(0, "pastor", None, Origin::Manual).unwrap();
        s.standby(secs(1), Origin::Voice).unwrap();
        assert_eq!(s.program().map(String::as_str), Some("standby"));
        assert_eq!(
            s.standby(secs(2), Origin::Voice),
            Err(StudioError::AlreadyStandby)
        );
        s.resume(secs(3), Origin::Voice).unwrap();
        assert_eq!(s.program().map(String::as_str), Some("pastor"));
        assert_eq!(
            s.resume(secs(4), Origin::Voice),
            Err(StudioError::NotStandby)
        );
    }

    #[test]
    fn standby_needs_a_scene() {
        let mut p = project();
        p.scenes.retain(|s| s.id != "standby");
        let mut s = Studio::new(p);
        assert_eq!(
            s.standby(0, Origin::Manual),
            Err(StudioError::NoStandbyScene)
        );
    }

    #[test]
    fn the_rundown_drives_scenes_titles_and_timers() {
        let mut s = Studio::new(project());
        s.go(0).unwrap();
        assert_eq!(s.program().map(String::as_str), Some("wide"));
        s.tick(secs(1)).unwrap();
        assert_eq!(s.program().map(String::as_str), Some("wide"));
        s.tick(secs(3)).unwrap();
        assert_eq!(
            s.program().map(String::as_str),
            Some("pastor"),
            "the timer advanced"
        );
        let looks = s.title_looks(secs(5));
        assert_eq!(looks.len(), 1);
        assert!(looks[0].0.contains("Ann"));
        s.hide_titles(secs(5));
        assert!(s.title_looks(secs(7)).is_empty());
    }

    #[test]
    fn the_surface_is_driven_by_ids_over_the_wire_format() {
        let mut s = Studio::new(project());
        let go = |s: &mut Studio, now, v: Value| dispatch(s, now, &v);
        assert_eq!(
            go(&mut s, 0, json!({"op":"press","id":"preview:wide"}))["ok"],
            true
        );
        let r = go(&mut s, 0, json!({"op":"press","id":"take"}));
        assert_eq!(r["state"]["status"], "Program: WIDE");
        assert_eq!(r["state"]["preview"]["program"], "wide");
        assert_eq!(
            go(&mut s, 1, json!({"op":"press","id":"record"}))["state"]["live"],
            true
        );
        assert_eq!(
            go(
                &mut s,
                2,
                json!({"op":"set_option","id":"transition","value":"slide"})
            )["ok"],
            true
        );
        assert_eq!(
            go(
                &mut s,
                2,
                json!({"op":"set_option","id":"duration_ms","value":800})
            )["state"]["options"][1]["value"],
            800.0
        );
        assert_eq!(
            go(
                &mut s,
                2,
                json!({"op":"set_option","id":"transition","value":"bogus"})
            )["ok"],
            false
        );
        assert_eq!(
            go(&mut s, 3, json!({"op":"press","id":"cue:c2"}))["ok"],
            true
        );
        assert_eq!(
            go(&mut s, 3, json!({"op":"press","id":"nope"}))["ok"],
            false
        );
        let r = go(
            &mut s,
            4,
            json!({"op":"press","id":"title:title","arg":{"title":"Hi"}}),
        );
        assert_eq!(r["ok"], true);
        let items = r["state"]["items"].as_array().unwrap();
        assert!(items
            .iter()
            .any(|i| i["kind"] == "cue" && i["current"] == true));
        assert!(items
            .iter()
            .any(|i| i["kind"] == "scene" && i["program"] == true));
    }

    #[test]
    fn scene_changes_are_reported_once_in_order_with_who_caused_them() {
        let mut s = Studio::new(project());
        assert!(s.take_scene_changes().is_empty());
        s.press(1, "preview:wide", None).unwrap();
        s.press(2, "take", None).unwrap();
        s.switch(secs(3), "pastor", None, Origin::Auto).unwrap();
        s.switch(secs(4), "pastor", None, Origin::Auto).unwrap(); // already on: nothing
        s.go(secs(5)).unwrap(); // cue 1 -> wide
        let got: Vec<_> = s
            .take_scene_changes()
            .into_iter()
            .map(|c| (c.at, c.scene, c.target, c.origin))
            .collect();
        assert_eq!(
            got,
            [
                (1, "wide".to_string(), SceneTarget::Preview, Origin::Manual),
                (2, "wide".to_string(), SceneTarget::Program, Origin::Manual),
                (
                    secs(3),
                    "pastor".to_string(),
                    SceneTarget::Program,
                    Origin::Auto
                ),
                (
                    secs(5),
                    "wide".to_string(),
                    SceneTarget::Program,
                    Origin::Cue
                ),
            ]
        );
        assert!(s.take_scene_changes().is_empty(), "drained");
    }

    #[test]
    fn controls_reflect_state() {
        let mut s = Studio::new(project());
        let take = |s: &Studio| {
            s.state()
                .controls
                .into_iter()
                .find(|c| c.id == "take")
                .unwrap()
        };
        assert!(take(&s).disabled);
        s.set_preview("wide").unwrap();
        assert!(!take(&s).disabled && take(&s).primary);
    }
}
