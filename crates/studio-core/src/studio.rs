//! The switcher: program and preview, transitions in flight, the rundown, titles on air, standby,
//! and the edit list of a recording. Drives everything else in this crate through one
//! [`Studio`] that clients reach with the state/press [`Surface`].

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::edit::{EditEvent, EditList, LayoutEvent, Origin, SpeakingEvent};
use crate::layout::{self, LayoutMove, LayoutUse, TileLayer};
use crate::media::{
    ClipAudio, ClipEvent, ClipEventKind, ClipHealth, ClipParams, ClipRt, ClipState, ClipView,
    MediaCommand, MediaItem, OnEnd,
};
use crate::overlay::OverlayKind;
use crate::project::Project;
use crate::rundown::{CueAction, Fired, Runner};
use crate::scene::{Id, Layer, Scene, Source};
use crate::time::Micros;
use crate::title::{TitleLook, TitlePlayer};
use crate::transition::{Direction, Transition, TransitionFrame};
use crate::ui::{Control, OptionView, PressError, StateView, Surface};

impl StudioError {
    /// A stable word for the refusals a layout press can meet, for the interfaces to translate.
    pub fn code(&self) -> Option<&'static str> {
        Some(match self {
            StudioError::UnknownScene(_) => "unknown_scene",
            StudioError::UnknownLayout(_) => "unknown_layout",
            StudioError::UnknownSource(_) => "unknown_source",
            StudioError::NoSlots(_) => "layout_no_slots",
            StudioError::NothingToShow(_) => "layout_nothing_to_show",
            StudioError::MediaOnAir(_) => "media_on_air",
            StudioError::MediaInPreview(_) => "media_in_preview",
            StudioError::MediaPlaying(_) => "media_playing",
            StudioError::MediaRecorded(_) => "media_recorded",
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StudioError {
    #[error("no scene called '{0}'")]
    UnknownScene(String),
    #[error("no title template called '{0}'")]
    UnknownTitle(String),
    #[error("add a scene called 'standby' (or set extensions.studio.standby_scene) first")]
    NoStandbyScene,
    #[error("no layout called '{0}'")]
    UnknownLayout(String),
    #[error("scene '{0}' has no slots filled in, so it cannot take a layout")]
    NoSlots(String),
    #[error("there is nothing to show in scene '{0}': add a source first")]
    NothingToShow(String),
    #[error("a source called '{0}' already exists")]
    DuplicateSource(String),
    #[error("no source called '{0}'")]
    UnknownSource(String),
    #[error("source '{0}' is on air or in preview, or another scene uses it")]
    SourceInUse(String),
    #[error("scene '{0}' is on air, in preview or moving: take another scene first")]
    SceneInUse(String),
    #[error("no media clip called '{0}'")]
    UnknownClip(String),
    #[error("no file called '{0}' in the media pool")]
    UnknownMedia(String),
    #[error("a media file called '{0}' is already in the pool")]
    DuplicateMedia(String),
    #[error("media file '{0}' is used by a clip")]
    MediaInUse(String),
    #[error("'{0}' is on air, or in a scene that is: take another scene first")]
    MediaOnAir(String),
    #[error("'{0}' is in Preview: choose another scene there first")]
    MediaInPreview(String),
    #[error("'{0}' is playing: stop it first")]
    MediaPlaying(String),
    #[error("'{0}' is in the show that is being recorded: stop the recording first")]
    MediaRecorded(String),
    #[error("{0}")]
    BadMedia(String),
    #[error("clip '{0}' has no known length: import its file into the media pool first")]
    NoDuration(String),
    #[error("clip '{0}' is not playing")]
    NotPlaying(String),
    #[error("{0}")]
    BadBug(String),
    #[error("no bug mark called '{0}'")]
    UnknownMark(String),
    #[error("{0}")]
    BadShow(String),
    #[error("no show called '{0}'")]
    UnknownShow(String),
    #[error("no preset called '{0}'")]
    UnknownPreset(String),
    #[error("{0}")]
    BadPreset(String),
    #[error("already paused")]
    AlreadyPaused,
    #[error("not paused")]
    NotPaused,
    #[error("add a scene to pause on (a 'standby' scene, or choose one in the pause settings)")]
    NoPauseScene,
    #[error("clip '{0}' cannot play: {1}")]
    ClipFailed(String, String),
    #[error("{0}")]
    BadOverlay(String),
    #[error("no overlay called '{0}'")]
    UnknownOverlay(String),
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
    /// While the recording is paused (see `Studio::pause`): since when, and how long it has been
    /// paused before. The recording's clock does not run while it is paused.
    paused_since: Option<Micros>,
    paused_total: Micros,
}

impl Recording {
    /// The recording clock at show time `now`.
    fn at(&self, now: Micros) -> Micros {
        self.paused_since
            .unwrap_or(now)
            .saturating_sub(self.started_at)
            .saturating_sub(self.paused_total)
    }
}

/// A paused program: where to come back to and whether the recording was paused with it.
struct Paused {
    return_to: Option<Id>,
    recording_paused: bool,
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

/// A scene's layout as it is now, and how it got there.
struct LiveLayout {
    layout: Id,
    /// What was on screen when the change began (so an interrupted move continues smoothly).
    from: Vec<TileLayer>,
    since: Micros,
    mv: LayoutMove,
}

/// A command for something outside the engine (the slides engine), with when it fired.
#[derive(Clone, Debug, PartialEq)]
pub struct HostCue {
    pub at: Micros,
    /// Who should act on it: `slides`.
    pub target: String,
    pub payload: Value,
    pub origin: Origin,
}

pub struct Studio {
    changes: Vec<SceneChange>,
    host_cues: Vec<HostCue>,
    speaking: Vec<Id>,
    live_layouts: BTreeMap<Id, LiveLayout>,
    layout_move: LayoutMove,
    /// The last time the host told us, for reading progress in `state()`.
    last_now: Micros,
    pub(crate) project: Project,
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
    clips: BTreeMap<Id, ClipRt>,
    clip_events: Vec<ClipEvent>,
    /// Clips whose scene left the program during a transition: stopped when it is over.
    retire: Vec<(Id, Micros)>,
    /// Per bug mark: its opacity when it last changed and when (for the fade).
    bug_rt: BTreeMap<Id, (f32, Micros)>,
    /// The host says the show is live (streaming); marks set `only_while_live` wait for it.
    live: bool,
    rundown_undo: Vec<RundownSnap>,
    rundown_redo: Vec<RundownSnap>,
    /// Seconds since 1970 as the host last said (for "upcoming").
    wall: Option<i64>,
    open_show: Option<Id>,
    active_preset: Option<Id>,
    preflight_inputs: Option<crate::show::PreflightInputs>,
    paused: Option<Paused>,
    overlays_rt: BTreeMap<Id, crate::overlay::OverlayRt>,
    guests: Vec<Guest>,
    comments: Vec<Comment>,
    comment_seq: u64,
    comment_on_screen: Option<String>,
    /// What each shell wants thumbnails of, by client name, renewed by pressing again.
    thumb_watch: BTreeMap<String, (ThumbWatch, Micros)>,
    /// How many times each thumbnail has been remade (so a shell fetches only what changed).
    thumb_versions: BTreeMap<Id, u64>,
    /// The pause card counts down to this show time, if it was asked to.
    pause_countdown_to: Option<Micros>,
}

/// What one shell wants thumbnails of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThumbWatch {
    pub sources: Vec<Id>,
    pub scenes: Vec<Id>,
    pub max_w: u32,
    pub fps: u32,
}

/// How long a thumbnail request lives without being renewed.
const THUMB_TTL: Micros = 10_000_000;

/// The rundown as it was before an edit (for undo and redo).
#[derive(Clone)]
struct RundownSnap {
    rundown: crate::rundown::Rundown,
    name: Option<String>,
}

impl Studio {
    pub fn new(project: Project) -> Self {
        let transition = project.default_transition.clone();
        let runner = Runner::new(project.rundown.clone());
        Studio {
            changes: vec![],
            host_cues: vec![],
            speaking: vec![],
            live_layouts: BTreeMap::new(),
            layout_move: LayoutMove::default(),
            last_now: 0,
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
            clips: BTreeMap::new(),
            clip_events: vec![],
            retire: vec![],
            bug_rt: BTreeMap::new(),
            live: false,
            rundown_undo: vec![],
            rundown_redo: vec![],
            wall: None,
            open_show: None,
            active_preset: None,
            preflight_inputs: None,
            paused: None,
            overlays_rt: BTreeMap::new(),
            guests: vec![],
            comments: vec![],
            comment_seq: 0,
            comment_on_screen: None,
            thumb_watch: BTreeMap::new(),
            thumb_versions: BTreeMap::new(),
            pause_countdown_to: None,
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
    /// Change the size and rate the program is made at, while the show runs. Layers and layouts are placed in fractions of the
    /// canvas, so every scene keeps its arrangement at the new size; nothing else in the project changes.
    pub fn set_output(&mut self, canvas: (u32, u32), fps: crate::time::Fps) {
        self.project.canvas.width = canvas.0;
        self.project.canvas.height = canvas.1;
        self.project.fps = fps;
    }

    fn check_new_source(&self, source: &Source) -> Result<(), StudioError> {
        if self.project.sources.iter().any(|s| s.id == source.id) {
            return Err(StudioError::DuplicateSource(source.id.clone()));
        }
        if let crate::scene::SourceKind::Media {
            path,
            start_at_us,
            end_at_us,
            volume,
            ..
        } = &source.kind
        {
            if path.is_empty() {
                return Err(StudioError::BadMedia("a clip needs a file".into()));
            }
            if end_at_us.is_some_and(|e| e <= *start_at_us) {
                return Err(StudioError::BadMedia(
                    "a clip must end after it starts".into(),
                ));
            }
            if !(0.0..=1.5).contains(volume) {
                return Err(StudioError::BadMedia("volume is 0 to 1.5".into()));
            }
        }
        Ok(())
    }

    /// Add a source with no scene yet (put it in a scene, or a layout slot, afterwards).
    pub fn add_source(&mut self, source: Source) -> Result<(), StudioError> {
        self.check_new_source(&source)?;
        self.project.sources.push(source);
        Ok(())
    }

    /// Add a source that arrived while the show runs (a phone or iPad camera, a window) together
    /// with a full-canvas scene over it, and return the scene's id (the source id, made unique
    /// among scene ids). The scene shows up in the state like any other.
    pub fn add_source_scene(
        &mut self,
        source: Source,
        scene_name: &str,
    ) -> Result<Id, StudioError> {
        self.check_new_source(&source)?;
        let mut id = source.id.clone();
        let mut n = 2;
        while self.project.scenes.iter().any(|s| s.id == id) {
            id = format!("{}-{n}", source.id);
            n += 1;
        }
        self.project.scenes.push(Scene {
            id: id.clone(),
            name: scene_name.into(),
            layers: vec![Layer::full(&source.id)],
        });
        self.project.sources.push(source);
        Ok(id)
    }

    /// Remove a source added with [`Studio::add_source_scene`] and the scenes that show only it.
    /// Refused while any of those scenes is on program, in preview, mid-transition or the
    /// standby return, or while a scene that shows other things also uses the source.
    pub fn remove_source(&mut self, source: &str) -> Result<(), StudioError> {
        if !self.project.sources.iter().any(|s| s.id == source) {
            return Err(StudioError::UnknownSource(source.into()));
        }
        let only_it = |sc: &Scene| sc.layers.len() == 1 && sc.layers[0].source == source;
        let mine: Vec<Id> = self
            .project
            .scenes
            .iter()
            .filter(|s| only_it(s))
            .map(|s| s.id.clone())
            .collect();
        let shared = self
            .project
            .scenes
            .iter()
            .any(|s| !only_it(s) && s.layers.iter().any(|l| l.source == source));
        let in_slot = self
            .project
            .scene_layouts
            .iter()
            .any(|(sc, u)| !mine.contains(sc) && u.slots.values().any(|v| v == source));
        let live = |o: &Option<Id>| o.as_ref().is_some_and(|i| mine.contains(i));
        let moving = self.active.as_ref().is_some_and(|a| {
            mine.contains(&a.to) || a.from.as_ref().is_some_and(|f| mine.contains(f))
        });
        if shared
            || in_slot
            || live(&self.program)
            || live(&self.preview)
            || live(&self.standby_return)
            || moving
        {
            return Err(StudioError::SourceInUse(source.into()));
        }
        self.project.scenes.retain(|s| !mine.contains(&s.id));
        self.project.sources.retain(|s| s.id != source);
        self.project.orientations.remove(source);
        for f in self.project.output_formats.values_mut() {
            if matches!(&f.crop, crate::outformat::Crop::FollowSource { id } if id == source) {
                f.crop = crate::outformat::Crop::Center;
            }
        }
        self.clips.remove(source);
        self.retire.retain(|(c, _)| c != source);
        // cues that switched to a removed scene lose that action; the rest of the cue stays
        let mut rundown = self.runner.rundown().clone();
        for cue in &mut rundown.cues {
            cue.actions.retain(|a| match a {
                crate::rundown::CueAction::Scene { scene, .. } => !mine.contains(scene),
                crate::rundown::CueAction::Layout {
                    scene: Some(scene), ..
                } => !mine.contains(scene),
                crate::rundown::CueAction::Media { clip, .. } => clip != source,
                _ => true,
            });
        }
        self.project.rundown = rundown.clone();
        self.runner.set_rundown(rundown);
        for id in &mine {
            self.project.scene_layouts.remove(id);
            self.live_layouts.remove(id);
        }
        self.drop_scene_layout_copies(&mine);
        self.drop_stage_overlays(self.last_now, &mine);
        Ok(())
    }

    /// Scenes that are gone take their own copies of a layout (named for them) with them, unless something else still uses one.
    fn drop_scene_layout_copies(&mut self, scenes: &[Id]) {
        let used: Vec<Id> = self
            .project
            .scene_layouts
            .values()
            .map(|u| u.layout.clone())
            .chain(self.runner.rundown().cues.iter().flat_map(|c| {
                c.actions.iter().filter_map(|a| match a {
                    crate::rundown::CueAction::Layout { layout, .. } => Some(layout.clone()),
                    _ => None,
                })
            }))
            .chain(self.live_layouts.values().map(|l| l.layout.clone()))
            .collect();
        self.project.layouts.retain(|l| {
            used.contains(&l.id)
                || !scenes
                    .iter()
                    .any(|sc| scene_copy_name(&l.name, sc, sc).is_some())
        });
    }

    /// A stage that is gone takes its own titles and overlays with it; the ones shown on every
    /// stage stay. Cues that showed or hid a removed one lose that action.
    fn drop_stage_overlays(&mut self, now: Micros, scenes: &[Id]) {
        let gone: Vec<Id> = self
            .project
            .overlays
            .iter()
            .filter(|o| o.scene.as_ref().is_some_and(|s| scenes.contains(s)))
            .map(|o| o.id.clone())
            .collect();
        if gone.is_empty() {
            return;
        }
        self.project.overlays.retain(|o| !gone.contains(&o.id));
        for id in &gone {
            if self.overlays_rt.remove(id).is_some() {
                self.note_overlay(now, id, crate::edit::OverlayOp::Hide);
            }
            self.note_overlay(now, id, crate::edit::OverlayOp::Clear);
        }
        let mut rundown = self.runner.rundown().clone();
        for cue in &mut rundown.cues {
            cue.actions.retain(
                |x| !matches!(x, CueAction::Overlay { overlay, .. } if gone.contains(overlay)),
            );
        }
        self.project.rundown = rundown.clone();
        self.runner.set_rundown(rundown);
    }

    /// `scene_duplicate`: a copy of a stage (its layers, its layout and who fills it) with its own
    /// titles and overlays copied for the copy; the ones shown on every stage are not copied.
    pub fn duplicate_scene(
        &mut self,
        now: Micros,
        scene: &str,
        name: Option<&str>,
    ) -> Result<Id, StudioError> {
        let src = self
            .project
            .scene(scene)
            .cloned()
            .ok_or_else(|| StudioError::UnknownScene(scene.into()))?;
        let base = format!("{scene}-copy");
        let mut id = base.clone();
        let mut n = 2;
        while self.project.scenes.iter().any(|s| s.id == id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        let new_name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map_or_else(|| format!("{} copy", src.name), String::from);
        self.project.scenes.push(Scene {
            id: id.clone(),
            name: new_name,
            layers: src.layers.clone(),
        });
        if let Some(mut u) = self.project.scene_layouts.get(scene).cloned() {
            // A layout the person changed on this scene is this scene's own copy (named for it): the duplicate gets a copy of its
            // own, so changing one never changes the other.
            if let Some(own) = self.project.layout(&u.layout) {
                if let Some(name) = scene_copy_name(&own.name, scene, &id) {
                    let new_id = (1..)
                        .map(|n| format!("custom-{n}"))
                        .find(|c| self.project.layout(c).is_none())
                        .expect("an unused id exists");
                    self.project.layouts.push(layout::Layout {
                        id: new_id.clone(),
                        name,
                        tiles: own.tiles,
                    });
                    u.layout = new_id;
                }
            }
            self.project.scene_layouts.insert(id.clone(), u);
        }
        let owned: Vec<crate::overlay::Overlay> = self
            .project
            .overlays
            .iter()
            .filter(|o| o.scene.as_deref() == Some(scene))
            .cloned()
            .collect();
        for mut o in owned {
            let base = o.id.clone();
            let mut oid = format!("{base}-2");
            let mut k = 3;
            while self.project.overlays.iter().any(|x| x.id == oid) {
                oid = format!("{base}-{k}");
                k += 1;
            }
            o.id = oid.clone();
            o.scene = Some(id.clone());
            self.project.overlays.push(o.clone());
            self.note_overlay(now, &oid, crate::edit::OverlayOp::Set { def: o });
        }
        Ok(id)
    }

    /// `scene_delete`: remove a stage and the titles and overlays that belong to it. Refused while
    /// the stage is on air, in preview, mid-transition or the standby return.
    pub fn delete_scene(&mut self, now: Micros, scene: &str) -> Result<(), StudioError> {
        self.has_scene(scene)?;
        let is = |o: &Option<Id>| o.as_deref() == Some(scene);
        let moving = self
            .active
            .as_ref()
            .is_some_and(|a| a.to == scene || a.from.as_deref() == Some(scene));
        if is(&self.program) || is(&self.preview) || is(&self.standby_return) || moving {
            return Err(StudioError::SceneInUse(scene.into()));
        }
        self.project.scenes.retain(|s| s.id != scene);
        self.project.scene_layouts.remove(scene);
        self.live_layouts.remove(scene);
        let mut rundown = self.runner.rundown().clone();
        for cue in &mut rundown.cues {
            cue.actions.retain(|a| {
                !matches!(a, crate::rundown::CueAction::Scene { scene: s, .. } if s == scene)
                    && !matches!(a, crate::rundown::CueAction::Layout { scene: Some(s), .. } if s == scene)
            });
        }
        self.drop_scene_layout_copies(&[scene.to_string()]);
        self.project.rundown = rundown.clone();
        self.runner.set_rundown(rundown);
        self.drop_stage_overlays(now, &[scene.to_string()]);
        Ok(())
    }

    /// `source_add {id, name?, kind?, scene?, scene_name?}`: `kind` is a source kind in its JSON
    /// form (`{"type":"phone","peer":"p1"}`; a phone when absent), `scene` (true when absent) also makes
    /// a full-canvas scene over it.
    fn source_add_press(&mut self, a: &Value) -> Result<(), String> {
        let id = a
            .get("id")
            .and_then(Value::as_str)
            .filter(|i| !i.is_empty())
            .ok_or("'source_add' needs an id")?
            .to_string();
        let name = a
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_string();
        let kind = match a.get("kind") {
            Some(k) => serde_json::from_value(k.clone()).map_err(|e| format!("bad kind: {e}"))?,
            None => crate::scene::SourceKind::Phone { peer: id.clone() },
        };
        let source = Source {
            id,
            name: name.clone(),
            kind,
        };
        if a.get("scene").and_then(Value::as_bool).unwrap_or(true) {
            let sn = a.get("scene_name").and_then(Value::as_str).unwrap_or(&name);
            // A source that is here with no scene showing it (its scene is gone, the source stayed) is switched on again: it gets
            // its scene back, so a camera that is on is never one with nothing to put on air.
            let shown = |p: &Project, id: &str| {
                p.scenes
                    .iter()
                    .any(|sc| sc.layers.iter().any(|l| l.source == id))
            };
            if self.project.sources.iter().any(|s| s.id == source.id)
                && !shown(&self.project, &source.id)
            {
                let mut id = source.id.clone();
                let mut n = 2;
                while self.project.scenes.iter().any(|s| s.id == id) {
                    id = format!("{}-{n}", source.id);
                    n += 1;
                }
                self.project.scenes.push(Scene {
                    id,
                    name: sn.into(),
                    layers: vec![Layer::full(&source.id)],
                });
                return Ok(());
            }
            self.add_source_scene(source, sn)
                .map(|_| ())
                .map_err(|e| e.to_string())
        } else {
            self.add_source(source).map_err(|e| e.to_string())
        }
    }

    /// Replace this project with a saved one whose sources are all here already; see `project_apply`.
    pub fn apply_project(&mut self, now: Micros, mut saved: Project) -> Result<(), String> {
        if let Some(missing) = saved
            .sources
            .iter()
            .find(|s| !self.project.sources.iter().any(|h| h.id == s.id))
        {
            return Err(format!("the source '{}' is not here yet", missing.id));
        }
        // A source that is here keeps the feed it has now; one that is not in the saved project goes.
        saved.sources = self
            .project
            .sources
            .iter()
            .filter(|h| {
                saved.sources.iter().any(|s| s.id == h.id)
                    || h.id == "pause_card"
                    || h.id == "visualizer"
            })
            .cloned()
            .collect();
        saved.add_builtin_scenes();
        if let Some(p) = saved.problems().into_iter().next() {
            return Err(format!("this project does not fit: {p}"));
        }
        self.transition = saved.default_transition.clone();
        self.runner = Runner::new(saved.rundown.clone());
        self.project = saved;
        self.overlays_rt.clear();
        self.bug_rt.clear();
        self.live_layouts.clear();
        self.rundown_undo.clear();
        self.rundown_redo.clear();
        self.open_show = None;
        self.active_preset = None;
        // On air: the first scene the person can see.
        let first = self
            .project
            .scenes
            .iter()
            .find(|s| !s.id.starts_with("builtin") && s.id != "pause-card" && s.id != "audio-only")
            .map(|s| s.id.clone());
        if let Some(first) = first {
            self.preview = Some(first);
            self.cut(now, Origin::Manual).map_err(|e| e.to_string())?;
            self.preview = self.program.clone();
        }
        Ok(())
    }

    /// `source_orient {source, turn_deg? | turn_by?, mirror? (bool | "toggle"), crop? {left, top,
    /// right, bottom}, reset?}`: how the source's picture is stood up before layout.
    fn source_orient_press(&mut self, a: &Value) -> Result<(), String> {
        let id = a
            .get("source")
            .or_else(|| a.get("id"))
            .and_then(Value::as_str)
            .ok_or("'source_orient' needs a source")?;
        if !self.project.sources.iter().any(|s| s.id == id) {
            return Err(format!("unknown source '{id}'"));
        }
        let mut o = self
            .project
            .orientations
            .get(id)
            .copied()
            .unwrap_or_default();
        if a.get("reset").and_then(Value::as_bool).unwrap_or(false) {
            o = Default::default();
        }
        let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).map(|x| x as f32);
        if let Some(d) = num(a, "turn_deg") {
            o.turn_deg = d;
        }
        if let Some(d) = num(a, "turn_by") {
            o.turn_deg += d;
        }
        if !o.turn_deg.is_finite() {
            return Err("turn_deg must be a number".into());
        }
        o.turn_deg = o.turn_deg.rem_euclid(360.0);
        match a.get("mirror") {
            Some(Value::Bool(b)) => o.mirror = *b,
            Some(Value::String(s)) if s == "toggle" => o.mirror = !o.mirror,
            _ => {}
        }
        if let Some(c) = a.get("crop") {
            let mut k = o.crop;
            for (name, slot) in [
                ("left", &mut k.left),
                ("top", &mut k.top),
                ("right", &mut k.right),
                ("bottom", &mut k.bottom),
            ] {
                if let Some(x) = num(c, name) {
                    *slot = x.clamp(0.0, 0.9);
                }
            }
            // Always leave at least a tenth of the picture.
            if k.left + k.right > 0.9 || k.top + k.bottom > 0.9 {
                return Err("the crop leaves too little of the picture".into());
            }
            o.crop = k;
        }
        if o.is_default() {
            self.project.orientations.remove(id);
        } else {
            self.project.orientations.insert(id.to_string(), o);
        }
        Ok(())
    }

    pub fn on_standby(&self) -> bool {
        self.on_standby
    }
    pub fn recording(&self) -> bool {
        self.recording.is_some()
    }
    /// How long the recording in progress is at show time `now`, paused time left out.
    pub fn recording_elapsed(&self, now: Micros) -> Option<Micros> {
        self.recording.as_ref().map(|r| r.at(now))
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

    /// The layout a scene shows now (live changes first, then the project's own), if any.
    pub fn current_layout(&self, scene: &str) -> Option<&Id> {
        self.live_layouts
            .get(scene)
            .map(|l| &l.layout)
            .or_else(|| self.project.scene_layouts.get(scene).map(|u| &u.layout))
    }

    /// What to draw for a scene at `now`: its layout's tiles (moving, if a change is in progress),
    /// or its plain layers when it has no layout. The compositor calls this in place of reading
    /// `scene.layers`.
    pub fn scene_tiles(&self, scene: &str, now: Micros) -> Vec<TileLayer> {
        let mut tiles = self.scene_tiles_unmarked(scene, now);
        for t in &mut tiles {
            t.speaking = self.speaking.contains(&t.slot);
        }
        tiles
    }

    fn scene_tiles_unmarked(&self, scene: &str, now: Micros) -> Vec<TileLayer> {
        let Some(s) = self.project.scene(scene) else {
            return vec![];
        };
        let plain = || {
            s.layers
                .iter()
                .enumerate()
                .map(|(i, l)| TileLayer::plain(l, i as i32))
                .collect()
        };
        let Some(slots) = self.project.scene_layouts.get(scene).map(|u| &u.slots) else {
            return plain();
        };
        let resolve = |id: &str| {
            self.project
                .layout(id)
                .map(|l| l.resolve(slots))
                .unwrap_or_default()
        };
        match self.live_layouts.get(scene) {
            Some(l) => layout::frame(
                &l.from,
                &resolve(&l.layout),
                now.saturating_sub(l.since),
                &l.mv,
            ),
            None => match self.project.scene_layouts.get(scene) {
                Some(u) => resolve(&u.layout),
                None => plain(),
            },
        }
    }

    /// Progress (0..1) of a layout move on the scene, if one is in progress.
    pub fn layout_progress(&self, scene: &str, now: Micros) -> Option<f32> {
        let l = self.live_layouts.get(scene)?;
        let done = l.mv.duration_us == 0 || now.saturating_sub(l.since) >= l.mv.duration_us;
        (!done).then(|| now.saturating_sub(l.since) as f32 / l.mv.duration_us as f32)
    }

    /// Switch a scene (the program's, when `scene` is `None`) to a layout, moving the tiles.
    pub fn set_layout(
        &mut self,
        now: Micros,
        scene: Option<&str>,
        layout: &str,
        mv: Option<LayoutMove>,
        origin: Origin,
    ) -> Result<(), StudioError> {
        let scene: Id = match scene {
            Some(s) => s.into(),
            None => self
                .program
                .clone()
                .ok_or_else(|| StudioError::UnknownScene("(nothing on air)".into()))?,
        };
        self.has_scene(&scene)?;
        if self.project.layout(layout).is_none() {
            return Err(StudioError::UnknownLayout(layout.into()));
        }
        if !self.project.scene_layouts.contains_key(&scene) {
            return Err(StudioError::NoSlots(scene));
        }
        if self.current_layout(&scene).map(String::as_str) == Some(layout) {
            return Ok(());
        }
        let mv = mv.unwrap_or(self.layout_move);
        let from = self.scene_tiles(&scene, now);
        self.live_layouts.insert(
            scene.clone(),
            LiveLayout {
                layout: layout.into(),
                from,
                since: now,
                mv,
            },
        );
        if let Some(rec) = &mut self.recording {
            let at = rec.at(now);
            let _ = rec.edit.record_layout(LayoutEvent {
                at,
                scene,
                layout: layout.into(),
                duration_us: mv.duration_us,
                easing: mv.easing,
                origin,
            });
        }
        Ok(())
    }

    /// What a layout press does. With `slots` (slot -> source) the layout and the sources for its
    /// positions are applied together. Without them, the scene keeps the sources it already has in
    /// its slots, and any position of the layout still empty is filled, in this order: the
    /// sources the scene shows now (its layers, bottom first), then the other sources of the
    /// project (in the order they were added), each used once. Fewer sources than positions
    /// leaves the last positions empty (they draw nothing). Refused (`layout_nothing_to_show`)
    /// only when the project has no source at all.
    pub fn apply_layout(
        &mut self,
        now: Micros,
        scene: Option<&str>,
        layout: &str,
        slots: Option<BTreeMap<Id, Id>>,
        origin: Origin,
    ) -> Result<(), StudioError> {
        let scene: Id = match scene {
            Some(s) => s.into(),
            None => self
                .program
                .clone()
                .ok_or_else(|| StudioError::UnknownScene("(nothing on air)".into()))?,
        };
        self.has_scene(&scene)?;
        let lay = self
            .project
            .layout(layout)
            .ok_or_else(|| StudioError::UnknownLayout(layout.into()))?;
        let mut wanted: Vec<Id> = Vec::new();
        for t in &lay.tiles {
            if !wanted.contains(&t.slot) {
                wanted.push(t.slot.clone());
            }
        }
        if let Some(given) = slots {
            for src in given.values() {
                if !self.project.sources.iter().any(|s| &s.id == src) {
                    return Err(StudioError::UnknownSource(src.clone()));
                }
            }
            return self.set_layout_slots(now, &scene, layout, given, None, origin);
        }
        let mut slots = self
            .project
            .scene_layouts
            .get(&scene)
            .map(|u| u.slots.clone())
            .unwrap_or_default();
        if wanted.iter().all(|w| slots.contains_key(w)) {
            return self.set_layout(now, Some(&scene), layout, None, origin);
        }
        let mut pool: Vec<Id> = Vec::new();
        if let Some(sc) = self.project.scene(&scene) {
            pool.extend(sc.layers.iter().map(|l| l.source.clone()));
        }
        pool.extend(self.project.sources.iter().map(|s| s.id.clone()));
        let mut unused: Vec<Id> = Vec::new();
        for id in pool {
            if !slots.values().any(|v| *v == id) && !unused.contains(&id) {
                unused.push(id);
            }
        }
        let mut unused = unused.into_iter();
        for w in wanted {
            if let std::collections::btree_map::Entry::Vacant(e) = slots.entry(w) {
                if let Some(src) = unused.next() {
                    e.insert(src);
                }
            }
        }
        if slots.is_empty() {
            return Err(StudioError::NothingToShow(scene));
        }
        self.set_layout_slots(now, &scene, layout, slots, None, origin)
    }

    /// Switch a scene to a layout and, in the same move, change which source fills which slot (a
    /// guest joined, a different speaker became the large tile). Tiles whose slot keeps its
    /// source glide; others fade. Does nothing when both the layout and the slots are unchanged.
    pub fn set_layout_slots(
        &mut self,
        now: Micros,
        scene: &str,
        layout: &str,
        slots: BTreeMap<Id, Id>,
        mv: Option<LayoutMove>,
        origin: Origin,
    ) -> Result<(), StudioError> {
        self.has_scene(scene)?;
        if self.project.layout(layout).is_none() {
            return Err(StudioError::UnknownLayout(layout.into()));
        }
        let same_slots = self
            .project
            .scene_layouts
            .get(scene)
            .is_some_and(|u| u.slots == slots);
        if same_slots && self.current_layout(scene).map(String::as_str) == Some(layout) {
            return Ok(());
        }
        let mv = mv.unwrap_or(self.layout_move);
        let from = self.scene_tiles(scene, now);
        let start = self
            .project
            .scene_layouts
            .get(scene)
            .map_or_else(|| layout.to_string(), |u| u.layout.clone());
        self.project.scene_layouts.insert(
            scene.into(),
            LayoutUse {
                layout: start,
                slots,
            },
        );
        self.live_layouts.insert(
            scene.into(),
            LiveLayout {
                layout: layout.into(),
                from,
                since: now,
                mv,
            },
        );
        if let Some(rec) = &mut self.recording {
            let at = rec.at(now);
            let _ = rec.edit.record_layout(LayoutEvent {
                at,
                scene: scene.into(),
                layout: layout.into(),
                duration_us: mv.duration_us,
                easing: mv.easing,
                origin,
            });
        }
        Ok(())
    }

    /// Fill a scene's slots (and pick its starting layout) in the project.
    pub fn assign_layout(&mut self, scene: &str, use_: LayoutUse) -> Result<(), StudioError> {
        self.has_scene(scene)?;
        if self.project.layout(&use_.layout).is_none() {
            return Err(StudioError::UnknownLayout(use_.layout));
        }
        self.project.scene_layouts.insert(scene.into(), use_);
        self.live_layouts.remove(scene);
        Ok(())
    }

    /// Tell the studio a slot's person started or stopped speaking (from the voice-activity
    /// detectors), for the highlight on tiles that ask for it. Recorded in the edit list.
    pub fn set_speaking(&mut self, now: Micros, slot: &str, on: bool) {
        let was = self.speaking.iter().any(|s| s == slot);
        if was == on {
            return;
        }
        if on {
            self.speaking.push(slot.into());
        } else {
            self.speaking.retain(|s| s != slot);
        }
        if let Some(rec) = &mut self.recording {
            let at = rec.at(now);
            rec.edit.record_speaking(SpeakingEvent {
                at,
                slot: slot.into(),
                speaking: on,
            });
        }
    }

    /// Commands for the slides engine and other outside parts that cues fired since the last call.
    pub fn take_host_cues(&mut self) -> Vec<HostCue> {
        std::mem::take(&mut self.host_cues)
    }

    /// The layout editor's changes to the project (see the protocol doc, "Layouts").
    fn edit_layouts(&mut self, id: &str, arg: &Value) -> Result<(), String> {
        let text = |k: &str| arg.get(k).and_then(Value::as_str);
        match id {
            "layout_save" => {
                let name = text("name")
                    .filter(|n| !n.trim().is_empty())
                    .ok_or("a layout needs a name")?;
                let tiles = arg
                    .get("tiles")
                    .and_then(Value::as_array)
                    .ok_or("a layout needs tiles")?
                    .iter()
                    .map(layout::Tile::from_wire)
                    .collect::<Result<Vec<_>, _>>()?;
                let existing = text("id");
                let new_id = match existing {
                    Some(i) => {
                        if !self.project.layouts.iter().any(|l| l.id == i) {
                            return Err(format!("'{i}' is not a custom layout of this project"));
                        }
                        i.to_string()
                    }
                    None => (1..)
                        .map(|n| format!("custom-{n}"))
                        .find(|c| self.project.layout(c).is_none())
                        .expect("an unused id exists"),
                };
                let l = layout::Layout {
                    id: new_id.clone(),
                    name: name.into(),
                    tiles,
                };
                if let Some(p) = l.problems().into_iter().next() {
                    return Err(p);
                }
                match self.project.layouts.iter_mut().find(|x| x.id == new_id) {
                    Some(slot) => *slot = l,
                    None => self.project.layouts.push(l),
                }
                Ok(())
            }
            "layout_delete" => {
                let i = text("id").ok_or("say which layout")?;
                if !self.project.layouts.iter().any(|l| l.id == i) {
                    return Err("only the project's own layouts can be deleted".into());
                }
                if let Some((scene, _)) = self
                    .project
                    .scene_layouts
                    .iter()
                    .find(|(_, u)| u.layout == i)
                {
                    return Err(format!("scene '{scene}' still uses it"));
                }
                if self.live_layouts.values().any(|l| l.layout == i) {
                    return Err("it is on screen".into());
                }
                self.project.layouts.retain(|l| l.id != i);
                Ok(())
            }
            "layout_assign" => {
                let scene = text("scene").ok_or("say which scene")?;
                let slot = text("slot").ok_or("say which slot")?;
                self.has_scene(scene).map_err(|e| e.to_string())?;
                match arg.get("source") {
                    Some(Value::String(src)) => {
                        if !self.project.sources.iter().any(|s| &s.id == src) {
                            return Err(format!("no source called '{src}'"));
                        }
                        self.project
                            .scene_layouts
                            .entry(scene.into())
                            .or_insert_with(|| LayoutUse {
                                layout: "full-content".into(),
                                slots: BTreeMap::new(),
                            })
                            .slots
                            .insert(slot.into(), src.clone());
                    }
                    Some(Value::Null) | None => {
                        if let Some(u) = self.project.scene_layouts.get_mut(scene) {
                            u.slots.remove(slot);
                        }
                    }
                    Some(_) => return Err("source is a source id or null".into()),
                }
                Ok(())
            }
            "layout_clear" => {
                let scene = text("scene").ok_or("say which scene")?;
                self.has_scene(scene).map_err(|e| e.to_string())?;
                self.project.scene_layouts.remove(scene);
                self.live_layouts.remove(scene);
                Ok(())
            }
            _ => {
                // cue_layout
                let index = arg
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or("say which cue (index)")? as usize;
                let want = match arg.get("layout") {
                    Some(Value::String(l)) => {
                        if self.project.layout(l).is_none() {
                            return Err(format!("no layout called '{l}'"));
                        }
                        Some(l.clone())
                    }
                    Some(Value::Null) | None => None,
                    Some(_) => return Err("layout is a layout id or null".into()),
                };
                if index >= self.project.rundown.cues.len() {
                    return Err("no such step".into());
                }
                self.edit_rundown(|r| {
                    let cue = &mut r.cues[index];
                    cue.actions
                        .retain(|a| !matches!(a, CueAction::Layout { .. }));
                    if let Some(layout) = want {
                        cue.actions.push(CueAction::Layout {
                            scene: None,
                            layout,
                            motion: None,
                        });
                    }
                    Ok(())
                })
            }
        }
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
        let old_program = self.program.clone();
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
            let at = rec.at(now);
            // A switch before the recording's first millisecond is the same instant.
            let _ = rec.edit.record(EditEvent {
                at,
                scene: scene.into(),
                source,
                transition: transition.clone(),
                origin,
            });
        }
        self.media_on_switch(now, old_program.as_deref(), scene, &transition);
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
        for (id, rt) in &self.clips {
            let Ok(p) = self.media_params(id) else {
                continue;
            };
            let position_us = rt.position(&p, now);
            let op = match rt.state {
                ClipState::Playing => crate::edit::MediaOp::Play { position_us },
                ClipState::Paused | ClipState::Preparing => {
                    crate::edit::MediaOp::Pause { position_us }
                }
                ClipState::Ended => crate::edit::MediaOp::Ended { position_us },
                ClipState::Idle | ClipState::Error => continue,
            };
            edit.record_media(crate::edit::MediaEvent {
                at: 0,
                clip: id.clone(),
                op,
            });
        }
        for o in &self.project.overlays {
            edit.record_overlay(crate::edit::OverlayEvent {
                at: 0,
                overlay: o.id.clone(),
                op: crate::edit::OverlayOp::Set { def: o.clone() },
            });
            if self.overlay_on(&o.id) {
                edit.record_overlay(crate::edit::OverlayEvent {
                    at: 0,
                    overlay: o.id.clone(),
                    op: crate::edit::OverlayOp::Show,
                });
            }
        }
        for m in &self.project.bug.marks {
            edit.record_bug(crate::edit::BugEvent {
                at: 0,
                mark: m.id.clone(),
                op: crate::edit::BugOp::Set { def: m.clone() },
            });
        }
        self.recording = Some(Recording {
            started_at: now,
            edit,
            paused_since: None,
            paused_total: 0,
        });
        self.last_edit = None;
        Ok(())
    }

    /// Stop recording; returns the edit list and the recording's length.
    pub fn stop_recording(&mut self, now: Micros) -> Result<(EditList, Micros), StudioError> {
        let rec = self.recording.take().ok_or(StudioError::NotRecording)?;
        self.last_edit = Some(rec.edit.clone());
        let len = rec.at(now);
        Ok((rec.edit, len))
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
        let mut p = TitlePlayer::new(t, values.clone());
        p.show(now);
        self.titles.retain(|x| x.template != template);
        if let Some(rec) = &mut self.recording {
            let at = rec.at(now);
            rec.edit.record_title(crate::edit::TitleEvent {
                at,
                template: template.into(),
                values,
                shown: true,
            });
        }
        self.titles.push(p);
        Ok(())
    }

    pub fn hide_titles(&mut self, now: Micros) {
        for t in &mut self.titles {
            t.hide(now);
        }
        if let Some(rec) = &mut self.recording {
            if !self.titles.is_empty() {
                let at = rec.at(now);
                rec.edit.record_title(crate::edit::TitleEvent {
                    at,
                    template: String::new(),
                    values: Default::default(),
                    shown: false,
                });
            }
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
            CueAction::Slides { action } => {
                if self.host_cues.len() >= 1024 {
                    self.host_cues.remove(0);
                }
                self.host_cues.push(HostCue {
                    at: now,
                    target: "slides".into(),
                    payload: action.clone(),
                    origin,
                });
                Ok(())
            }
            CueAction::Layout {
                scene,
                layout,
                motion,
            } => self.set_layout(now, scene.as_deref(), layout, *motion, origin),
            CueAction::Standby => self.standby(now, origin),
            CueAction::Resume => self.resume(now, origin),
            CueAction::Record { on: true } => self.start_recording(now),
            CueAction::Record { on: false } => self.stop_recording(now).map(|_| ()),
            CueAction::Host { target, action } => {
                if self.host_cues.len() >= 1024 {
                    self.host_cues.remove(0);
                }
                self.host_cues.push(HostCue {
                    at: now,
                    target: target.clone(),
                    payload: action.clone(),
                    origin,
                });
                Ok(())
            }
            CueAction::Overlay { overlay, on } => {
                if *on {
                    self.overlay_show(now, overlay)
                } else {
                    self.overlay_hide(now, Some(overlay))
                }
            }
            CueAction::Bug { mark, on } => self.bug_enable(now, mark.as_deref(), Some(*on)),
            CueAction::Media { clip, command } => self.media_command(now, clip, command),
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
        self.last_now = now;
        for f in self.runner.tick(now) {
            self.run(now, Some(f))?;
        }
        self.media_tick(now)?;
        self.overlay_tick(now);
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
        controls.push(Control::new("go", "Next step").disabled(self.runner.next().is_none()));
        controls.push(Control::new("back", "Previous step"));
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
        controls.push(
            Control::new("rundown_undo", "Undo rundown edit")
                .disabled(self.rundown_undo.is_empty()),
        );
        controls.push(
            Control::new("rundown_redo", "Redo rundown edit")
                .disabled(self.rundown_redo.is_empty()),
        );
        controls.push(
            Control::new(
                "pause",
                if self.paused.is_some() {
                    "Resume"
                } else {
                    "Pause"
                },
            )
            .active(self.paused.is_some()),
        );
        let any_bug = p.bug.marks.iter().any(|m| m.enabled);
        controls.push(
            Control::new("bug_enable", if any_bug { "Hide bug" } else { "Show bug" })
                .active(any_bug)
                .disabled(p.bug.marks.is_empty()),
        );
        let has_clips = p
            .sources
            .iter()
            .any(|s| matches!(s.kind, crate::scene::SourceKind::Media { .. }));
        let playing = self.clips.values().any(|c| c.state == ClipState::Playing);
        controls.push(
            Control::new(
                "media_toggle",
                if playing { "Pause clip" } else { "Play clip" },
            )
            .active(playing)
            .disabled(!has_clips),
        );
        controls.push(Control::new("media_restart", "Restart clip").disabled(!has_clips));
        controls.push(Control::new("media_stop", "Stop clip").disabled(!has_clips));
        controls.push(Control::new("title_off", "Hide titles").disabled(self.titles.is_empty()));
        for t in &p.titles {
            controls.push(Control::new(format!("title:{}", t.id), t.name.clone()));
        }
        let mut items: Vec<Value> = p
            .scenes
            .iter()
            .map(|s| json!({"kind": "scene", "id": s.id, "name": s.name, "program": self.program.as_deref() == Some(&s.id), "preview": self.preview.as_deref() == Some(&s.id), "hidden": self.scene_hidden(&s.id)}))
            .collect();
        let cur = self
            .program
            .as_deref()
            .and_then(|p| self.current_layout(p))
            .cloned();
        let mut seen: Vec<String> = vec![];
        // Built-in presets first, then the project's own, so a newly saved layout is the last item.
        let builtin = layout::presets::all();
        let all = builtin
            .iter()
            .map(|l| (l, false))
            .chain(p.layouts.iter().map(|l| (l, true)));
        for (l, custom) in all {
            if custom && builtin.iter().any(|b| b.id == l.id) {
                continue;
            }
            if !seen.contains(&l.id) {
                items.push(json!({
                    "kind": "layout", "id": l.id, "name": l.name, "custom": custom,
                    "active": cur.as_deref() == Some(l.id.as_str()),
                    "tiles": l.tiles.iter().map(layout::Tile::to_wire).collect::<Vec<_>>(),
                }));
                seen.push(l.id.clone());
            }
        }
        for (scene, u) in &p.scene_layouts {
            items.push(json!({"kind": "scene_layout", "scene": scene, "layout": u.layout, "slots": u.slots}));
        }
        {
            let mut shows: Vec<&crate::show::Show> = p.shows.iter().collect();
            shows.sort_by_key(|s| s.starts_at.unwrap_or(i64::MAX));
            for sh in shows {
                let upcoming = self.wall.map(|w| {
                    sh.starts_at
                        .is_none_or(|t| t + i64::from(sh.duration_min.unwrap_or(60)) * 60 >= w)
                });
                items.push(json!({
                    "kind": "show", "id": sh.id, "title": sh.title, "description": sh.description,
                    "starts_at": sh.starts_at, "duration_min": sh.duration_min,
                    "destinations": sh.destinations, "thumbnail": sh.thumbnail,
                    "preset": sh.preset, "notes": sh.notes,
                    "open": self.open_show.as_deref() == Some(sh.id.as_str()),
                    "upcoming": upcoming,
                }));
            }
            for (pid, pr) in &p.presets {
                items.push(json!({
                    "kind": "preset", "id": pid, "name": pr.name, "scenes": pr.scenes.len(),
                    "cues": pr.rundown.cues.len(),
                    "active": self.active_preset.as_deref() == Some(pid.as_str()),
                }));
            }
            items.push(json!({"kind": "visualizer", "style": p.visualizer}));
            items.push(json!({
                "kind": "pause_card", "message": p.pause.card.message, "logo": p.pause.card.logo,
                "countdown_to_us": self.pause_countdown_to,
            }));
            items.push(json!({
                "kind": "pause", "paused": self.paused.is_some(),
                "scene": p.pause.scene,
                "recording": serde_json::to_value(p.pause.recording).unwrap_or(Value::Null),
                "recording_paused": self.paused.as_ref().is_some_and(|x| x.recording_paused),
            }));
            let checks = self.preflight();
            let ready = !checks
                .iter()
                .any(|c| c.status == crate::show::CheckStatus::Fail);
            items.push(json!({
                "kind": "preflight", "ready": ready, "known": self.preflight_inputs.is_some(),
                "checks": checks,
            }));
        }
        for (name, r) in &p.rundowns {
            items.push(json!({
                "kind": "rundown", "name": name, "cues": r.cues.len(),
                "active": p.rundown_name.as_deref() == Some(name.as_str()),
            }));
        }
        for (name, f) in &p.output_formats {
            items.push(json!({
                "kind": "output_format", "output": name, "width": f.width, "height": f.height,
                "preset": f.preset, "crop": f.crop, "follow_speed": f.follow_speed,
            }));
        }
        if let Some(req) = self.thumbnail_request(self.last_now) {
            items.push(json!({
                "kind": "thumbnails", "sources": req.sources, "scenes": req.scenes,
                "max_w": req.max_w, "fps": req.fps, "versions": self.thumb_versions,
            }));
        }
        for pr in &crate::overlay::PRESETS {
            items.push(json!({"kind": "overlay_preset", "id": pr.id, "name": pr.name, "overlay_kind": pr.kind}));
        }
        for o in &p.overlays {
            let on = self.overlay_on(&o.id);
            let draw = self
                .overlay_layers(self.last_now, crate::bug::OutputKind::Preview)
                .into_iter()
                .find(|d| d.overlay.id == o.id);
            items.push(json!({
                "kind": "overlay", "id": o.id, "name": o.name, "overlay_kind": o.kind, "preset": o.preset,
                "fields": o.fields, "image": o.image,
                "anchor": serde_json::to_value(o.anchor).unwrap_or(Value::Null),
                "margin_pct": o.margin_pct, "size_pct": o.size_pct, "opacity": o.opacity,
                "text_color": o.style.text_color, "bg_color": o.style.bg_color, "text_scale": o.style.scale(),
                "anim_in": {"kind": o.anim_in.kind, "duration_ms": o.anim_in.duration_us / 1000},
                "anim_out": {"kind": o.anim_out.kind, "duration_ms": o.anim_out.duration_us / 1000},
                "hold_ms": o.hold_us.map(|h| h / 1000),
                "outputs": serde_json::to_value(o.outputs).unwrap_or(Value::Null),
                "countdown": o.countdown, "ticker": o.ticker,
                // Where the countdown's clock is now: for the Start / Pause / Reset buttons and the time left.
                "countdown_clock": o.countdown.as_ref().map(|c| {
                    let shown_at = self.overlays_rt.get(&o.id).map_or(self.last_now, |r| r.shown_at);
                    let left = crate::overlay::countdown_left(c, c.elapsed(self.last_now, shown_at), self.wall);
                    json!({"running": !matches!(c.state, crate::overlay::CountState::Paused { .. }) && on,
                        "paused": matches!(c.state, crate::overlay::CountState::Paused { .. }),
                        "left_us": left, "at_zero": left == 0})
                }),
                "design": o.design,
                // The stage it belongs to (null: it is on every stage) and whether it shows now.
                "scene": o.scene, "global": o.is_global(),
                "on_stage": self.stage_view(self.last_now).weight(o.scene.as_deref()) > 0.0,
                "x": o.x, "y": o.y,
                "place_box": o.design.as_ref().map(|d| self.title_box(o, d.aspect)),
                "on": on, "alpha": draw.as_ref().map_or(0.0, |d| d.alpha),
                "lines": draw.as_ref().map(|d| d.lines.clone()),
            }));
        }
        items.extend(self.title_items());
        items.extend(self.source_orient_items());
        for g in &self.guests {
            let live = self.guest_live(&g.id);
            let scene = self.guest_scene(&g.id);
            let name = p
                .sources
                .iter()
                .find(|s| s.id == g.id)
                .map_or(g.id.clone(), |s| s.name.clone());
            let status = if g.muted {
                "muted"
            } else if live {
                "live"
            } else if g.admitted {
                "ready"
            } else {
                "waiting"
            };
            items.push(json!({
                "kind": "guest", "id": g.id, "name": name, "status": status,
                "admitted": g.admitted, "muted": g.muted, "live": live,
                "preview": scene.is_some() && self.preview == scene, "scene": scene,
            }));
        }
        {
            let mut cs: Vec<&Comment> = self.comments.iter().collect();
            cs.sort_by_key(|c| !c.pinned);
            for c in cs {
                items.push(json!({
                    "kind": "comment", "id": c.id, "author": c.author, "text": c.text,
                    "platform": c.platform, "at": c.at, "pinned": c.pinned, "hidden": c.hidden,
                    "on_screen": self.comment_on_screen.as_deref() == Some(c.id.as_str()),
                }));
            }
        }
        for m in &p.bug.marks {
            let alpha = self.bug_alpha(m, self.last_now);
            items.push(json!({
                "kind": "bug", "id": m.id, "image": m.image,
                "anchor": serde_json::to_value(m.anchor).unwrap_or(Value::Null),
                "margin_pct": m.margin_pct, "size_pct": m.size_pct, "opacity": m.opacity,
                "fade_in_ms": m.fade_in_us / 1000, "fade_out_ms": m.fade_out_us / 1000,
                "only_while_live": m.only_while_live,
                "outputs": serde_json::to_value(m.outputs).unwrap_or(Value::Null),
                "enabled": m.enabled, "alpha": alpha,
                "visible": alpha > 0.0 && (!m.only_while_live || self.live),
            }));
        }
        if !p.bug.is_empty() {
            items.push(json!({
                "kind": "bug_settings",
                "safe_area": serde_json::to_value(p.bug.safe_area).unwrap_or(Value::Null),
                "live": self.live,
            }));
        }
        for m in &p.media {
            let used = p.sources.iter().any(|s| matches!(&s.kind, crate::scene::SourceKind::Media { path, .. } if *path == m.path));
            if !used {
                items.push(json!({
                    "kind": "media_item", "id": m.id, "name": m.name, "path": m.path,
                    "duration_us": m.duration_us, "size_bytes": m.size_bytes, "has_audio": m.has_audio,
                    "width": m.width, "height": m.height, "thumbnail": m.thumbnail,
                    "in_use": false,
                }));
            }
        }
        for src in &p.sources {
            if let crate::scene::SourceKind::Media {
                path,
                looped,
                on_end,
                audio,
                play_on_take,
                ..
            } = &src.kind
            {
                let v = self.clip_view(&src.id, self.last_now);
                let item = p.media.iter().find(|m| m.path == *path);
                let scene = p
                    .scenes
                    .iter()
                    .find(|sc| sc.layers.len() == 1 && sc.layers[0].source == src.id)
                    .map(|sc| sc.id.clone());
                let ms = |us: Micros| us / 1000;
                items.push(json!({
                    "kind": "clip", "id": src.id, "name": src.name, "path": path,
                    "media": item.map(|m| m.id.clone()),
                    "remove_blocked": self.media_removal_block(&src.id).and_then(|e| e.code()),
                    "durationMs": v.as_ref().map(|v| ms(v.duration_us)),
                    "hasVideo": item.is_none_or(|m| m.width.is_some() || m.height.is_some() || !m.has_audio),
                    "hasAudio": *audio && item.is_none_or(|m| m.has_audio),
                    "width": item.and_then(|m| m.width), "height": item.and_then(|m| m.height),
                    "thumb": item.and_then(|m| m.thumbnail.clone()).unwrap_or_default(),
                    "sceneId": scene,
                    "state": v.as_ref().map_or("idle", |v| v.state.name()),
                    "positionMs": v.as_ref().map_or(0, |v| ms(v.position_us)),
                    "loop": looped, "volume": self.clip_volume(&src.id),
                    "playOnTake": play_on_take, "onEnd": on_end.as_text(),
                    "error": self.clips.get(&src.id).and_then(|c| c.error.clone()),
                    "reason": self.clips.get(&src.id).and_then(|c| c.error.clone()),
                    "preparing": v.as_ref().is_some_and(|v| v.state == ClipState::Preparing),
                    "failed": v.as_ref().is_some_and(|v| v.state == ClipState::Error),
                    "position_us": v.as_ref().map_or(0, |v| v.position_us),
                    "duration_us": v.as_ref().map(|v| v.duration_us),
                    "black": v.as_ref().is_some_and(|v| v.black),
                }));
            }
        }
        for (i, c) in self.runner.rundown().cues.iter().enumerate() {
            let media = c.actions.iter().find_map(|a| match a {
                CueAction::Media { clip, command } => {
                    Some(json!({"op": command_op(command), "clip": clip}))
                }
                _ => None,
            });
            items.push(json!({"kind": "cue", "id": c.id, "name": c.name, "index": i, "timer_us": c.timer_us, "actions": c.actions, "current": self.runner.current() == Some(i), "next": self.runner.next() == Some(i), "media": media, "bug": c.actions.iter().find_map(|a| match a {
                CueAction::Bug { mark, on } => Some(json!({"mark": mark, "on": on})),
                _ => None,
            })}));
        }
        // What a client may ask of the runner, and where the show is going by itself: `arm` and
        // `add_many` say this engine takes `cue_arm` and `cue_add_many` (an older one has no such
        // item), `armed` is the cue chosen by hand to be next, `next_in_us` the time until a timed
        // cue moves the show on (null when none is pending).
        items.push(json!({
            "kind": "rundown_run", "id": "rundown_run", "arm": true, "add_many": true,
            "armed": self.runner.armed().map(|i| self.runner.rundown().cues[i].id.clone()),
            "next_in_us": self.runner.time_to_next(self.last_now),
        }));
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
            preview: Some(json!({
                "program": self.program,
                "preview": self.preview,
                "layout": self.program.as_deref().map(|sc| json!({"scene": sc, "current": self.current_layout(sc), "progress": self.layout_progress(sc, self.last_now)})),
            })),
        }
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        self.message.clear();
        self.last_now = now;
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
            "source_add" => {
                let a = arg.ok_or_else(|| {
                    PressError::Refused("'source_add' needs its arguments".into())
                })?;
                self.source_add_press(a).map_err(PressError::Refused)?;
                return Ok(());
            }
            "source_orient" => {
                let a = arg.ok_or_else(|| {
                    PressError::Refused("'source_orient' needs its arguments".into())
                })?;
                self.source_orient_press(a).map_err(PressError::Refused)?;
                return Ok(());
            }
            "source_remove" => {
                let id = arg
                    .and_then(|a| a.get("id").unwrap_or(a).as_str())
                    .ok_or_else(|| PressError::Refused("'source_remove' needs an id".into()))?;
                self.remove_source(id)
            }
            // project_apply {project}: put a saved project's set-up in place of this one (scenes,
            // layouts, titles, overlays, rundown, brand mark, media pool, shows and the rest). The
            // sources must already be here (the host adds them first, which opens their feeds); the
            // saved project is checked as a whole and refused, with the reason, if it does not fit.
            "project_apply" => {
                let saved = arg
                    .and_then(|a| a.get("project"))
                    .ok_or_else(|| PressError::Refused("'project_apply' needs a project".into()))?;
                let saved = Project::from_json(&saved.to_string())
                    .map_err(|e| PressError::Refused(e.to_string()))?;
                self.apply_project(now, saved)
                    .map_err(PressError::Refused)?;
                return Ok(());
            }
            "media_import" | "media_remove" | "media_clip_add" | "media_scene" | "media_set"
            | "cue_media" => {
                let arg =
                    arg.ok_or_else(|| PressError::Refused(format!("'{id}' needs its arguments")))?;
                self.media_pool_press(now, id, arg)
                    .map_err(PressError::Refused)?;
                return Ok(());
            }
            "clip_health" => {
                let a = arg.ok_or_else(|| {
                    PressError::Refused("'clip_health' needs its arguments".into())
                })?;
                let clip = a
                    .get("clip")
                    .and_then(Value::as_str)
                    .ok_or_else(|| PressError::Refused("'clip_health' needs 'clip'".into()))?;
                let h = match a.get("state").and_then(Value::as_str) {
                    Some("preparing") => ClipHealth::Preparing,
                    Some("ready") => ClipHealth::Ready,
                    Some("failed") => ClipHealth::Failed(
                        a.get("reason")
                            .and_then(Value::as_str)
                            .unwrap_or("the file cannot be played")
                            .to_string(),
                    ),
                    _ => {
                        return Err(PressError::Refused(
                            "state is preparing, ready or failed".into(),
                        ))
                    }
                };
                self.set_clip_health(now, clip, h)
            }
            "media_play" | "media_pause" | "media_stop" | "media_restart" | "media_seek"
            | "media_set_volume" | "media_toggle" => {
                let (clip, cmd) = self.media_press(id, arg).map_err(PressError::Refused)?;
                self.media_command(now, &clip, &cmd)
            }
            "cue_add" | "cue_add_many" | "cue_arm" | "cue_remove" | "cue_move" | "cue_rename"
            | "cue_set_actions" | "rundown_new" | "rundown_save" | "rundown_load"
            | "rundown_delete" | "rundown_undo" | "rundown_redo" => {
                self.rundown_press(id, arg).map_err(PressError::Refused)?;
                return Ok(());
            }
            "show_add" | "show_edit" | "show_delete" | "show_duplicate" | "show_open"
            | "wall_clock" | "preset_save" | "preset_apply" | "preset_delete" | "pause"
            | "pause_set" | "preflight_inputs" => {
                self.planning_press(now, id, arg)
                    .map_err(PressError::Refused)?;
                return Ok(());
            }
            "design_add"
            | "design_edit"
            | "design_delete"
            | "design_show"
            | "design_hide"
            | "design_layer_add"
            | "design_layer_edit"
            | "design_layer_delete"
            | "design_layer_move"
            | "design_apply_preset"
            | "design_save_preset"
            | "design_delete_preset" => {
                self.design_press(now, id, arg)
                    .map_err(PressError::Refused)?;
                return Ok(());
            }
            "overlay_add" | "overlay_edit" | "overlay_delete" | "overlay_show" | "overlay_hide"
            | "countdown_start" | "countdown_pause" | "countdown_reset" | "countdown_restart" => {
                self.overlay_press(now, id, arg)
                    .map_err(PressError::Refused)?;
                return Ok(());
            }
            "scene_duplicate" | "scene_delete" => {
                let a = arg.cloned().unwrap_or(Value::Null);
                let sid = a
                    .get("id")
                    .or_else(|| a.get("scene"))
                    .and_then(Value::as_str)
                    .or(a.as_str())
                    .filter(|i| !i.is_empty())
                    .ok_or_else(|| PressError::Refused("name the stage by 'id'".into()))?
                    .to_string();
                if id == "scene_delete" {
                    self.delete_scene(now, &sid)
                        .map_err(|e| PressError::Refused(e.to_string()))?;
                } else {
                    let name = a.get("name").and_then(Value::as_str);
                    self.duplicate_scene(now, &sid, name)
                        .map_err(|e| PressError::Refused(e.to_string()))?;
                }
                return Ok(());
            }
            "guest_add" | "guest_admit" | "guest_preview" | "guest_take" | "guest_mute"
            | "guest_rename" | "guest_remove" => {
                self.guest_press(now, id, arg)
                    .map_err(PressError::Refused)?;
                return Ok(());
            }
            "comment_add" | "comment_pin" | "comment_hide" | "comment_ban" | "comment_show"
            | "comment_clear" => {
                self.comment_press(now, id, arg)
                    .map_err(PressError::Refused)?;
                return Ok(());
            }
            "output_format_set"
            | "output_format_clear"
            | "thumbnails_watch"
            | "thumbnails_unwatch" => {
                self.format_press(now, id, arg)
                    .map_err(PressError::Refused)?;
                return Ok(());
            }
            "visualizer_set" => {
                let style = arg
                    .and_then(|a| a.get("style").or(Some(a)))
                    .and_then(Value::as_str)
                    .and_then(|v| {
                        serde_json::from_value::<crate::show::VisualizerStyle>(Value::String(
                            v.into(),
                        ))
                        .ok()
                    })
                    .ok_or_else(|| PressError::Refused("style is bars or wave".into()))?;
                self.project.visualizer = style;
                return Ok(());
            }
            "pause_card_set" | "builtin_scene_add" => {
                self.card_press(now, id, arg).map_err(PressError::Refused)?;
                return Ok(());
            }
            "live" => {
                self.live = match arg.and_then(|a| a.get("on").unwrap_or(a).as_bool()) {
                    Some(on) => on,
                    None => !self.live,
                };
                return Ok(());
            }
            "cue_bug" => {
                let a =
                    arg.ok_or_else(|| PressError::Refused("'cue_bug' needs its arguments".into()))?;
                self.cue_bug(a).map_err(PressError::Refused)?;
                return Ok(());
            }
            "bug_set" | "bug_enable" | "bug_clear" => {
                self.bug_press(now, id, arg).map_err(PressError::Refused)?;
                return Ok(());
            }
            "layout_save" | "layout_delete" | "layout_assign" | "layout_clear" | "cue_layout" => {
                let arg =
                    arg.ok_or_else(|| PressError::Refused(format!("'{id}' needs its arguments")))?;
                self.edit_layouts(id, arg).map_err(PressError::Refused)?;
                return Ok(());
            }
            _ => {
                if let Some(o) = id.strip_prefix("overlay_toggle:") {
                    if self.overlay_on(o) {
                        self.overlay_hide(now, Some(o))
                    } else {
                        self.overlay_show(now, o)
                    }
                } else if let Some(c) = id.strip_prefix("media_toggle:") {
                    let (clip, cmd) = self
                        .media_press("media_toggle", Some(&Value::String(c.into())))
                        .map_err(PressError::Refused)?;
                    self.media_command(now, &clip, &cmd)
                } else if let Some(s) = id.strip_prefix("preview:") {
                    self.set_preview(s).map(|()| {
                        self.note_change(SceneChange {
                            at: now,
                            scene: s.into(),
                            target: SceneTarget::Preview,
                            origin: Origin::Manual,
                        })
                    })
                } else if let Some(l) = id.strip_prefix("layout:") {
                    // `arg` may name the scene (`{"scene": "wide"}`; the program's by default) and
                    // the source for each position (`{"slots": {"cam1": "cam2"}}`).
                    let scene = arg.and_then(|a| a.get("scene")).and_then(Value::as_str);
                    let slots = arg.and_then(|a| a.get("slots")).and_then(Value::as_object);
                    let slots = match slots {
                        Some(o) => {
                            let mut m = BTreeMap::new();
                            for (k, v) in o {
                                let Some(v) = v.as_str() else {
                                    return Err(PressError::Coded {
                                        code: "bad_slots".into(),
                                        message: "slots map each position to a source id".into(),
                                    });
                                };
                                m.insert(k.clone(), v.to_string());
                            }
                            Some(m)
                        }
                        None => None,
                    };
                    self.apply_layout(now, scene, l, slots, Origin::Manual)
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
        r.map_err(|e| match e.code() {
            Some(code) => PressError::Coded {
                code: code.into(),
                message: e.to_string(),
            },
            None => PressError::Refused(e.to_string()),
        })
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
            "layout_ms" => {
                let ms = value
                    .as_f64()
                    .filter(|m| (0.0..=60_000.0).contains(m))
                    .ok_or_else(bad)?;
                self.layout_move.duration_us = (ms * 1000.0) as Micros;
                Ok(())
            }
            "layout_easing" => {
                self.layout_move.easing = value
                    .as_str()
                    .and_then(layout::Easing::parse)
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

// ----- rundown authoring -----

impl Studio {
    fn rundown_snap(&self) -> RundownSnap {
        RundownSnap {
            rundown: self.project.rundown.clone(),
            name: self.project.rundown_name.clone(),
        }
    }

    /// Where the place in the show is in `next`: on the cue that fired last (by id), or on the one
    /// before it when that cue is not in `next`.
    fn place_in(&self, next: &crate::rundown::Rundown) -> Option<usize> {
        let at = self.runner.current()?;
        let id = &self.runner.rundown().cues.get(at)?.id;
        next.cues
            .iter()
            .position(|c| &c.id == id)
            .or_else(|| at.checked_sub(1).filter(|c| *c < next.cues.len()))
    }

    /// Undo and redo change the cues, not the place in the show: it stays on the cue that fired
    /// last (by id), as it does for any edit, and a cue chosen to be next stays chosen (by id).
    fn restore_rundown(&mut self, snap: RundownSnap) {
        let cursor = self.place_in(&snap.rundown);
        self.project.rundown = snap.rundown.clone();
        self.project.rundown_name = snap.name;
        self.runner.set_rundown(snap.rundown);
        self.runner.set_cursor(cursor);
    }

    /// Change the cues; the place in the show stays on the cue that fired last (by id).
    fn edit_rundown(
        &mut self,
        f: impl FnOnce(&mut crate::rundown::Rundown) -> Result<(), String>,
    ) -> Result<(), String> {
        let before = self.rundown_snap();
        let mut next = before.rundown.clone();
        f(&mut next)?;
        let cursor = self.place_in(&next);
        self.rundown_undo.push(before);
        if self.rundown_undo.len() > 50 {
            self.rundown_undo.remove(0);
        }
        self.rundown_redo.clear();
        self.project.rundown = next.clone();
        self.runner.set_rundown(next);
        self.runner.set_cursor(cursor);
        Ok(())
    }

    /// A cue by `index` or by `id`/`cue`.
    fn cue_at(&self, a: &Value) -> Result<usize, String> {
        let cues = &self.project.rundown.cues;
        if let Some(i) = a.get("index").and_then(Value::as_u64) {
            return if (i as usize) < cues.len() {
                Ok(i as usize)
            } else {
                Err(format!("there is no step {i}"))
            };
        }
        let id = a
            .get("id")
            .or_else(|| a.get("cue"))
            .and_then(Value::as_str)
            .ok_or("name the cue by 'index' or 'id'")?;
        cues.iter()
            .position(|c| c.id == id)
            .ok_or_else(|| format!("there is no step '{id}'"))
    }

    fn parse_actions(&self, v: Option<&Value>) -> Result<Vec<CueAction>, String> {
        let Some(v) = v else { return Ok(vec![]) };
        let list = v.as_array().ok_or("'actions' is a list")?;
        let mut out = Vec::new();
        for (i, a) in list.iter().enumerate() {
            let act: CueAction =
                serde_json::from_value(a.clone()).map_err(|e| format!("action {}: {e}", i + 1))?;
            out.push(act);
        }
        Ok(out)
    }

    /// A new cue from `{name, actions?, timer_us?, id?}`, checked against the project. Its id is
    /// the one given, or the first unused `cue-N` (counting `also`, cues about to be added too).
    fn new_cue(
        &self,
        a: &Value,
        also: &[crate::rundown::Cue],
    ) -> Result<crate::rundown::Cue, String> {
        let name = a
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let actions = self.parse_actions(a.get("actions"))?;
        let timer_us = match a.get("timer_us") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_u64().ok_or("timer_us is a number of microseconds")?),
        };
        let taken = |id: &str| {
            self.project
                .rundown
                .cues
                .iter()
                .chain(also)
                .any(|c| c.id == id)
        };
        let id = match a.get("id").and_then(Value::as_str) {
            Some("") => return Err("a cue id cannot be empty".into()),
            Some(i) => {
                if taken(i) {
                    return Err(format!("a step called '{i}' already exists"));
                }
                i.to_string()
            }
            None => (1..)
                .map(|n| format!("cue-{n}"))
                .find(|c| !taken(c))
                .expect("an unused id exists"),
        };
        let cue = crate::rundown::Cue {
            id,
            name,
            actions,
            timer_us,
        };
        self.check_cue(&cue)?;
        Ok(cue)
    }

    /// Where a new cue goes: after the cue `after` names (an index or an id), the end when absent.
    fn cue_place(&self, after: Option<&Value>) -> Result<usize, String> {
        let cues = &self.project.rundown.cues;
        match after {
            None | Some(Value::Null) => Ok(cues.len()),
            Some(Value::Number(n)) => {
                let i = n.as_u64().unwrap_or(u64::MAX) as usize;
                if i >= cues.len() {
                    return Err(format!("there is no step {i} to add after"));
                }
                Ok(i + 1)
            }
            Some(Value::String(s)) => Ok(cues
                .iter()
                .position(|c| &c.id == s)
                .ok_or_else(|| format!("there is no step '{s}' to add after"))?
                + 1),
            Some(_) => Err("'after' is a cue index or id".into()),
        }
    }

    fn check_cue(&self, cue: &crate::rundown::Cue) -> Result<(), String> {
        if cue.name.trim().is_empty() {
            return Err("a step needs a name".into());
        }
        if let Some(p) = self.project.cue_problems(cue).into_iter().next() {
            return Err(p);
        }
        Ok(())
    }

    fn rundown_press(&mut self, id: &str, arg: Option<&Value>) -> Result<(), String> {
        let empty = Value::Null;
        let a = arg.unwrap_or(&empty);
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        match id {
            "rundown_undo" => {
                let prev = self.rundown_undo.pop().ok_or("nothing to undo")?;
                let now = self.rundown_snap();
                self.rundown_redo.push(now);
                self.restore_rundown(prev);
                Ok(())
            }
            "rundown_redo" => {
                let next = self.rundown_redo.pop().ok_or("nothing to redo")?;
                let now = self.rundown_snap();
                self.rundown_undo.push(now);
                self.restore_rundown(next);
                Ok(())
            }
            "cue_arm" => {
                // cue_arm {index|id} chooses the cue `go` fires next; cue_arm null (or no
                // argument) goes back to the plain order. A place in the show, not an edit: no undo.
                let i = if a.is_null() {
                    None
                } else {
                    Some(self.cue_at(a)?)
                };
                self.runner.arm(i);
                Ok(())
            }
            "cue_add" => {
                // cue_add {name, actions?, timer_us?, id?, after?: index | cue id (end when absent)}
                let cue = self.new_cue(a, &[])?;
                let at = self.cue_place(a.get("after"))?;
                self.edit_rundown(|r| {
                    r.cues.insert(at, cue);
                    Ok(())
                })
            }
            "cue_add_many" => {
                // cue_add_many {cues: [{name, actions?, timer_us?, id?}], after?}: all of them or
                // none, in order, as ONE edit (one undo takes them all away).
                let list = a
                    .get("cues")
                    .and_then(Value::as_array)
                    .filter(|l| !l.is_empty())
                    .ok_or("'cue_add_many' needs 'cues' (a list with at least one cue)")?;
                let mut new: Vec<crate::rundown::Cue> = Vec::new();
                for c in list {
                    let cue = self.new_cue(c, &new)?;
                    new.push(cue);
                }
                let at = self.cue_place(a.get("after"))?;
                self.edit_rundown(|r| {
                    r.cues.splice(at..at, new);
                    Ok(())
                })
            }
            "cue_remove" => {
                let i = self.cue_at(a)?;
                self.edit_rundown(|r| {
                    r.cues.remove(i);
                    Ok(())
                })
            }
            "cue_move" => {
                let from = self.cue_at(a)?;
                let to = a
                    .get("to")
                    .and_then(Value::as_u64)
                    .ok_or("'cue_move' needs 'to' (the new index)")?
                    as usize;
                if to >= self.project.rundown.cues.len() {
                    return Err(format!(
                        "there is no place {to} (the rundown has {} steps)",
                        self.project.rundown.cues.len()
                    ));
                }
                self.edit_rundown(|r| {
                    let c = r.cues.remove(from);
                    r.cues.insert(to, c);
                    Ok(())
                })
            }
            "cue_rename" => {
                let i = self.cue_at(a)?;
                let name = text("name").unwrap_or_default().trim().to_string();
                if name.is_empty() {
                    return Err("a step needs a name".into());
                }
                self.edit_rundown(|r| {
                    r.cues[i].name = name;
                    Ok(())
                })
            }
            "cue_set_actions" => {
                // cue_set_actions {index|id, actions, timer_us?: number | null}
                let i = self.cue_at(a)?;
                let actions = self.parse_actions(Some(
                    a.get("actions")
                        .ok_or("'cue_set_actions' needs 'actions'")?,
                ))?;
                let mut cue = self.project.rundown.cues[i].clone();
                cue.actions = actions;
                match a.get("timer_us") {
                    None => {}
                    Some(Value::Null) => cue.timer_us = None,
                    Some(v) => {
                        cue.timer_us =
                            Some(v.as_u64().ok_or("timer_us is a number of microseconds")?)
                    }
                }
                self.check_cue(&cue)?;
                // A time set or changed on the cue that fired last counts from now: a cue that
                // fired minutes ago must not move the show on the moment its time is switched on.
                let retimed = self.runner.current() == Some(i)
                    && cue.timer_us != self.project.rundown.cues[i].timer_us;
                self.edit_rundown(|r| {
                    r.cues[i] = cue;
                    Ok(())
                })?;
                if retimed {
                    self.runner.restart_timer(self.last_now);
                }
                Ok(())
            }
            "rundown_new" => {
                let name = text("name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(String::from);
                let before = self.rundown_snap();
                self.edit_rundown(|r| {
                    r.cues.clear();
                    Ok(())
                })?;
                self.project.rundown_name = name;
                self.runner.reset();
                let _ = before;
                Ok(())
            }
            "rundown_save" => {
                let name = text("name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .ok_or("a rundown needs a name")?
                    .to_string();
                self.project
                    .rundowns
                    .insert(name.clone(), self.project.rundown.clone());
                self.project.rundown_name = Some(name);
                Ok(())
            }
            "rundown_load" => {
                let name = text("name").ok_or("'rundown_load' needs a name")?;
                let r = self
                    .project
                    .rundowns
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("no saved rundown called '{name}'"))?;
                let probe = {
                    let mut p = self.project.clone();
                    p.rundown = r.clone();
                    p.problems()
                };
                if let Some(p) = probe.into_iter().find(|p| p.starts_with("cue ")) {
                    return Err(format!("'{name}' no longer fits this project: {p}"));
                }
                self.edit_rundown(|cur| {
                    *cur = r;
                    Ok(())
                })?;
                self.project.rundown_name = Some(name.to_string());
                self.runner.reset();
                Ok(())
            }
            _ => {
                // rundown_delete {name}
                let name = text("name").ok_or("'rundown_delete' needs a name")?;
                self.project
                    .rundowns
                    .remove(name)
                    .ok_or_else(|| format!("no saved rundown called '{name}'"))?;
                if self.project.rundown_name.as_deref() == Some(name) {
                    self.project.rundown_name = None;
                }
                Ok(())
            }
        }
    }
}

// ----- the bug -----

impl Studio {
    /// The host tells the engine the show is live (streaming); marks set `only_while_live` show
    /// only then.
    pub fn set_live(&mut self, live: bool) {
        self.live = live;
    }

    pub fn live(&self) -> bool {
        self.live
    }

    fn bug_alpha(&self, m: &crate::bug::Mark, now: Micros) -> f32 {
        let (from, since) = self
            .bug_rt
            .get(&m.id)
            .copied()
            .unwrap_or((if m.enabled { m.opacity } else { 0.0 }, 0));
        m.alpha(from, since, now)
    }

    /// The marks to draw on `output` at `now` (opacity above zero, the output wanted, live when
    /// the mark needs it). Draw them over the program in order; place each with
    /// `BugDraw::rect(canvas, image_size)`.
    pub fn bug_layers(
        &self,
        now: Micros,
        output: crate::bug::OutputKind,
    ) -> Vec<crate::bug::BugDraw> {
        self.project
            .bug
            .marks
            .iter()
            .filter(|m| m.outputs.has(output) && (!m.only_while_live || self.live))
            .filter_map(|m| {
                let alpha = self.bug_alpha(m, now);
                (alpha > 0.0).then(|| crate::bug::BugDraw {
                    mark: m.clone(),
                    alpha,
                    safe_area: self.project.bug.safe_area,
                })
            })
            .collect()
    }

    fn note_bug(&mut self, now: Micros, mark: &str, op: crate::edit::BugOp) {
        if let Some(rec) = &mut self.recording {
            rec.edit.record_bug(crate::edit::BugEvent {
                at: rec.at(now),
                mark: mark.into(),
                op,
            });
        }
    }

    /// Add a mark or change one (up to two marks). A new mark starts down unless it says `enabled`.
    pub fn bug_set(&mut self, now: Micros, mark: crate::bug::Mark) -> Result<(), StudioError> {
        if let Some(p) = mark.problems().into_iter().next() {
            return Err(StudioError::BadBug(p));
        }
        let existing = self.project.bug.marks.iter().position(|m| m.id == mark.id);
        if existing.is_none() && self.project.bug.marks.len() >= crate::bug::MAX_MARKS {
            return Err(StudioError::BadBug(format!(
                "at most {} marks; clear one first",
                crate::bug::MAX_MARKS
            )));
        }
        let cur = existing.map(|i| self.bug_alpha(&self.project.bug.marks[i], now));
        let was = existing.map(|i| self.project.bug.marks[i].enabled);
        let id = mark.id.clone();
        let enabled = mark.enabled;
        match existing {
            Some(i) => self.project.bug.marks[i] = mark.clone(),
            None => self.project.bug.marks.push(mark.clone()),
        }
        if was != Some(enabled) {
            self.bug_rt.insert(id.clone(), (cur.unwrap_or(0.0), now));
        }
        self.note_bug(now, &id, crate::edit::BugOp::Set { def: mark });
        Ok(())
    }

    /// Put a mark (every mark when `mark` is `None`) up or down with its fade; `on: None`
    /// toggles (down if any is up, else up).
    pub fn bug_enable(
        &mut self,
        now: Micros,
        mark: Option<&str>,
        on: Option<bool>,
    ) -> Result<(), StudioError> {
        let ids: Vec<Id> = match mark {
            Some(m) => {
                if !self.project.bug.marks.iter().any(|x| x.id == m) {
                    return Err(StudioError::UnknownMark(m.into()));
                }
                vec![m.into()]
            }
            None => self
                .project
                .bug
                .marks
                .iter()
                .map(|m| m.id.clone())
                .collect(),
        };
        if ids.is_empty() {
            return Err(StudioError::BadBug("no bug mark is set".into()));
        }
        let on = on.unwrap_or_else(|| {
            !self
                .project
                .bug
                .marks
                .iter()
                .any(|m| ids.contains(&m.id) && m.enabled)
        });
        for id in ids {
            let i = self
                .project
                .bug
                .marks
                .iter()
                .position(|m| m.id == id)
                .expect("checked");
            if self.project.bug.marks[i].enabled == on {
                continue;
            }
            let cur = self.bug_alpha(&self.project.bug.marks[i], now);
            self.project.bug.marks[i].enabled = on;
            self.bug_rt.insert(id.clone(), (cur, now));
            self.note_bug(
                now,
                &id,
                if on {
                    crate::edit::BugOp::Enable
                } else {
                    crate::edit::BugOp::Disable
                },
            );
        }
        Ok(())
    }

    /// Take a mark (every mark when `None`) away.
    pub fn bug_clear(&mut self, now: Micros, mark: Option<&str>) -> Result<(), StudioError> {
        let ids: Vec<Id> = match mark {
            Some(m) => {
                if !self.project.bug.marks.iter().any(|x| x.id == m) {
                    return Err(StudioError::UnknownMark(m.into()));
                }
                vec![m.into()]
            }
            None => self
                .project
                .bug
                .marks
                .iter()
                .map(|m| m.id.clone())
                .collect(),
        };
        for id in ids {
            self.project.bug.marks.retain(|m| m.id != id);
            self.bug_rt.remove(&id);
            self.note_bug(now, &id, crate::edit::BugOp::Clear);
        }
        // cues that named a cleared mark lose that action
        let mut rundown = self.runner.rundown().clone();
        let have: Vec<Id> = self
            .project
            .bug
            .marks
            .iter()
            .map(|m| m.id.clone())
            .collect();
        for cue in &mut rundown.cues {
            cue.actions.retain(|a| match a {
                CueAction::Bug { mark: Some(m), .. } => have.contains(m),
                _ => true,
            });
        }
        self.project.rundown = rundown.clone();
        self.runner.set_rundown(rundown);
        Ok(())
    }

    /// `cue_bug {index, on: true|false|null, mark?}`: the cue's bug action (one per cue); `null`
    /// takes it away.
    fn cue_bug(&mut self, a: &Value) -> Result<(), String> {
        let index = a
            .get("index")
            .and_then(Value::as_u64)
            .ok_or("'cue_bug' needs the cue's index")? as usize;
        let mark = a.get("mark").and_then(Value::as_str);
        if let Some(m) = mark {
            if !self.project.bug.marks.iter().any(|x| x.id == m) {
                return Err(StudioError::UnknownMark(m.into()).to_string());
            }
        }
        let on = match a.get("on") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_bool().ok_or("'on' is true, false or null")?),
        };
        let mark = mark.map(String::from);
        self.edit_rundown(|r| {
            let cue = r
                .cues
                .get_mut(index)
                .ok_or_else(|| format!("there is no step {index}"))?;
            cue.actions.retain(|x| !matches!(x, CueAction::Bug { .. }));
            if let Some(on) = on {
                cue.actions.push(CueAction::Bug { mark, on });
            }
            Ok(())
        })
    }

    fn bug_press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), String> {
        let text = |k: &str| arg.and_then(|a| a.get(k)).and_then(Value::as_str);
        let flag = |k: &str| arg.and_then(|a| a.get(k)).and_then(Value::as_bool);
        let num = |k: &str| arg.and_then(|a| a.get(k)).and_then(Value::as_f64);
        let mark = text("mark").or_else(|| arg.and_then(Value::as_str));
        match id {
            "bug_enable" => self
                .bug_enable(
                    now,
                    mark,
                    flag("on").or_else(|| arg.and_then(Value::as_bool)),
                )
                .map_err(|e| e.to_string()),
            "bug_clear" => self.bug_clear(now, mark).map_err(|e| e.to_string()),
            _ => {
                // bug_set {mark?, image?, anchor?, margin_pct?, size_pct?, opacity?, fade_in_ms?,
                //          fade_out_ms?, only_while_live?, outputs?, enabled?, safe_area?}
                let arg = arg.ok_or("'bug_set' needs its arguments")?;
                let mid = mark
                    .map(String::from)
                    .or_else(|| self.project.bug.marks.first().map(|m| m.id.clone()))
                    .unwrap_or_else(|| "bug".into());
                let old = self.project.bug.marks.iter().find(|m| m.id == mid).cloned();
                let image = match text("image") {
                    Some(i) => Some(
                        self.project
                            .media
                            .iter()
                            .find(|m| m.id == i)
                            .map_or(i.to_string(), |m| m.path.clone()),
                    ),
                    None => None,
                };
                let mut m = match (&old, &image) {
                    (Some(o), _) => o.clone(),
                    (None, Some(i)) => crate::bug::Mark::new(&mid, i),
                    (None, None) => return Err("a new mark needs an image".into()),
                };
                if let Some(i) = image {
                    m.image = i;
                }
                if let Some(a) = text("anchor") {
                    m.anchor = crate::bug::Anchor::parse(a).ok_or_else(|| {
                        format!("'{a}' is not top_left, top_right, bottom_left, bottom_right, top_center or bottom_center")
                    })?;
                }
                if let Some(v) = num("margin_pct") {
                    m.margin_pct = v as f32;
                }
                if let Some(v) = num("size_pct") {
                    m.size_pct = v as f32;
                }
                if let Some(v) = num("opacity") {
                    m.opacity = v as f32;
                }
                if let Some(v) = num("fade_in_ms") {
                    m.fade_in_us = (v.max(0.0) * 1000.0) as Micros;
                }
                if let Some(v) = num("fade_out_ms") {
                    m.fade_out_us = (v.max(0.0) * 1000.0) as Micros;
                }
                if let Some(v) = flag("only_while_live") {
                    m.only_while_live = v;
                }
                if let Some(v) = flag("enabled") {
                    m.enabled = v;
                }
                if let Some(o) = arg.get("outputs").and_then(Value::as_object) {
                    for (k, v) in o {
                        let on = v.as_bool().ok_or("outputs are true or false")?;
                        match k.as_str() {
                            "stream" => m.outputs.stream = on,
                            "recording" => m.outputs.recording = on,
                            "virtual_camera" => m.outputs.virtual_camera = on,
                            "ndi" => m.outputs.ndi = on,
                            "srt" => m.outputs.srt = on,
                            "preview" => m.outputs.preview = on,
                            other => return Err(format!("no output called '{other}'")),
                        }
                    }
                }
                let safe = match text("safe_area") {
                    Some(sa) => Some(
                        serde_json::from_value::<crate::bug::SafeArea>(Value::String(sa.into()))
                            .map_err(|_| format!("'{sa}' is not off, action or title"))?,
                    ),
                    None => None,
                };
                self.bug_set(now, m).map_err(|e| e.to_string())?;
                if let Some(sa) = safe {
                    self.project.bug.safe_area = sa;
                }
                Ok(())
            }
        }
    }
}

// ----- media clips -----

impl Studio {
    /// A file into the pool, with what the host learned about it (length, size, sound, picture).
    pub fn media_import(&mut self, item: MediaItem) -> Result<(), StudioError> {
        if item.id.is_empty() || item.path.is_empty() {
            return Err(StudioError::BadMedia(
                "a media file needs an id and a path".into(),
            ));
        }
        if item.duration_us == 0 {
            return Err(StudioError::BadMedia("a media file needs a length".into()));
        }
        if self
            .project
            .media
            .iter()
            .any(|m| m.id == item.id || m.path == item.path)
        {
            return Err(StudioError::DuplicateMedia(item.id));
        }
        self.project.media.push(item);
        Ok(())
    }

    /// Take a file out of the pool; refused while a clip plays it.
    pub fn media_remove(&mut self, id: &str) -> Result<(), StudioError> {
        let m = self
            .project
            .media
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(|| StudioError::UnknownMedia(id.into()))?;
        let used = self.project.sources.iter().any(
            |s| matches!(&s.kind, crate::scene::SourceKind::Media { path, .. } if *path == m.path),
        );
        if used {
            return Err(StudioError::MediaInUse(id.into()));
        }
        self.project.media.retain(|m| m.id != id);
        Ok(())
    }

    /// The pool file a press means by `id`: the file's own id, or the id of a clip that plays it.
    fn media_item_for(&self, id: &str) -> Option<&MediaItem> {
        self.project.media.iter().find(|m| m.id == id).or_else(|| {
            let src = self.project.sources.iter().find(|s| s.id == id)?;
            let crate::scene::SourceKind::Media { path, .. } = &src.kind else {
                return None;
            };
            self.project.media.iter().find(|m| m.path == *path)
        })
    }

    /// Everything that plays the pool file `path`: the clips, and the scenes that show one of them
    /// (as a layer, or in a layout's slot).
    fn media_users(&self, path: &str) -> (Vec<Id>, Vec<Id>) {
        let clips: Vec<Id> = self
            .project
            .sources
            .iter()
            .filter(
                |s| matches!(&s.kind, crate::scene::SourceKind::Media { path: p, .. } if p == path),
            )
            .map(|s| s.id.clone())
            .collect();
        let mut scenes: Vec<Id> = self
            .project
            .scenes
            .iter()
            .filter(|sc| sc.layers.iter().any(|l| clips.contains(&l.source)))
            .map(|sc| sc.id.clone())
            .collect();
        for (sc, u) in &self.project.scene_layouts {
            if !scenes.contains(sc) && u.slots.values().any(|v| clips.contains(v)) {
                scenes.push(sc.clone());
            }
        }
        (clips, scenes)
    }

    /// Why the pool file `media` cannot be removed right now, if it cannot: a scene that shows it is
    /// on air (or moving on or off the program), or in Preview; one of its clips is playing; or a
    /// recording is running (it keeps a file for each source and an edit list that names them).
    pub fn media_removal_block(&self, media: &str) -> Option<StudioError> {
        let (path, name) = match self.media_item_for(media) {
            Some(m) => (m.path.clone(), m.name.clone()),
            None => {
                let s = self.project.sources.iter().find(|s| s.id == media)?;
                match &s.kind {
                    crate::scene::SourceKind::Media { path, .. } => (path.clone(), s.name.clone()),
                    _ => return None,
                }
            }
        };
        let (clips, scenes) = self.media_users(&path);
        let on_air = |s: &Id| {
            self.program.as_ref() == Some(s)
                || self.standby_return.as_ref() == Some(s)
                || self
                    .active
                    .as_ref()
                    .is_some_and(|a| a.to == *s || a.from.as_ref() == Some(s))
        };
        if scenes.iter().any(on_air) {
            return Some(StudioError::MediaOnAir(name));
        }
        if scenes.iter().any(|s| self.preview.as_ref() == Some(s)) {
            return Some(StudioError::MediaInPreview(name));
        }
        if clips.iter().any(|c| {
            self.clips
                .get(c)
                .is_some_and(|rt| matches!(rt.state, ClipState::Playing | ClipState::Preparing))
        }) {
            return Some(StudioError::MediaPlaying(name));
        }
        // A recording keeps each source's own file and an edit list that names the clips and
        // scenes: a clip in the show stays until it ends (an item with no clip is only a file).
        if self.recording.is_some() && !clips.is_empty() {
            return Some(StudioError::MediaRecorded(name));
        }
        None
    }

    /// Take a file out of the project with everything that plays it: its clips, the scenes made
    /// only of those clips, their steps' actions, and their place in other scenes (a layer in a
    /// scene with other layers, a slot of a layout), which are left empty. Nothing changes when it
    /// is refused (see [`Studio::media_removal_block`]). The file on disk is the host's to delete.
    pub fn remove_media(&mut self, media: &str) -> Result<(), StudioError> {
        let item = self
            .media_item_for(media)
            .cloned()
            .ok_or_else(|| StudioError::UnknownMedia(media.into()))?;
        if let Some(e) = self.media_removal_block(media) {
            return Err(e);
        }
        let (clips, scenes) = self.media_users(&item.path);
        // Where a clip is one layer among others, or fills a slot, that place is emptied first, so
        // the scene stays and its picture is what is left (or nothing).
        for sc in &scenes {
            let alone = self
                .project
                .scene(sc)
                .is_some_and(|s| s.layers.len() == 1 && clips.contains(&s.layers[0].source));
            if alone {
                continue;
            }
            if let Some(s) = self.project.scenes.iter_mut().find(|s| s.id == *sc) {
                s.layers.retain(|l| !clips.contains(&l.source));
            }
            if let Some(u) = self.project.scene_layouts.get_mut(sc) {
                u.slots.retain(|_, v| !clips.contains(v));
            }
            self.live_layouts.remove(sc);
        }
        for c in &clips {
            self.remove_source(c)?;
        }
        // A clip that went to a scene which is now gone goes nowhere instead.
        let gone: Vec<Id> = self
            .project
            .sources
            .iter()
            .filter_map(|s| match &s.kind {
                crate::scene::SourceKind::Media {
                    on_end: OnEnd::Scene(to),
                    ..
                } if self.project.scene(to).is_none() => Some(s.id.clone()),
                _ => None,
            })
            .collect();
        for src in self
            .project
            .sources
            .iter_mut()
            .filter(|s| gone.contains(&s.id))
        {
            if let crate::scene::SourceKind::Media { on_end, .. } = &mut src.kind {
                *on_end = OnEnd::Hold;
            }
        }
        self.project.media.retain(|m| m.id != item.id);
        Ok(())
    }

    /// The range and rules of clip `id`.
    pub fn media_params(&self, id: &str) -> Result<ClipParams, StudioError> {
        let src = self
            .project
            .sources
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| StudioError::UnknownClip(id.into()))?;
        let crate::scene::SourceKind::Media {
            path,
            looped,
            start_at_us,
            end_at_us,
            volume,
            audio,
            on_end,
            play_on_take,
        } = &src.kind
        else {
            return Err(StudioError::UnknownClip(id.into()));
        };
        let item = self.project.media.iter().find(|m| m.path == *path);
        let len = match (end_at_us, item) {
            (Some(e), Some(m)) => (*e).min(m.duration_us),
            (Some(e), None) => *e,
            (None, Some(m)) => m.duration_us,
            (None, None) => return Err(StudioError::NoDuration(id.into())),
        };
        if len <= *start_at_us {
            return Err(StudioError::BadMedia(format!(
                "clip '{id}' starts after its file ends"
            )));
        }
        Ok(ClipParams {
            path: path.clone(),
            looped: *looped,
            from: *start_at_us,
            to: len,
            volume: *volume,
            audio: *audio && item.is_none_or(|m| m.has_audio),
            on_end: on_end.clone(),
            play_on_take: *play_on_take,
        })
    }

    fn clip_volume(&self, id: &str) -> f32 {
        let base = self
            .project
            .sources
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| match &s.kind {
                crate::scene::SourceKind::Media { volume, .. } => Some(*volume),
                _ => None,
            })
            .unwrap_or(1.0);
        self.clips.get(id).and_then(|c| c.volume).unwrap_or(base)
    }

    /// Where a clip is and what it shows, for the compositor and the state.
    pub fn clip_view(&self, id: &str, now: Micros) -> Option<ClipView> {
        let p = self.media_params(id).ok()?;
        let idle = ClipRt::new();
        let rt = self.clips.get(id).unwrap_or(&idle);
        let duration_us = self
            .project
            .media
            .iter()
            .find(|m| m.path == p.path)
            .map_or(p.to, |m| m.duration_us);
        Some(ClipView {
            clip: id.into(),
            position_us: rt.position(&p, now),
            state: rt.state,
            black: rt.black,
            error: rt.error.clone(),
            path: p.path,
            duration_us,
        })
    }

    /// The sound of every playing or paused clip with sound, for the audio engine's mixer inputs
    /// (one input per clip, named with the clip's id).
    pub fn clip_audio(&self, now: Micros) -> Vec<ClipAudio> {
        let mut out = Vec::new();
        for id in self.clips.keys() {
            let Ok(p) = self.media_params(id) else {
                continue;
            };
            if !p.audio {
                continue;
            }
            let rt = &self.clips[id];
            if matches!(rt.state, ClipState::Playing | ClipState::Paused) {
                out.push(ClipAudio {
                    clip: id.clone(),
                    playing: rt.state == ClipState::Playing,
                    position_us: rt.position(&p, now),
                    volume: self.clip_volume(id),
                });
            }
        }
        out
    }

    /// Clip starts, pauses, stops, seeks and ends since the last call, oldest first.
    pub fn take_clip_events(&mut self) -> Vec<ClipEvent> {
        std::mem::take(&mut self.clip_events)
    }

    fn note_clip(&mut self, at: Micros, clip: &str, kind: ClipEventKind) {
        if self.clip_events.len() >= 1024 {
            self.clip_events.remove(0);
        }
        self.clip_events.push(ClipEvent {
            at,
            clip: clip.into(),
            kind,
        });
    }

    fn record_clip(&mut self, at: Micros, clip: &str, op: crate::edit::MediaOp) {
        if let Some(rec) = &mut self.recording {
            rec.edit.record_media(crate::edit::MediaEvent {
                at: rec.at(at),
                clip: clip.into(),
                op,
            });
        }
    }

    /// Run a command on a clip.
    pub fn media_command(
        &mut self,
        now: Micros,
        clip: &str,
        cmd: &MediaCommand,
    ) -> Result<(), StudioError> {
        use crate::edit::MediaOp;
        let p = self.media_params(clip)?;
        let mut rt = self.clips.get(clip).cloned().unwrap_or_else(ClipRt::new);
        let pos = rt.position(&p, now);
        match cmd {
            MediaCommand::Play | MediaCommand::Restart => {
                let restart = matches!(cmd, MediaCommand::Restart);
                if !restart && matches!(rt.state, ClipState::Playing | ClipState::Preparing) {
                    return Ok(());
                }
                if let ClipHealth::Failed(reason) = &rt.health {
                    return Err(StudioError::ClipFailed(clip.into(), reason.clone()));
                }
                let from = if restart || matches!(rt.state, ClipState::Idle | ClipState::Ended) {
                    p.from
                } else {
                    pos
                };
                rt.pos = from;
                rt.black = false;
                if rt.health == ClipHealth::Preparing {
                    // the decoder is not ready: the clock starts when it is
                    rt.state = ClipState::Preparing;
                    self.clips.insert(clip.into(), rt);
                } else {
                    rt.since = now;
                    rt.state = ClipState::Playing;
                    self.clips.insert(clip.into(), rt);
                    self.note_clip(now, clip, ClipEventKind::Started);
                    self.record_clip(now, clip, MediaOp::Play { position_us: from });
                }
            }
            MediaCommand::Pause => {
                if rt.state == ClipState::Preparing {
                    // cancel the start that was waiting for the decoder
                    rt.state = ClipState::Paused;
                    self.clips.insert(clip.into(), rt);
                    return Ok(());
                }
                if rt.state != ClipState::Playing {
                    return Err(StudioError::NotPlaying(clip.into()));
                }
                rt.pos = pos;
                rt.state = ClipState::Paused;
                self.clips.insert(clip.into(), rt);
                self.note_clip(now, clip, ClipEventKind::Paused);
                self.record_clip(now, clip, MediaOp::Pause { position_us: pos });
            }
            MediaCommand::Stop => {
                if matches!(rt.state, ClipState::Idle | ClipState::Error) {
                    return Ok(());
                }
                let was_preparing = rt.state == ClipState::Preparing;
                rt.pos = p.from;
                rt.state = ClipState::Idle;
                rt.black = false;
                self.clips.insert(clip.into(), rt);
                if !was_preparing {
                    self.note_clip(now, clip, ClipEventKind::Stopped);
                    self.record_clip(now, clip, MediaOp::Stop);
                }
            }
            MediaCommand::Seek { position_us } => {
                if *position_us < p.from || *position_us > p.to {
                    return Err(StudioError::BadMedia(format!(
                        "seek to {position_us} us is outside the clip ({} to {} us)",
                        p.from, p.to
                    )));
                }
                if let ClipHealth::Failed(reason) = &rt.health {
                    return Err(StudioError::ClipFailed(clip.into(), reason.clone()));
                }
                if matches!(rt.state, ClipState::Idle | ClipState::Ended) {
                    rt.state = ClipState::Paused;
                }
                rt.pos = *position_us;
                rt.since = now;
                rt.black = false;
                self.clips.insert(clip.into(), rt);
                self.note_clip(now, clip, ClipEventKind::Sought);
                self.record_clip(
                    now,
                    clip,
                    MediaOp::Seek {
                        position_us: *position_us,
                    },
                );
            }
            MediaCommand::Volume { volume } => {
                if !(0.0..=1.5).contains(volume) {
                    return Err(StudioError::BadMedia("volume is 0 to 1.5".into()));
                }
                rt.volume = Some(*volume);
                self.clips.insert(clip.into(), rt);
                self.record_clip(now, clip, MediaOp::Volume { volume: *volume });
            }
        }
        Ok(())
    }

    /// The media sources a scene shows (visible layers and layout slots).
    fn clips_in_scene(&self, scene: &str) -> Vec<Id> {
        let is_clip = |id: &Id| {
            self.project
                .sources
                .iter()
                .any(|s| &s.id == id && matches!(s.kind, crate::scene::SourceKind::Media { .. }))
        };
        let mut out: Vec<Id> = Vec::new();
        if let Some(sc) = self.project.scene(scene) {
            out.extend(
                sc.layers
                    .iter()
                    .filter(|l| l.visible)
                    .map(|l| l.source.clone()),
            );
        }
        if let Some(u) = self.project.scene_layouts.get(scene) {
            out.extend(u.slots.values().cloned());
        }
        out.retain(is_clip);
        out.dedup();
        out
    }

    /// A scene reached the program: clips it shows that play on take start from their beginning;
    /// clips of the scene that left stop (when a transition is over, for a fade).
    fn media_on_switch(&mut self, now: Micros, old: Option<&str>, scene: &str, t: &Transition) {
        let new_clips = self.clips_in_scene(scene);
        let old_clips = old.map(|o| self.clips_in_scene(o)).unwrap_or_default();
        for c in &old_clips {
            if new_clips.contains(c) || !self.media_params(c).is_ok_and(|p| p.play_on_take) {
                continue;
            }
            if *t == Transition::Cut {
                let _ = self.media_command(now, c, &MediaCommand::Stop);
            } else {
                self.retire.push((c.clone(), now + t.duration_us()));
            }
        }
        for c in &new_clips {
            self.retire.retain(|(r, _)| r != c);
            match self.media_params(c) {
                Ok(p) if p.play_on_take => {
                    if self.media_command(now, c, &MediaCommand::Restart).is_ok() {
                        if let Some(rt) = self.clips.get_mut(c) {
                            rt.taken_from = old.map(String::from);
                        }
                    }
                }
                Ok(_) => {}
                Err(e) => self.message = e.to_string(),
            }
        }
    }

    /// Stop clips whose scene is gone, and finish clips that reached their end.
    fn media_tick(&mut self, now: Micros) -> Result<(), StudioError> {
        let due: Vec<Id> = self
            .retire
            .iter()
            .filter(|(_, at)| *at <= now)
            .map(|(c, _)| c.clone())
            .collect();
        self.retire.retain(|(_, at)| *at > now);
        for c in due {
            let _ = self.media_command(now, &c, &MediaCommand::Stop);
        }
        let ids: Vec<Id> = self.clips.keys().cloned().collect();
        for id in ids {
            let Ok(p) = self.media_params(&id) else {
                continue;
            };
            let Some(at) = self.clips.get(&id).and_then(|rt| rt.ended_at(&p, now)) else {
                continue;
            };
            let taken_from = {
                let rt = self.clips.get_mut(&id).expect("clip exists");
                rt.state = ClipState::Ended;
                rt.pos = p.to;
                rt.black = p.on_end == OnEnd::Black;
                rt.taken_from.clone()
            };
            self.note_clip(at, &id, ClipEventKind::Ended);
            self.record_clip(at, &id, crate::edit::MediaOp::Ended { position_us: p.to });
            self.follow_on_end(now, &id, p.on_end.clone(), taken_from)?;
        }
        Ok(())
    }

    /// What a clip does when it is over (or cannot play): hold, black, back, on to a scene or the
    /// next cue.
    fn follow_on_end(
        &mut self,
        now: Micros,
        id: &str,
        on_end: OnEnd,
        taken_from: Option<Id>,
    ) -> Result<(), StudioError> {
        let showing = self
            .program
            .as_deref()
            .is_some_and(|pr| self.clips_in_scene(pr).iter().any(|c| c == id));
        match on_end {
            OnEnd::Hold | OnEnd::Black => {}
            OnEnd::Scene(to) => {
                if showing && self.project.scene(&to).is_some() {
                    self.switch(now, &to, None, Origin::Cue)?;
                }
            }
            OnEnd::Previous => {
                if let (true, Some(back)) = (showing, taken_from) {
                    if self.project.scene(&back).is_some() {
                        self.switch(now, &back, None, Origin::Cue)?;
                    }
                }
            }
            OnEnd::NextCue => {
                let f = self.runner.go(now);
                self.run(now, f)?;
            }
        }
        Ok(())
    }

    /// The host's decoder says how a clip's picture is doing (call it each tick with the clip's
    /// `ClipPosition::health()`). A clip asked to play while it is `Preparing` waits, in state
    /// `preparing`, and its clock starts when it turns `Ready`; a clip that goes `Failed` stops,
    /// reports the reason in words, and does what its `on_end` says; a `Preparing` clip that was
    /// playing holds its place until it is ready again.
    pub fn set_clip_health(
        &mut self,
        now: Micros,
        clip: &str,
        health: ClipHealth,
    ) -> Result<(), StudioError> {
        use crate::edit::MediaOp;
        let p = self.media_params(clip)?;
        let mut rt = self.clips.get(clip).cloned().unwrap_or_else(ClipRt::new);
        if rt.health == health {
            return Ok(());
        }
        let pos = rt.position(&p, now);
        let was = rt.state;
        rt.health = health.clone();
        match health {
            ClipHealth::Ready => {
                rt.error = None;
                match was {
                    ClipState::Preparing => {
                        rt.since = now;
                        rt.state = ClipState::Playing;
                        let position_us = rt.pos;
                        self.clips.insert(clip.into(), rt);
                        self.note_clip(now, clip, ClipEventKind::Started);
                        self.record_clip(now, clip, MediaOp::Play { position_us });
                    }
                    ClipState::Error => {
                        rt.state = ClipState::Idle;
                        rt.pos = p.from;
                        self.clips.insert(clip.into(), rt);
                    }
                    _ => {
                        self.clips.insert(clip.into(), rt);
                    }
                }
            }
            ClipHealth::Preparing => {
                if was == ClipState::Playing {
                    rt.pos = pos;
                    rt.state = ClipState::Preparing;
                    self.clips.insert(clip.into(), rt);
                    self.note_clip(now, clip, ClipEventKind::Paused);
                    self.record_clip(now, clip, MediaOp::Pause { position_us: pos });
                } else {
                    if was == ClipState::Error {
                        rt.state = ClipState::Idle;
                        rt.error = None;
                    }
                    self.clips.insert(clip.into(), rt);
                }
            }
            ClipHealth::Failed(reason) => {
                let active = matches!(was, ClipState::Playing | ClipState::Preparing);
                rt.state = ClipState::Error;
                rt.error = Some(reason);
                rt.pos = if active { pos } else { p.from };
                rt.black = active && p.on_end == OnEnd::Black;
                let taken_from = rt.taken_from.clone();
                self.clips.insert(clip.into(), rt);
                if active {
                    self.note_clip(now, clip, ClipEventKind::Failed);
                    if was == ClipState::Playing {
                        self.record_clip(now, clip, MediaOp::Stop);
                    }
                    self.follow_on_end(now, clip, p.on_end.clone(), taken_from)?;
                }
            }
        }
        Ok(())
    }

    /// The clip a press means: its `clip` argument, else the clip on the program, else the only
    /// clip there is.
    fn target_clip(&self, arg: Option<&Value>) -> Result<Id, String> {
        if let Some(c) = arg
            .and_then(|a| a.get("clip").or_else(|| a.get("id")).or(Some(a)))
            .and_then(Value::as_str)
        {
            return Ok(c.into());
        }
        if let Some(c) = self
            .program
            .as_deref()
            .and_then(|p| self.clips_in_scene(p).into_iter().next())
        {
            return Ok(c);
        }
        let all: Vec<&Id> = self
            .project
            .sources
            .iter()
            .filter(|s| matches!(s.kind, crate::scene::SourceKind::Media { .. }))
            .map(|s| &s.id)
            .collect();
        match all.as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err("there are no media clips".into()),
            _ => Err("say which clip (the 'clip' argument)".into()),
        }
    }

    fn media_press(&self, id: &str, arg: Option<&Value>) -> Result<(Id, MediaCommand), String> {
        let clip = self.target_clip(arg)?;
        let num = |k: &str| {
            arg.and_then(|a| a.get(k))
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("'{id}' needs '{k}'"))
        };
        let cmd = match id {
            "media_play" => MediaCommand::Play,
            "media_pause" => MediaCommand::Pause,
            "media_stop" => MediaCommand::Stop,
            "media_restart" => MediaCommand::Restart,
            "media_seek" => MediaCommand::Seek {
                position_us: match num("position_us") {
                    Ok(us) => us.max(0.0) as Micros,
                    Err(_) => (num("ms")?.max(0.0) * 1000.0) as Micros,
                },
            },
            "media_set_volume" => MediaCommand::Volume {
                volume: num("volume")? as f32,
            },
            _ => {
                // media_toggle: pause what plays, play what does not
                if self
                    .clips
                    .get(&clip)
                    .is_some_and(|c| c.state == ClipState::Playing)
                {
                    MediaCommand::Pause
                } else {
                    MediaCommand::Play
                }
            }
        };
        Ok((clip, cmd))
    }

    fn media_pool_press(&mut self, now: Micros, id: &str, a: &Value) -> Result<(), String> {
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        let num = |k: &str| a.get(k).and_then(Value::as_u64);
        let flag = |k: &str| a.get(k).and_then(Value::as_bool);
        // A bare string is the id (`media_remove "intro"`).
        let main = text("id")
            .or(text("clip"))
            .or(a.as_str())
            .filter(|i| !i.is_empty());
        match id {
            "media_import" => {
                // media_import {path, id?, name?, duration_us, size_bytes?, has_audio?, width?,
                //               height?, thumbnail?, clip?}: the host probes the file first.
                let path = text("path")
                    .filter(|p| !p.is_empty())
                    .ok_or("a media file needs a path")?;
                let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
                let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
                let mid = match main {
                    Some(m) => m.to_string(),
                    None => {
                        let base: String = stem
                            .chars()
                            .map(|c| {
                                if c.is_alphanumeric() || c == '-' {
                                    c
                                } else {
                                    '-'
                                }
                            })
                            .collect();
                        let base = if base.is_empty() {
                            "clip".to_string()
                        } else {
                            base
                        };
                        let mut cand = base.clone();
                        let mut n = 2;
                        while self.project.media.iter().any(|m| m.id == cand)
                            || self.project.sources.iter().any(|s| s.id == cand)
                        {
                            cand = format!("{base}-{n}");
                            n += 1;
                        }
                        cand
                    }
                };
                let make_clip = flag("clip").unwrap_or(true);
                if make_clip && self.project.sources.iter().any(|s| s.id == mid) {
                    return Err(StudioError::DuplicateSource(mid).to_string());
                }
                self.media_import(MediaItem {
                    id: mid.clone(),
                    name: text("name").unwrap_or(file).into(),
                    path: path.into(),
                    duration_us: num("duration_us").unwrap_or(0),
                    size_bytes: num("size_bytes").unwrap_or(0),
                    has_audio: flag("has_audio").unwrap_or(false),
                    width: num("width").map(|w| w as u32),
                    height: num("height").map(|h| h as u32),
                    thumbnail: text("thumbnail").map(String::from),
                })
                .map_err(|e| e.to_string())?;
                if make_clip {
                    let name = text("name").unwrap_or(stem).to_string();
                    self.add_source(Source {
                        id: mid,
                        name,
                        kind: crate::scene::SourceKind::Media {
                            path: path.into(),
                            looped: false,
                            start_at_us: 0,
                            end_at_us: None,
                            volume: 1.0,
                            audio: true,
                            on_end: OnEnd::Hold,
                            play_on_take: true,
                        },
                    })
                    .map_err(|e| e.to_string())?;
                }
                Ok(())
            }
            "media_remove" => {
                // The file and everything that plays it (see `remove_media`). The id is the
                // file's or a clip's. Refused while it is on air, in Preview, playing or part of
                // the recording that is running.
                let mid = main.ok_or("'media_remove' needs an id")?;
                if self.media_item_for(mid).is_none() {
                    // a clip with no pool file: only the clip and its scenes
                    let is_clip = self.project.sources.iter().any(|s| {
                        s.id == mid && matches!(s.kind, crate::scene::SourceKind::Media { .. })
                    });
                    if !is_clip {
                        return Err(StudioError::UnknownMedia(mid.into()).to_string());
                    }
                    return self.remove_source(mid).map_err(|e| e.to_string());
                }
                self.remove_media(mid).map_err(|e| e.to_string())
            }
            "media_scene" => {
                // a full-canvas scene over the clip, like `source_add` makes
                let cid = main.ok_or("'media_scene' needs a clip id")?;
                self.media_params(cid).map_err(|e| e.to_string())?;
                if self
                    .project
                    .scenes
                    .iter()
                    .any(|sc| sc.layers.len() == 1 && sc.layers[0].source == cid)
                {
                    return Ok(());
                }
                let name = self
                    .project
                    .sources
                    .iter()
                    .find(|s| s.id == cid)
                    .map_or(cid.to_string(), |s| s.name.clone());
                let mut sid = cid.to_string();
                let mut n = 2;
                while self.project.scenes.iter().any(|sc| sc.id == sid) {
                    sid = format!("{cid}-{n}");
                    n += 1;
                }
                self.project.scenes.push(Scene {
                    id: sid,
                    name,
                    layers: vec![Layer::full(cid)],
                });
                Ok(())
            }
            "media_set" => {
                // media_set {id, loop?, volume?, playOnTake?, onEnd?} (snake_case works too)
                let cid = main.ok_or("'media_set' needs a clip id")?;
                self.media_params(cid).map_err(|e| e.to_string())?;
                let on_end = match a.get("onEnd").or_else(|| a.get("on_end")) {
                    Some(v) => Some(
                        v.as_str()
                            .and_then(OnEnd::parse)
                            .ok_or("onEnd is hold, black, previous, next_cue or scene:<id>")?,
                    ),
                    None => None,
                };
                if let Some(OnEnd::Scene(to)) = &on_end {
                    if self.project.scene(to).is_none() {
                        return Err(StudioError::UnknownScene(to.clone()).to_string());
                    }
                }
                let volume = match a.get("volume") {
                    Some(v) => {
                        let v = v.as_f64().ok_or("volume must be a number")? as f32;
                        if !(0.0..=1.5).contains(&v) {
                            return Err("volume is 0 to 1.5".into());
                        }
                        Some(v)
                    }
                    None => None,
                };
                let play_on_take = a
                    .get("playOnTake")
                    .or_else(|| a.get("play_on_take"))
                    .and_then(Value::as_bool);
                // keep a playing clip where it is while its rules change
                let pos = self.clip_view(cid, now).map(|v| v.position_us);
                if let Some(src) = self.project.sources.iter_mut().find(|s| s.id == cid) {
                    if let crate::scene::SourceKind::Media {
                        looped,
                        volume: vol,
                        play_on_take: pot,
                        on_end: oe,
                        ..
                    } = &mut src.kind
                    {
                        if let Some(l) = flag("loop") {
                            *looped = l;
                        }
                        if let Some(v) = volume {
                            *vol = v;
                        }
                        if let Some(p) = play_on_take {
                            *pot = p;
                        }
                        if let Some(e) = on_end {
                            *oe = e;
                        }
                    }
                }
                if let (Some(pos), Some(rt)) = (pos, self.clips.get_mut(cid)) {
                    if rt.state == ClipState::Playing {
                        rt.pos = pos;
                        rt.since = now;
                    }
                }
                if let Some(v) = volume {
                    if let Some(rt) = self.clips.get_mut(cid) {
                        rt.volume = Some(v);
                    }
                    self.record_clip(now, cid, crate::edit::MediaOp::Volume { volume: v });
                }
                Ok(())
            }
            "cue_media" => {
                // cue_media {index, op: play|pause|stop|restart|null, clip}
                let index = num("index").ok_or("'cue_media' needs the cue's index")? as usize;
                if index >= self.runner.rundown().cues.len() {
                    return Err(format!("there is no step {index}"));
                }
                let op = a.get("op").and_then(Value::as_str);
                let command = match op {
                    None => None,
                    Some("play") => Some(MediaCommand::Play),
                    Some("pause") => Some(MediaCommand::Pause),
                    Some("stop") => Some(MediaCommand::Stop),
                    Some("restart") => Some(MediaCommand::Restart),
                    Some(o) => return Err(format!("'{o}' is not play, pause, stop or restart")),
                };
                let action = match command {
                    Some(command) => {
                        let clip = text("clip").ok_or("'cue_media' needs the clip")?;
                        self.media_params(clip).map_err(|e| e.to_string())?;
                        Some(CueAction::Media {
                            clip: clip.into(),
                            command,
                        })
                    }
                    None => None,
                };
                self.edit_rundown(|r| {
                    let cue = &mut r.cues[index];
                    cue.actions
                        .retain(|x| !matches!(x, CueAction::Media { .. }));
                    cue.actions.extend(action);
                    Ok(())
                })
            }
            _ => {
                // media_clip_add {id, media, name?, loop?, start_at_us?, end_at_us?, volume?,
                //                 audio?, on_end?, play_on_take?, scene?, scene_name?}
                let cid = main.ok_or("'media_clip_add' needs an id")?;
                let mid = text("media").ok_or("'media_clip_add' needs the pool file in 'media'")?;
                let item = self
                    .project
                    .media
                    .iter()
                    .find(|m| m.id == mid)
                    .ok_or_else(|| StudioError::UnknownMedia(mid.into()).to_string())?
                    .clone();
                let on_end = match a.get("on_end") {
                    Some(v) => v
                        .as_str()
                        .and_then(OnEnd::parse)
                        .ok_or("on_end is hold, black, previous, next_cue or scene:<id>")?,
                    None => OnEnd::Hold,
                };
                let source = Source {
                    id: cid.into(),
                    name: text("name").unwrap_or(&item.name).into(),
                    kind: crate::scene::SourceKind::Media {
                        path: item.path.clone(),
                        looped: flag("loop").unwrap_or(false),
                        start_at_us: num("start_at_us").unwrap_or(0),
                        end_at_us: num("end_at_us"),
                        volume: a.get("volume").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                        audio: flag("audio").unwrap_or(true),
                        on_end,
                        play_on_take: flag("play_on_take").unwrap_or(true),
                    },
                };
                if flag("scene").unwrap_or(true) {
                    let sn = text("scene_name").unwrap_or(&source.name).to_string();
                    self.add_source_scene(source, &sn)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                } else {
                    self.add_source(source).map_err(|e| e.to_string())
                }
            }
        }
    }
}

fn command_op(c: &MediaCommand) -> &'static str {
    match c {
        MediaCommand::Play => "play",
        MediaCommand::Pause => "pause",
        MediaCommand::Stop => "stop",
        MediaCommand::Restart => "restart",
        MediaCommand::Seek { .. } => "seek",
        MediaCommand::Volume { .. } => "volume",
    }
}

// ----- shows, presets, pause and pre-flight -----

pub(crate) fn slug(s: &str) -> String {
    let t: String = s
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    t.split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

impl Studio {
    /// The host tells the engine the wall-clock time (seconds since 1970) so the shows list can say
    /// what is still to come.
    pub fn set_wall_clock(&mut self, unix_secs: i64) {
        self.wall = Some(unix_secs);
    }

    /// The dated shows as an iCalendar (`.ics`) file.
    pub fn shows_ics(&self) -> String {
        crate::show::to_ics(&self.project.shows, self.wall.unwrap_or(0))
    }

    pub fn open_show(&self) -> Option<&Id> {
        self.open_show.as_ref()
    }

    pub fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    fn show_fields(&self, a: &Value, show: &mut crate::show::Show) -> Result<(), String> {
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        if let Some(v) = a.get("title") {
            show.title = v.as_str().ok_or("title is text")?.trim().to_string();
        }
        if show.title.is_empty() {
            return Err("a show needs a title".into());
        }
        if let Some(t) = text("description") {
            show.description = t.into();
        }
        if let Some(t) = text("notes") {
            show.notes = t.into();
        }
        match a.get("starts_at") {
            None => {}
            Some(Value::Null) => show.starts_at = None,
            Some(v) => show.starts_at = Some(v.as_i64().ok_or("starts_at is seconds since 1970")?),
        }
        match a.get("duration_min") {
            None => {}
            Some(Value::Null) => show.duration_min = None,
            Some(v) => {
                let m = v
                    .as_u64()
                    .filter(|m| (1..=1440).contains(m))
                    .ok_or("a show runs 1 to 1440 minutes")?;
                show.duration_min = Some(m as u32);
            }
        }
        match a.get("thumbnail") {
            None => {}
            Some(Value::Null) => show.thumbnail = None,
            Some(v) => {
                show.thumbnail = Some(v.as_str().ok_or("thumbnail is a path or data URL")?.into())
            }
        }
        match a.get("preset") {
            None => {}
            Some(Value::Null) => show.preset = None,
            Some(v) => {
                let p = v.as_str().ok_or("preset is a preset id")?;
                if !self.project.presets.contains_key(p) {
                    return Err(StudioError::UnknownPreset(p.into()).to_string());
                }
                show.preset = Some(p.into());
            }
        }
        if let Some(v) = a.get("destinations") {
            let list = v.as_array().ok_or("destinations is a list of ids")?;
            show.destinations = list
                .iter()
                .map(|d| {
                    d.as_str()
                        .map(String::from)
                        .ok_or("destinations is a list of ids")
                })
                .collect::<Result<_, _>>()?;
        }
        Ok(())
    }

    fn planning_press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), String> {
        let empty = Value::Null;
        let a = arg.unwrap_or(&empty);
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        let show_idx = |s: &Self| -> Result<usize, String> {
            let sid = a
                .get("id")
                .and_then(Value::as_str)
                .or(a.as_str())
                .ok_or("name the show by 'id'")?;
            s.project
                .shows
                .iter()
                .position(|x| x.id == sid)
                .ok_or_else(|| StudioError::UnknownShow(sid.into()).to_string())
        };
        match id {
            "wall_clock" => {
                let v = a
                    .get("unix")
                    .or(Some(a))
                    .and_then(Value::as_i64)
                    .ok_or("'wall_clock' needs 'unix' seconds")?;
                self.wall = Some(v);
                Ok(())
            }
            "show_add" => {
                let mut show = crate::show::Show::default();
                self.show_fields(a, &mut show)?;
                show.id = match text("id") {
                    Some("") => return Err("a show id cannot be empty".into()),
                    Some(i) => {
                        if self.project.shows.iter().any(|s| s.id == i) {
                            return Err(format!("a show called '{i}' already exists"));
                        }
                        i.to_string()
                    }
                    None => {
                        let base = slug(&show.title);
                        let base = if base.is_empty() {
                            "show".to_string()
                        } else {
                            base
                        };
                        let mut cand = base.clone();
                        let mut n = 2;
                        while self.project.shows.iter().any(|s| s.id == cand) {
                            cand = format!("{base}-{n}");
                            n += 1;
                        }
                        cand
                    }
                };
                self.project.shows.push(show);
                Ok(())
            }
            "show_edit" => {
                let i = show_idx(self)?;
                let mut show = self.project.shows[i].clone();
                self.show_fields(a, &mut show)?;
                self.project.shows[i] = show;
                Ok(())
            }
            "show_delete" => {
                let i = show_idx(self)?;
                let gone = self.project.shows.remove(i);
                if self.open_show.as_deref() == Some(gone.id.as_str()) {
                    self.open_show = None;
                }
                Ok(())
            }
            "show_duplicate" => {
                let i = show_idx(self)?;
                let mut copy = self.project.shows[i].clone();
                copy.title =
                    text("title").map_or_else(|| format!("{} (copy)", copy.title), String::from);
                if copy.title.trim().is_empty() {
                    return Err("a show needs a title".into());
                }
                copy.starts_at = None;
                let base = slug(&copy.title);
                let base = if base.is_empty() {
                    "show".to_string()
                } else {
                    base
                };
                let mut cand = base.clone();
                let mut n = 2;
                while self.project.shows.iter().any(|s| s.id == cand) {
                    cand = format!("{base}-{n}");
                    n += 1;
                }
                copy.id = cand;
                self.project.shows.insert(i + 1, copy);
                Ok(())
            }
            "show_open" => {
                let i = show_idx(self)?;
                let show = self.project.shows[i].clone();
                if let Some(p) = &show.preset {
                    self.apply_preset(now, p).map_err(|e| e.to_string())?;
                }
                if !show.destinations.is_empty() {
                    self.push_host_cue(
                        now,
                        "destinations",
                        json!({"type": "enable", "only": show.destinations}),
                    );
                }
                self.open_show = Some(show.id);
                Ok(())
            }
            "preset_save" => {
                let name = text("name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .ok_or("a preset needs a name")?
                    .to_string();
                let pid = match text("id") {
                    Some(i) if !i.is_empty() => i.to_string(),
                    Some(_) => return Err("a preset id cannot be empty".into()),
                    None => {
                        let base = slug(&name);
                        let base = if base.is_empty() {
                            "preset".to_string()
                        } else {
                            base
                        };
                        let mut cand = base.clone();
                        let mut n = 2;
                        while self.project.presets.contains_key(&cand) {
                            cand = format!("{base}-{n}");
                            n += 1;
                        }
                        cand
                    }
                };
                let destinations: Vec<Id> = match a.get("destinations") {
                    None => vec![],
                    Some(v) => v
                        .as_array()
                        .ok_or("destinations is a list of ids")?
                        .iter()
                        .map(|d| {
                            d.as_str()
                                .map(String::from)
                                .ok_or("destinations is a list of ids")
                        })
                        .collect::<Result<_, _>>()?,
                };
                let p = &self.project;
                let preset = crate::show::Preset {
                    id: pid.clone(),
                    name,
                    scenes: p.scenes.clone(),
                    scene_layouts: p.scene_layouts.clone(),
                    layouts: p.layouts.clone(),
                    bug: p.bug.clone(),
                    output_formats: p.output_formats.clone(),
                    rundown: p.rundown.clone(),
                    default_transition: self.transition.clone(),
                    audio: a.get("audio").cloned().unwrap_or(Value::Null),
                    destinations,
                };
                self.project.presets.insert(pid.clone(), preset);
                self.active_preset = Some(pid);
                Ok(())
            }
            "preset_apply" => {
                let pid = text("id").or(a.as_str()).ok_or("name the preset by 'id'")?;
                self.apply_preset(now, pid).map_err(|e| e.to_string())
            }
            "preset_delete" => {
                let pid = text("id").or(a.as_str()).ok_or("name the preset by 'id'")?;
                if self.project.presets.remove(pid).is_none() {
                    return Err(StudioError::UnknownPreset(pid.into()).to_string());
                }
                for s in &mut self.project.shows {
                    if s.preset.as_deref() == Some(pid) {
                        s.preset = None;
                    }
                }
                if self.active_preset.as_deref() == Some(pid) {
                    self.active_preset = None;
                }
                Ok(())
            }
            "pause" => {
                let on = a.get("on").or(Some(a)).and_then(Value::as_bool);
                let want = on.unwrap_or(self.paused.is_none());
                if !want {
                    return self.unpause(now).map_err(|e| e.to_string());
                }
                let recording = match text("recording") {
                    None => None,
                    Some("pause") => Some(crate::show::PauseRecording::Pause),
                    Some("continue") => Some(crate::show::PauseRecording::Continue),
                    Some(o) => return Err(format!("'{o}' is not pause or continue")),
                };
                self.pause(now, text("scene"), recording)
                    .map_err(|e| e.to_string())
            }
            "pause_set" => {
                let mut cfg = self.project.pause.clone();
                match a.get("scene") {
                    None => {}
                    Some(Value::Null) => cfg.scene = None,
                    Some(v) => {
                        let sc = v.as_str().ok_or("scene is a scene id")?;
                        if self.project.scene(sc).is_none() {
                            return Err(StudioError::UnknownScene(sc.into()).to_string());
                        }
                        cfg.scene = Some(sc.into());
                    }
                }
                match text("recording") {
                    None => {}
                    Some("pause") => cfg.recording = crate::show::PauseRecording::Pause,
                    Some("continue") => cfg.recording = crate::show::PauseRecording::Continue,
                    Some(o) => return Err(format!("'{o}' is not pause or continue")),
                }
                self.project.pause = cfg;
                Ok(())
            }
            _ => {
                // preflight_inputs {...}
                let inputs: crate::show::PreflightInputs = serde_json::from_value(a.clone())
                    .map_err(|e| format!("bad pre-flight facts: {e}"))?;
                self.preflight_inputs = Some(inputs);
                Ok(())
            }
        }
    }

    fn push_host_cue(&mut self, now: Micros, target: &str, payload: Value) {
        if self.host_cues.len() >= 1024 {
            self.host_cues.remove(0);
        }
        self.host_cues.push(HostCue {
            at: now,
            target: target.into(),
            payload,
            origin: Origin::Manual,
        });
    }

    /// Bring a saved preset back: scenes, layouts, the bug, the rundown and the default
    /// transition replace the current ones; the host is told the audio state and destinations to
    /// restore (host cues for `audio` and `destinations`). Refused when a scene needs a source
    /// that is not here, or the scene on air or in preview is not in the preset.
    pub fn apply_preset(&mut self, now: Micros, id: &str) -> Result<(), StudioError> {
        let p = self
            .project
            .presets
            .get(id)
            .cloned()
            .ok_or_else(|| StudioError::UnknownPreset(id.into()))?;
        for sc in &p.scenes {
            for l in &sc.layers {
                if !self.project.sources.iter().any(|s| s.id == l.source) {
                    return Err(StudioError::BadPreset(format!(
                        "'{}' needs the source '{}', which is not here",
                        p.name, l.source
                    )));
                }
            }
        }
        for (what, scene) in [("on air", &self.program), ("in preview", &self.preview)] {
            if let Some(s) = scene {
                if !p.scenes.iter().any(|x| &x.id == s) {
                    return Err(StudioError::BadPreset(format!(
                        "the scene '{s}' is {what} but not in '{}'; take another scene first",
                        p.name
                    )));
                }
            }
        }
        self.project.scenes = p.scenes;
        self.project.scene_layouts = p.scene_layouts;
        self.project.layouts = p.layouts;
        self.project.bug = p.bug;
        self.project.output_formats = p.output_formats;
        self.bug_rt.clear();
        self.project.rundown = p.rundown.clone();
        self.project.rundown_name = None;
        self.runner.set_rundown(p.rundown);
        self.runner.reset();
        self.rundown_undo.clear();
        self.rundown_redo.clear();
        self.transition = p.default_transition.clone();
        self.project.default_transition = p.default_transition;
        self.live_layouts.clear();
        self.active_preset = Some(id.into());
        if !p.audio.is_null() {
            self.push_host_cue(now, "audio", json!({"type": "restore", "state": p.audio}));
        }
        if !p.destinations.is_empty() {
            self.push_host_cue(
                now,
                "destinations",
                json!({"type": "enable", "only": p.destinations}),
            );
        }
        Ok(())
    }

    /// Hold the program on a scene (the one given, else the project's pause scene, else the
    /// standby scene) without ending the show. The stream goes on; the recording pauses or
    /// goes on as asked (the project's setting when `None`).
    pub fn pause(
        &mut self,
        now: Micros,
        scene: Option<&str>,
        recording: Option<crate::show::PauseRecording>,
    ) -> Result<(), StudioError> {
        if self.paused.is_some() {
            return Err(StudioError::AlreadyPaused);
        }
        if self.on_standby {
            return Err(StudioError::AlreadyStandby);
        }
        let hold: Id = match scene {
            Some(s) => s.into(),
            None => self
                .project
                .pause
                .scene
                .clone()
                .filter(|s| self.project.scene(s).is_some())
                .or_else(|| self.standby_scene())
                .unwrap_or_else(|| self.ensure_builtin_scene("pause_card")),
        };
        self.has_scene(&hold)?;
        let mode = recording.unwrap_or(self.project.pause.recording);
        let pause_rec = mode == crate::show::PauseRecording::Pause;
        let mut recording_paused = false;
        if pause_rec {
            if let Some(rec) = &mut self.recording {
                rec.paused_since = Some(now);
                recording_paused = true;
            }
        }
        let return_to = self.program.clone();
        self.paused = Some(Paused {
            return_to,
            recording_paused,
        });
        self.switch(now, &hold, Some(Transition::Cut), Origin::Manual)
    }

    /// Come back from a pause to the scene that was on.
    pub fn unpause(&mut self, now: Micros) -> Result<(), StudioError> {
        let p = self.paused.take().ok_or(StudioError::NotPaused)?;
        if p.recording_paused {
            if let Some(rec) = &mut self.recording {
                if let Some(since) = rec.paused_since.take() {
                    rec.paused_total += now.saturating_sub(since);
                }
            }
        }
        match p.return_to.filter(|r| self.project.scene(r).is_some()) {
            Some(back) => self.switch(now, &back, None, Origin::Manual),
            None => Ok(()),
        }
    }

    /// The pre-flight checks now (see `design/STUDIO-PROTOCOL.md`, "Before going live").
    pub fn preflight(&self) -> Vec<crate::show::Check> {
        use crate::scene::SourceKind;
        let scenes_with = |src: &str| -> Vec<Id> {
            self.project
                .scenes
                .iter()
                .filter(|sc| {
                    sc.layers.iter().any(|l| l.visible && l.source == src)
                        || self
                            .project
                            .scene_layouts
                            .get(&sc.id)
                            .is_some_and(|u| u.slots.values().any(|v| v == src))
                })
                .map(|sc| sc.id.clone())
                .collect()
        };
        let live_sources = self
            .project
            .sources
            .iter()
            .filter(|s| {
                matches!(
                    s.kind,
                    SourceKind::Camera { .. }
                        | SourceKind::Phone { .. }
                        | SourceKind::Ndi { .. }
                        | SourceKind::Screen { .. }
                        | SourceKind::Window { .. }
                )
            })
            .map(|s| (s.id.clone(), s.name.clone(), scenes_with(&s.id)))
            .filter(|(_, _, scenes)| !scenes.is_empty())
            .collect();
        let show_minutes = self
            .open_show
            .as_ref()
            .and_then(|id| self.project.shows.iter().find(|s| &s.id == id))
            .and_then(|s| s.duration_min);
        let facts = crate::show::PreflightFacts {
            program: self.program.as_ref(),
            preview: self.preview.as_ref(),
            live_sources,
            problems: self.project.problems(),
            show_minutes,
        };
        crate::show::preflight(self.preflight_inputs.as_ref(), &facts)
    }
}

// ----- the pause card and engine-made pictures -----

impl Studio {
    /// The pause card's words, logo and countdown target (show time), for the compositor.
    pub fn pause_card(&self) -> (&str, Option<&str>, Option<Micros>) {
        let c = &self.project.pause.card;
        (&c.message, c.logo.as_deref(), self.pause_countdown_to)
    }

    /// A scene over a picture the engine draws itself (`pause_card` or `visualizer`), made once:
    /// returns its id (`pause-card` or `audio-only`). The source is `SourceKind::Generated`.
    pub fn ensure_builtin_scene(&mut self, source: &str) -> Id {
        let scene_id = if source == "visualizer" {
            "audio-only"
        } else {
            "pause-card"
        };
        self.project.add_builtin_scenes();
        scene_id.into()
    }

    /// The engine-made scenes (`pause-card`, `audio-only`) stay out of the strip until they are
    /// used: on air, in preview, named by a cue or by the pause setting, or the pause in progress.
    fn scene_hidden(&self, id: &str) -> bool {
        if !["pause-card", "audio-only"].contains(&id) {
            return false;
        }
        let named = self.project.rundown.cues.iter().any(|c| {
            c.actions
                .iter()
                .any(|a| matches!(a, CueAction::Scene { scene, .. } if scene == id))
        });
        !(self.program.as_deref() == Some(id)
            || self.preview.as_deref() == Some(id)
            || self.project.pause.scene.as_deref() == Some(id)
            || named)
    }

    pub fn visualizer_style(&self) -> crate::show::VisualizerStyle {
        self.project.visualizer
    }

    fn card_press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), String> {
        let empty = Value::Null;
        let a = arg.unwrap_or(&empty);
        match id {
            "builtin_scene_add" => {
                let src = a
                    .get("source")
                    .and_then(Value::as_str)
                    .or(a.as_str())
                    .ok_or("'builtin_scene_add' needs 'source'")?;
                if !["pause_card", "visualizer"].contains(&src) {
                    return Err(format!("'{src}' is not pause_card or visualizer"));
                }
                self.ensure_builtin_scene(src);
                Ok(())
            }
            _ => {
                // pause_card_set {message?, logo?: path|null, countdown_s?: seconds from now|null}
                let mut card = self.project.pause.card.clone();
                if let Some(m) = a.get("message") {
                    let m = m.as_str().ok_or("message is text")?;
                    if m.chars().count() > 200 {
                        return Err("the message is at most 200 characters".into());
                    }
                    card.message = m.to_string();
                }
                match a.get("logo") {
                    None => {}
                    Some(Value::Null) => card.logo = None,
                    Some(v) => {
                        let l = v.as_str().ok_or("logo is a path")?;
                        if l.is_empty() {
                            card.logo = None;
                        } else {
                            let ext = l
                                .rsplit('.')
                                .next()
                                .unwrap_or_default()
                                .to_ascii_lowercase();
                            if !["png", "svg", "webp", "jpg", "jpeg"].contains(&ext.as_str()) {
                                return Err(format!("'{l}' is not a png, svg, webp or jpg"));
                            }
                            card.logo = Some(l.to_string());
                        }
                    }
                }
                let countdown = match a.get("countdown_s") {
                    None => self.pause_countdown_to,
                    Some(Value::Null) => None,
                    Some(v) => {
                        let s = v.as_f64().ok_or("countdown_s is a number of seconds")?;
                        if !(0.0..=86_400.0).contains(&s) {
                            return Err("a countdown is 0 to 86400 seconds".into());
                        }
                        (s > 0.0).then(|| now + (s * 1e6) as Micros)
                    }
                };
                self.project.pause.card = card;
                self.pause_countdown_to = countdown;
                Ok(())
            }
        }
    }
}

// ----- output formats and thumbnails -----

impl Studio {
    /// The shape of an output, when it is not the canvas's own.
    pub fn output_format(
        &self,
        output: crate::bug::OutputKind,
    ) -> Option<&crate::outformat::OutputFormat> {
        self.project
            .output_formats
            .get(crate::outformat::output_name(output))
    }

    /// What thumbnails the shells want now (the union of every shell's live request): the host
    /// hands it to the compositor each tick.
    pub fn thumbnail_request(&self, now: Micros) -> Option<ThumbWatch> {
        let mut out = ThumbWatch::default();
        for (w, at) in self.thumb_watch.values() {
            if now.saturating_sub(*at) > THUMB_TTL {
                continue;
            }
            for s in &w.sources {
                if !out.sources.contains(s) {
                    out.sources.push(s.clone());
                }
            }
            for s in &w.scenes {
                if !out.scenes.contains(s) {
                    out.scenes.push(s.clone());
                }
            }
            out.max_w = out.max_w.max(w.max_w);
            out.fps = out.fps.max(w.fps);
        }
        out.sources.sort();
        out.scenes.sort();
        (!out.sources.is_empty() || !out.scenes.is_empty()).then_some(out)
    }

    /// One `source_orient` item per project source: how it is turned, mirrored and cropped, its kind, the scenes that show
    /// it, whether it is on air or next, and whether the Effects panel offers it (`adjustable`, decided here once so the
    /// shells cannot disagree: a picture source that is in a scene, or that is not a scene's leftover placeholder).
    fn source_orient_items(&self) -> Vec<Value> {
        const PICTURES: [&str; 7] = [
            "camera", "phone", "ndi", "screen", "window", "image", "media",
        ];
        let p = &self.project;
        // The sources each scene draws (visible layers or layout tiles), in project order.
        let shown: Vec<(&crate::scene::Scene, Vec<Id>)> = p
            .scenes
            .iter()
            .map(|sc| {
                let ids = self
                    .scene_tiles_unmarked(&sc.id, self.last_now)
                    .into_iter()
                    .filter(|t| t.layer.visible)
                    .map(|t| t.layer.source)
                    .collect();
                (sc, ids)
            })
            .collect();
        let in_scene = |scene: Option<&Id>, source: &str| {
            scene.is_some_and(|id| {
                shown
                    .iter()
                    .any(|(sc, ids)| &sc.id == id && ids.iter().any(|i| i == source))
            })
        };
        p.sources
            .iter()
            .map(|s| {
                let o = p.orientations.get(&s.id).copied().unwrap_or_default();
                let kind = serde_json::to_value(&s.kind)
                    .ok()
                    .and_then(|v| v["type"].as_str().map(String::from))
                    .unwrap_or_default();
                let scenes: Vec<Value> = shown
                    .iter()
                    .filter(|(_, ids)| ids.iter().any(|i| i == &s.id))
                    .map(|(sc, _)| json!({"id": sc.id, "name": sc.name}))
                    .collect();
                let placeholder = scenes.is_empty() && p.scene(&s.id).is_some();
                let adjustable = PICTURES.contains(&kind.as_str()) && !placeholder;
                let mut item = json!({
                    "kind": "source_orient", "id": s.id, "name": s.name,
                    "turn_deg": o.turn_deg, "mirror": o.mirror,
                    "crop": {"left": o.crop.left, "top": o.crop.top, "right": o.crop.right, "bottom": o.crop.bottom},
                    "adjustable": adjustable,
                });
                // Every slim poll carries these items and its byte budget is tight (slim_state): a source that cannot be
                // framed says only that, and `scenes`, `on_air` and `next` are left out when empty or false. Clients read
                // a missing one as empty or false.
                if adjustable {
                    item["source_kind"] = json!(kind);
                    if !scenes.is_empty() {
                        item["scenes"] = Value::Array(scenes);
                    }
                    if in_scene(self.program.as_ref(), &s.id) {
                        item["on_air"] = json!(true);
                    }
                    if in_scene(self.preview.as_ref(), &s.id) {
                        item["next"] = json!(true);
                    }
                }
                item
            })
            .collect()
    }

    /// The host made a new picture for `id`: its version goes up (shells compare the versions in
    /// the state and fetch only the pictures that changed).
    pub fn note_thumbnail(&mut self, id: &str) {
        *self.thumb_versions.entry(id.into()).or_insert(0) += 1;
    }

    fn format_press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), String> {
        let empty = Value::Null;
        let a = arg.unwrap_or(&empty);
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        match id {
            "output_format_set" => {
                // output_format_set {output, preset: "wide"|"vertical"|"square"|"portrait" | {w,h},
                //                    crop?: "center"|"follow_program"|{mode:"manual",rect}|{mode:"follow_source",id},
                //                    follow_speed?}
                let name = text("output").ok_or("'output_format_set' needs 'output'")?;
                if crate::outformat::parse_output(name).is_none() {
                    return Err(format!(
                        "'{name}' is not stream, recording, vcam, ndi, srt or preview"
                    ));
                }
                let old = self.project.output_formats.get(name).cloned();
                let (width, height, preset) = match a.get("preset") {
                    Some(Value::String(p)) => {
                        let pr = crate::outformat::CanvasPreset::parse(p).ok_or_else(|| {
                            format!("'{p}' is not wide, vertical, square or portrait")
                        })?;
                        let (w, h) = pr.size();
                        (w, h, Some(pr))
                    }
                    Some(Value::Object(o)) => {
                        let g = |k: &str| {
                            o.get(k)
                                .and_then(Value::as_u64)
                                .ok_or(format!("a size needs '{k}'"))
                        };
                        (g("w")? as u32, g("h")? as u32, None)
                    }
                    Some(_) => return Err("preset is a name or {w, h}".into()),
                    None => match &old {
                        Some(o) => (o.width, o.height, o.preset),
                        None => return Err("'output_format_set' needs a preset or a size".into()),
                    },
                };
                let crop = match a.get("crop") {
                    None => old.as_ref().map_or(crate::outformat::Crop::Center, |o| o.crop.clone()),
                    Some(Value::String(c)) => match c.as_str() {
                        "center" => crate::outformat::Crop::Center,
                        "follow_program" => crate::outformat::Crop::FollowProgram,
                        other => return Err(format!("'{other}' is not center or follow_program (use an object for manual and follow_source)")),
                    },
                    Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("bad crop: {e}"))?,
                };
                let follow_speed = match a.get("follow_speed") {
                    None => old.as_ref().map_or(0.12, |o| o.follow_speed),
                    Some(v) => v.as_f64().ok_or("follow_speed is a number")? as f32,
                };
                let f = crate::outformat::OutputFormat {
                    width,
                    height,
                    preset,
                    crop,
                    follow_speed,
                };
                if let Some(p) = f.problems().into_iter().next() {
                    return Err(p);
                }
                if let crate::outformat::Crop::FollowSource { id } = &f.crop {
                    if !self.project.sources.iter().any(|s| &s.id == id) {
                        return Err(StudioError::UnknownSource(id.clone()).to_string());
                    }
                }
                self.project.output_formats.insert(name.to_string(), f);
                Ok(())
            }
            "output_format_clear" => {
                let name = text("output")
                    .or(a.as_str())
                    .ok_or("'output_format_clear' needs 'output'")?;
                self.project
                    .output_formats
                    .remove(name)
                    .map(|_| ())
                    .ok_or_else(|| format!("'{name}' has no format of its own"))
            }
            "thumbnails_watch" => {
                // thumbnails_watch {client?, sources?, scenes?, max_w?, fps?}: renew it about every 5 s
                let list = |k: &str| -> Result<Vec<Id>, String> {
                    match a.get(k) {
                        None => Ok(vec![]),
                        Some(v) => v
                            .as_array()
                            .ok_or(format!("{k} is a list of ids"))?
                            .iter()
                            .map(|i| {
                                i.as_str()
                                    .map(String::from)
                                    .ok_or(format!("{k} is a list of ids"))
                            })
                            .collect(),
                    }
                };
                let sources = list("sources")?;
                let scenes = list("scenes")?;
                if let Some(s) = sources
                    .iter()
                    .find(|s| !self.project.sources.iter().any(|x| &&x.id == s))
                {
                    return Err(StudioError::UnknownSource(s.clone()).to_string());
                }
                if let Some(s) = scenes.iter().find(|s| self.project.scene(s).is_none()) {
                    return Err(StudioError::UnknownScene(s.clone()).to_string());
                }
                if sources.len() + scenes.len() > 64 {
                    return Err("at most 64 thumbnails at a time".into());
                }
                let max_w = a.get("max_w").and_then(Value::as_u64).unwrap_or(160);
                let fps = a.get("fps").and_then(Value::as_u64).unwrap_or(5);
                if !(32..=640).contains(&max_w) {
                    return Err("max_w is 32 to 640 pixels".into());
                }
                if !(1..=15).contains(&fps) {
                    return Err("fps is 1 to 15".into());
                }
                let client = text("client").unwrap_or("default").to_string();
                self.thumb_watch.insert(
                    client,
                    (
                        ThumbWatch {
                            sources,
                            scenes,
                            max_w: max_w as u32,
                            fps: fps as u32,
                        },
                        now,
                    ),
                );
                Ok(())
            }
            _ => {
                let client = text("client").or(a.as_str()).unwrap_or("default");
                self.thumb_watch.remove(client);
                Ok(())
            }
        }
    }
}

// ----- overlays, guests and comments -----

impl Studio {
    /// The state items of the title designer: the shipped and saved designs, the fonts, the
    /// animations, and `titles`, one list of everything a person can put on screen with the
    /// same shape for each (see design/STUDIO-PROTOCOL.md).
    fn title_items(&self) -> Vec<Value> {
        use crate::design::{ANIM_KINDS, BUNDLED_FONTS, EASINGS};
        let p = &self.project;
        let mut out: Vec<Value> = Vec::new();
        fn name_of<T: serde::Serialize>(v: &T) -> String {
            serde_json::to_value(v)
                .ok()
                .and_then(|j| j.as_str().map(String::from))
                .unwrap_or_default()
        }
        let mut gallery: Vec<Value> = Vec::new();
        let place = |a: crate::bug::Anchor, m: f32, s: f32, aspect: f32| json!({"anchor": a, "margin_pct": m, "size_pct": s, "aspect": aspect});
        // A request the page sends as it is to get this design's picture (op design_preview).
        let thumb = |id: &str| json!({"op": "design_preview", "preset": id, "width": 320, "moment": "hold"});
        for sp in crate::design_presets::presets() {
            let d = (sp.design)();
            out.push(json!({
                "kind": "design_preset", "id": sp.id, "name": sp.name, "group": sp.group, "own": false,
                "place": place(sp.anchor, sp.margin_pct, sp.size_pct, d.aspect),
                "fields": d.fields, "thumbnail": thumb(sp.id),
            }));
            gallery.push(json!({
                "source": "design_preset", "type": sp.group, "id": sp.id, "name": sp.name, "own": false,
                "thumbnail": thumb(sp.id),
                "add": {"press": "design_add", "arg": {"preset": sp.id}},
            }));
        }
        for sd in &p.design_presets {
            out.push(json!({
                "kind": "design_preset", "id": sd.id, "name": sd.name, "group": sd.group, "own": true,
                "place": place(sd.anchor, sd.margin_pct, sd.size_pct, sd.design.aspect),
                "fields": sd.design.fields, "thumbnail": thumb(&sd.id),
            }));
            gallery.push(json!({
                "source": "design_preset", "type": sd.group, "id": sd.id, "name": sd.name, "own": true,
                "thumbnail": thumb(&sd.id),
                "add": {"press": "design_add", "arg": {"preset": sd.id}},
                "delete": {"press": "design_delete_preset", "arg": {"preset": sd.id}},
            }));
        }
        let area =
            |id: &str, a: crate::bug::SafeArea| json!({"id": id, "inset_pct": a.inset() * 100.0});
        out.push(json!({"kind": "design_safe_area", "current": serde_json::to_value(p.bug.safe_area).unwrap_or(Value::Null),
            "options": [area("off", crate::bug::SafeArea::Off), area("action", crate::bug::SafeArea::Action), area("title", crate::bug::SafeArea::Title)]}));
        for (name, style, bold) in BUNDLED_FONTS {
            out.push(json!({"kind": "design_font", "family": name, "style": style, "bold": bold, "weights": if bold { vec![400, 700] } else { vec![400] }, "source": "bundled"}));
        }
        out.push(json!({
            "kind": "design_anim",
            "anims": ANIM_KINDS.iter().map(|(k, l)| json!({"id": name_of(k), "label": l})).collect::<Vec<_>>(),
            "easings": EASINGS.iter().map(|(k, l)| json!({"id": name_of(k), "label": l})).collect::<Vec<_>>(),
        }));
        // What can be added to a design as a layer: send `layer` to `design_layer_add` with the title's id.
        for (id, label, layer) in crate::design::layer_templates() {
            out.push(
                json!({"kind": "design_layer_kind", "id": id, "label": label,
                "add": {"press": "design_layer_add", "layer": layer}}),
            );
        }
        // What is already in the project: designed titles and the other overlays.
        for o in &p.overlays {
            let on = self.overlay_on(&o.id);
            let (source, typ) = if o.kind == OverlayKind::Design {
                (
                    "design",
                    o.preset
                        .as_deref()
                        .and_then(|pr| {
                            crate::design_presets::preset(pr).map(|x| x.group.to_string())
                        })
                        .unwrap_or_else(|| "own".into()),
                )
            } else {
                ("overlay", name_of(&o.kind))
            };
            let (show, hide) = if o.kind == OverlayKind::Design {
                ("design_show", "design_hide")
            } else {
                ("overlay_show", "overlay_hide")
            };
            gallery.push(json!({
                "source": source, "type": typ, "id": o.id, "name": o.name, "on": on,
                "outputs": serde_json::to_value(o.outputs).unwrap_or(Value::Null),
                "show": {"press": show, "arg": {"id": o.id}},
                "hide": {"press": hide, "arg": {"id": o.id}},
                "toggle": {"press": format!("overlay_toggle:{}", o.id), "arg": null},
            }));
        }
        // The overlay kinds worth keeping as presets; the lower thirds and the social handle are
        // replaced by the designs above.
        for op in &crate::overlay::PRESETS {
            if [
                "lower-third-classic",
                "lower-third-minimal",
                "social-handle",
            ]
            .contains(&op.id)
            {
                continue;
            }
            gallery.push(json!({
                "source": "overlay_preset", "type": name_of(&op.kind), "id": op.id, "name": op.name,
                "add": {"press": "overlay_add", "arg": {"preset": op.id}},
            }));
        }
        // HTML templates the person added (the two built in ones are replaced by designs).
        let builtin = crate::title::builtin_templates();
        for t in &p.titles {
            if builtin.contains(t) {
                continue;
            }
            gallery.push(json!({
                "source": "template", "type": "html", "id": t.id, "name": t.name,
                "fields": t.fields,
                "show": {"press": format!("title:{}", t.id), "arg": null},
                "hide": {"press": "title_off", "arg": null},
            }));
        }
        // The logo bug.
        for m in &p.bug.marks {
            gallery.push(json!({
                "source": "bug", "type": "logo", "id": m.id, "name": m.id, "on": m.enabled,
                "outputs": serde_json::to_value(m.outputs).unwrap_or(Value::Null),
                "show": {"press": "bug_enable", "arg": {"mark": m.id, "on": true}},
                "hide": {"press": "bug_enable", "arg": {"mark": m.id, "on": false}},
            }));
        }
        out.push(json!({"kind": "titles", "gallery": gallery}));
        out
    }
}

/// A guest of the show: a remote person whose picture arrives as a source. The guest's `id` is
/// also the id of its source and its scene.
#[derive(Clone, Debug, PartialEq)]
struct Guest {
    id: Id,
    admitted: bool,
    muted: bool,
}

/// A viewer's comment, as a platform delivered it.
#[derive(Clone, Debug, PartialEq)]
struct Comment {
    id: String,
    author: String,
    text: String,
    platform: String,
    at: i64,
    pinned: bool,
    hidden: bool,
}

const MAX_COMMENTS: usize = 500;

impl Studio {
    pub(crate) fn note_overlay(&mut self, now: Micros, id: &str, op: crate::edit::OverlayOp) {
        if let Some(rec) = &mut self.recording {
            let mut op = op;
            // A running countdown names the engine clock; the edit list is on the recording's.
            if let crate::edit::OverlayOp::Set { def } = &mut op {
                if let Some(crate::overlay::Countdown {
                    state: crate::overlay::CountState::Running { since, .. },
                    ..
                }) = def.countdown.as_mut()
                {
                    *since = rec.at(*since);
                }
            }
            rec.edit.record_overlay(crate::edit::OverlayEvent {
                at: rec.at(now),
                overlay: id.into(),
                op,
            });
        }
    }

    pub fn overlay_on(&self, id: &str) -> bool {
        self.overlays_rt
            .get(id)
            .is_some_and(|r| r.hiding_at.is_none())
    }

    /// Put an overlay on air (again from its start if it is already on or coming down).
    pub fn overlay_show(&mut self, now: Micros, id: &str) -> Result<(), StudioError> {
        if !self.project.overlays.iter().any(|o| o.id == id) {
            return Err(StudioError::UnknownOverlay(id.into()));
        }
        // A countdown goes up with its clock where its settings say (running, or waiting for Start).
        if let Some(i) = self.project.overlays.iter().position(|o| o.id == id) {
            if let Some(c) = self.project.overlays[i].countdown.as_mut() {
                c.on_show();
                let def = self.project.overlays[i].clone();
                self.note_overlay(now, id, crate::edit::OverlayOp::Set { def });
            }
        }
        self.overlays_rt.insert(
            id.into(),
            crate::overlay::OverlayRt {
                shown_at: now,
                hiding_at: None,
            },
        );
        self.note_overlay(now, id, crate::edit::OverlayOp::Show);
        Ok(())
    }

    /// Take an overlay (every overlay when `None`) down with its animation.
    pub fn overlay_hide(&mut self, now: Micros, id: Option<&str>) -> Result<(), StudioError> {
        let ids: Vec<Id> = match id {
            Some(i) => {
                if !self.project.overlays.iter().any(|o| o.id == i) {
                    return Err(StudioError::UnknownOverlay(i.into()));
                }
                vec![i.into()]
            }
            None => self.overlays_rt.keys().cloned().collect(),
        };
        for i in ids {
            if let Some(rt) = self.overlays_rt.get_mut(&i) {
                if rt.hiding_at.is_none() {
                    rt.hiding_at = Some(now);
                    self.note_overlay(now, &i, crate::edit::OverlayOp::Hide);
                }
            }
        }
        Ok(())
    }

    /// The overlays to draw on `output` at `now`, bottom first, in the order they went up.
    pub fn overlay_layers(
        &self,
        now: Micros,
        output: crate::bug::OutputKind,
    ) -> Vec<crate::overlay::OverlayDraw> {
        let mut order: Vec<(&Id, &crate::overlay::OverlayRt)> = self.overlays_rt.iter().collect();
        order.sort_by_key(|(_, r)| r.shown_at);
        let view = self.stage_view(now);
        order
            .into_iter()
            .filter_map(|(id, rt)| {
                let o = self.project.overlays.iter().find(|o| &o.id == id)?;
                if !o.outputs.has(output) {
                    return None;
                }
                // Only this stage's and the global ones; across a transition each fades with its stage.
                let share = view.weight(o.scene.as_deref());
                if share <= 0.0 {
                    return None;
                }
                let mut d = rt.draw(o, now, self.wall, self.project.bug.safe_area)?;
                d.alpha *= share;
                Some(d)
            })
            .collect()
    }

    /// The stage on air at `now`, and how far a transition between two stages has got.
    pub fn stage_view(&self, now: Micros) -> crate::overlay::StageView<'_> {
        if let Some(a) = &self.active {
            let dur = a.transition.duration_us();
            let el = now.saturating_sub(a.start);
            if dur > 0 && el < dur {
                return crate::overlay::StageView {
                    from: a.from.as_deref(),
                    to: Some(a.to.as_str()),
                    progress: el as f32 / dur as f32,
                };
            }
        }
        crate::overlay::StageView::settled(self.program.as_deref())
    }

    /// Take down what has finished coming down or has run its hold, called from `tick`.
    fn overlay_tick(&mut self, now: Micros) {
        let mut hide: Vec<(Id, Micros)> = Vec::new();
        let mut gone: Vec<Id> = Vec::new();
        for (id, rt) in &self.overlays_rt {
            let Some(o) = self.project.overlays.iter().find(|o| &o.id == id) else {
                gone.push(id.clone());
                continue;
            };
            match rt.hiding_at {
                Some(h) if now >= h + o.anim_out.duration_us => gone.push(id.clone()),
                Some(_) => {}
                None => {
                    if let Some(at) = rt.auto_hide_at(o, self.wall).filter(|a| *a <= now) {
                        hide.push((id.clone(), at));
                    }
                }
            }
        }
        for (id, at) in hide {
            if let Some(rt) = self.overlays_rt.get_mut(&id) {
                rt.hiding_at = Some(at);
            }
            self.note_overlay(at, &id, crate::edit::OverlayOp::Hide);
        }
        for id in gone {
            self.overlays_rt.remove(&id);
        }
    }

    /// For an editor's drag: where a designed title's box is on the program canvas, and where each
    /// anchor would put it (the snap targets), all as fractions of the frame.
    fn title_box(&self, o: &crate::overlay::Overlay, aspect: f32) -> Value {
        use crate::bug::Anchor as A;
        let canvas = (self.project.canvas.width, self.project.canvas.height);
        let content = (1000, ((1000.0 * aspect).round() as u32).max(1));
        let safe = self.project.bug.safe_area;
        let now = o.place(canvas, content, safe);
        let mut at = o.clone();
        (at.x, at.y) = (None, None);
        let anchors: Vec<Value> = [
            A::TopLeft,
            A::TopCenter,
            A::TopRight,
            A::Center,
            A::BottomLeft,
            A::BottomCenter,
            A::BottomRight,
        ]
        .into_iter()
        .map(|a| {
            at.anchor = a;
            let r = at.place(canvas, content, safe);
            json!({"anchor": a, "x": r.x, "y": r.y})
        })
        .collect();
        json!({"x": now.x, "y": now.y, "w": now.w, "h": now.h, "anchors": anchors})
    }

    pub(crate) fn overlay_fields(
        &self,
        a: &Value,
        o: &mut crate::overlay::Overlay,
    ) -> Result<(), String> {
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        let num = |k: &str| a.get(k).and_then(Value::as_f64);
        if let Some(n) = text("name") {
            o.name = n.trim().to_string();
        }
        // Which stage it belongs to: `scene` names one (null: none), `global` true shows it on every
        // stage, `global` false keeps its stage or gives it the one on air.
        match a.get("scene") {
            None => {}
            Some(Value::Null) => o.scene = None,
            Some(Value::String(sc)) => {
                self.has_scene(sc).map_err(|e| e.to_string())?;
                o.scene = Some(sc.clone());
            }
            Some(_) => return Err("scene is a scene id or null".into()),
        }
        match a.get("global") {
            None => {}
            Some(Value::Bool(true)) => o.scene = None,
            Some(Value::Bool(false)) => {
                if o.scene.is_none() {
                    o.scene = Some(
                        self.program
                            .clone()
                            .ok_or("no stage is on air to keep it on")?,
                    );
                }
            }
            Some(_) => return Err("global is true or false".into()),
        }
        if let Some(f) = a.get("fields") {
            let m = f.as_object().ok_or("fields is an object of text")?;
            for (k, v) in m {
                o.fields
                    .insert(k.clone(), v.as_str().ok_or("a field is text")?.to_string());
            }
        }
        match a.get("image") {
            None => {}
            Some(Value::Null) => o.image = None,
            Some(v) => {
                let i = v.as_str().ok_or("image is a path")?;
                o.image = Some(
                    self.project
                        .media
                        .iter()
                        .find(|m| m.id == i)
                        .map_or(i.to_string(), |m| m.path.clone()),
                );
            }
        }
        if let Some(an) = text("anchor") {
            o.anchor = crate::bug::Anchor::parse(an).ok_or_else(|| format!("'{an}' is not top_left, top_right, bottom_left, bottom_right, top_center or bottom_center"))?;
        }
        if let Some(v) = num("margin_pct") {
            o.margin_pct = v as f32;
        }
        if let Some(v) = num("size_pct") {
            o.size_pct = v as f32;
        }
        // Colours (`#rrggbb`, null for the preset's own) and the size of the words.
        for (key, slot) in [
            ("text_color", &mut o.style.text_color),
            ("bg_color", &mut o.style.bg_color),
        ] {
            match a.get(key) {
                None => {}
                Some(Value::Null) => *slot = None,
                Some(v) => {
                    let c = v.as_str().unwrap_or("");
                    if crate::overlay::parse_hex_colour(c).is_none() {
                        return Err(format!("{key} is a colour like #ffcc00"));
                    }
                    *slot = Some(c.to_string());
                }
            }
        }
        match a.get("text_scale") {
            None => {}
            Some(Value::Null) => o.style.text_scale = None,
            Some(v) => {
                let v = v.as_f64().ok_or("text_scale is a number from 0.5 to 2")?;
                if !(0.5..=2.0).contains(&v) {
                    return Err("text_scale is a number from 0.5 to 2".into());
                }
                o.style.text_scale = Some(v as f32);
            }
        }
        // Free placement: x and y put the box anywhere; null, or naming an anchor, goes back.
        if a.get("anchor").is_some() || a.get("x") == Some(&Value::Null) {
            (o.x, o.y) = (None, None);
        }
        for (key, slot) in [("x", &mut o.x), ("y", &mut o.y)] {
            match a.get(key) {
                None | Some(Value::Null) => {}
                Some(v) => {
                    let v = v.as_f64().ok_or("x and y are numbers from 0 to 1")?;
                    *slot = Some(v as f32);
                }
            }
        }
        if o.x.is_some() != o.y.is_some() {
            return Err("send x and y together".into());
        }
        if let Some(v) = num("opacity") {
            o.opacity = v as f32;
        }
        for (key, slot) in [("anim_in", &mut o.anim_in), ("anim_out", &mut o.anim_out)] {
            if let Some(v) = a.get(key) {
                let kind = v
                    .get("kind")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("{key} needs a kind"))?;
                slot.kind = serde_json::from_value(Value::String(kind.into())).map_err(|_| format!("'{kind}' is not none, fade, slide_left, slide_right, slide_up, slide_down or zoom"))?;
                if let Some(ms) = v.get("duration_ms").and_then(Value::as_f64) {
                    slot.duration_us = (ms.max(0.0) * 1000.0) as Micros;
                }
            }
        }
        match a.get("hold_ms") {
            None => {}
            Some(Value::Null) => o.hold_us = None,
            Some(v) => {
                o.hold_us =
                    Some((v.as_f64().ok_or("hold_ms is a number")?.max(0.0) * 1000.0) as Micros)
            }
        }
        if let Some(out) = a.get("outputs").and_then(Value::as_object) {
            for (k, v) in out {
                let on = v.as_bool().ok_or("outputs are true or false")?;
                match k.as_str() {
                    "stream" => o.outputs.stream = on,
                    "recording" => o.outputs.recording = on,
                    "virtual_camera" => o.outputs.virtual_camera = on,
                    "ndi" => o.outputs.ndi = on,
                    "srt" => o.outputs.srt = on,
                    "preview" => o.outputs.preview = on,
                    other => return Err(format!("no output called '{other}'")),
                }
            }
        }
        if let Some(c) = a.get("countdown") {
            if c.is_null() {
                o.countdown = None;
            } else {
                let cur = o.countdown.clone().unwrap_or_default();
                o.countdown = Some(crate::overlay::Countdown {
                    duration_us: match c.get("duration_ms") {
                        None => cur.duration_us,
                        Some(Value::Null) => None,
                        Some(v) => Some(
                            (v.as_f64().ok_or("duration_ms is a number")?.max(0.0) * 1000.0)
                                as Micros,
                        ),
                    },
                    until: match c.get("until") {
                        None => cur.until,
                        Some(Value::Null) => None,
                        Some(v) => Some(v.as_i64().ok_or("until is seconds since 1970")?),
                    },
                    hide_at_zero: c
                        .get("hide_at_zero")
                        .and_then(Value::as_bool)
                        .unwrap_or(cur.hide_at_zero),
                    zero_text: match c.get("zero_text") {
                        None => cur.zero_text.clone(),
                        Some(Value::Null) => None,
                        Some(v) => Some(v.as_str().ok_or("zero_text is words")?.trim().to_string())
                            .filter(|t| !t.is_empty()),
                    },
                    manual_start: c
                        .get("manual_start")
                        .and_then(Value::as_bool)
                        .unwrap_or(cur.manual_start),
                    // The clock is the operator's (start, pause, reset), not an edit's.
                    state: cur.state,
                });
            }
        }
        if let Some(t) = a.get("ticker") {
            if t.is_null() {
                o.ticker = None;
            } else {
                let cur = o.ticker.clone();
                let items = match t.get("items") {
                    Some(v) => v
                        .as_array()
                        .ok_or("ticker items is a list of text")?
                        .iter()
                        .map(|i| {
                            i.as_str()
                                .map(String::from)
                                .ok_or("ticker items is a list of text")
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                    None => cur.as_ref().map(|c| c.items.clone()).unwrap_or_default(),
                };
                let speed_pct = t
                    .get("speed_pct")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .or(cur.as_ref().map(|c| c.speed_pct))
                    .unwrap_or(12.0);
                let direction = match t.get("direction").and_then(Value::as_str) {
                    None => cur.as_ref().map(|c| c.direction).unwrap_or_default(),
                    Some("left") => crate::overlay::TickerDir::Left,
                    Some("right") => crate::overlay::TickerDir::Right,
                    Some(other) => {
                        return Err(format!("direction is left or right, not '{other}'"))
                    }
                };
                o.ticker = Some(crate::overlay::Ticker {
                    direction,
                    items,
                    speed_pct,
                });
            }
        }
        Ok(())
    }

    pub(crate) fn overlay_press(
        &mut self,
        now: Micros,
        id: &str,
        arg: Option<&Value>,
    ) -> Result<(), String> {
        let empty = Value::Null;
        let a = arg.unwrap_or(&empty);
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        let main = text("id")
            .or(text("overlay"))
            .or(a.as_str())
            .filter(|i| !i.is_empty());
        match id {
            "overlay_add" => {
                // overlay_add {preset, name?, id?, fields?, image?, anchor?, ...}
                let preset = text("preset").ok_or("'overlay_add' needs a preset")?;
                let probe = crate::overlay::Overlay::from_preset(preset, "x", "x");
                if probe.is_none() {
                    let names: Vec<&str> = crate::overlay::PRESETS.iter().map(|p| p.id).collect();
                    return Err(format!(
                        "no preset called '{preset}' (try {})",
                        names.join(", ")
                    ));
                }
                let name = text("name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .unwrap_or(
                        crate::overlay::PRESETS
                            .iter()
                            .find(|p| p.id == preset)
                            .map_or("Overlay", |p| p.name),
                    )
                    .to_string();
                let oid = match main {
                    Some(i) => {
                        if self.project.overlays.iter().any(|o| o.id == i) {
                            return Err(format!("an overlay called '{i}' already exists"));
                        }
                        i.to_string()
                    }
                    None => {
                        let base = slug(&name);
                        let base = if base.is_empty() {
                            "overlay".to_string()
                        } else {
                            base
                        };
                        let mut cand = base.clone();
                        let mut n = 2;
                        while self.project.overlays.iter().any(|o| o.id == cand) {
                            cand = format!("{base}-{n}");
                            n += 1;
                        }
                        cand
                    }
                };
                let mut o =
                    crate::overlay::Overlay::from_preset(preset, &oid, &name).expect("checked");
                // A new one belongs to the stage on air (to none when nothing is on air yet).
                o.scene = self.program.clone();
                self.overlay_fields(a, &mut o)?;
                if let Some(p) = o.problems().into_iter().next() {
                    return Err(p);
                }
                self.project.overlays.push(o.clone());
                self.note_overlay(now, &oid, crate::edit::OverlayOp::Set { def: o });
                Ok(())
            }
            "overlay_edit" => {
                let oid = main.ok_or("name the overlay by 'id'")?;
                let i = self
                    .project
                    .overlays
                    .iter()
                    .position(|o| o.id == oid)
                    .ok_or_else(|| StudioError::UnknownOverlay(oid.into()).to_string())?;
                let mut o = self.project.overlays[i].clone();
                self.overlay_fields(a, &mut o)?;
                if let Some(p) = o.problems().into_iter().next() {
                    return Err(p);
                }
                self.project.overlays[i] = o.clone();
                self.note_overlay(now, oid, crate::edit::OverlayOp::Set { def: o });
                Ok(())
            }
            "overlay_delete" => {
                let oid = main.ok_or("name the overlay by 'id'")?;
                if !self.project.overlays.iter().any(|o| o.id == oid) {
                    return Err(StudioError::UnknownOverlay(oid.into()).to_string());
                }
                self.project.overlays.retain(|o| o.id != oid);
                if self.overlays_rt.remove(oid).is_some() {
                    self.note_overlay(now, oid, crate::edit::OverlayOp::Hide);
                }
                self.note_overlay(now, oid, crate::edit::OverlayOp::Clear);
                let mut rundown = self.runner.rundown().clone();
                for cue in &mut rundown.cues {
                    cue.actions.retain(
                        |x| !matches!(x, CueAction::Overlay { overlay, .. } if overlay == oid),
                    );
                }
                self.project.rundown = rundown.clone();
                self.runner.set_rundown(rundown);
                Ok(())
            }
            "overlay_show" => {
                // overlay_show {id, fields?}: new field values are kept (and recorded) first
                let oid = main.ok_or("name the overlay by 'id'")?;
                // A picture overlay with no picture yet has nothing to put on air.
                if self.project.overlays.iter().any(|o| {
                    o.id == oid
                        && o.kind == crate::overlay::OverlayKind::Image
                        && o.image.as_deref().is_none_or(|p| p.trim().is_empty())
                }) {
                    return Err("choose a picture first".into());
                }
                if a.get("fields").is_some() {
                    let mut edit = serde_json::Map::new();
                    edit.insert("id".into(), Value::String(oid.into()));
                    edit.insert("fields".into(), a["fields"].clone());
                    self.overlay_press(now, "overlay_edit", Some(&Value::Object(edit)))?;
                }
                self.overlay_show(now, oid).map_err(|e| e.to_string())
            }
            "overlay_hide" => self.overlay_hide(now, main).map_err(|e| e.to_string()),
            // The countdown's clock: Start (or carry on), Pause, Reset (full time, stopped), Restart.
            "countdown_start" | "countdown_pause" | "countdown_reset" | "countdown_restart" => {
                let oid = main.ok_or("name the countdown by 'id'")?;
                let i = self
                    .project
                    .overlays
                    .iter()
                    .position(|o| o.id == oid)
                    .ok_or_else(|| StudioError::UnknownOverlay(oid.into()).to_string())?;
                let mut o = self.project.overlays[i].clone();
                let shown_at = self.overlays_rt.get(oid).map_or(now, |r| r.shown_at);
                let c = o
                    .countdown
                    .as_mut()
                    .ok_or("that overlay has no countdown")?;
                match id {
                    "countdown_start" => c.start(now, shown_at),
                    "countdown_pause" => c.pause(now, shown_at),
                    "countdown_reset" => c.reset(),
                    _ => c.restart(now),
                }
                self.project.overlays[i] = o.clone();
                self.note_overlay(now, oid, crate::edit::OverlayOp::Set { def: o });
                Ok(())
            }
            _ => Err(format!("unknown overlay press '{id}'")),
        }
    }

    // ----- guests -----

    fn guest_live(&self, id: &str) -> bool {
        self.program
            .as_deref()
            .is_some_and(|p| self.scene_shows(p, id))
    }

    fn scene_shows(&self, scene: &str, source: &str) -> bool {
        self.project
            .scene(scene)
            .is_some_and(|sc| sc.layers.iter().any(|l| l.visible && l.source == source))
            || self
                .project
                .scene_layouts
                .get(scene)
                .is_some_and(|u| u.slots.values().any(|v| v == source))
    }

    fn guest_press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), String> {
        let empty = Value::Null;
        let a = arg.unwrap_or(&empty);
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        let flag = |k: &str| a.get(k).and_then(Value::as_bool);
        let gid = text("id").or(a.as_str()).filter(|i| !i.is_empty());
        let pos = |s: &Self| -> Result<usize, String> {
            let g = gid.ok_or("name the guest by 'id'")?;
            s.guests
                .iter()
                .position(|x| x.id == g)
                .ok_or_else(|| format!("there is no guest '{g}'"))
        };
        match id {
            "guest_add" => {
                // guest_add {name, id?, peer?}: the guest waits in the green room until admitted
                let name = text("name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .ok_or("a guest needs a name")?
                    .to_string();
                let gid = match gid {
                    Some(i) => i.to_string(),
                    None => {
                        let base = format!("guest-{}", slug(&name));
                        let mut cand = base.clone();
                        let mut n = 2;
                        while self.project.sources.iter().any(|s| s.id == cand) {
                            cand = format!("{base}-{n}");
                            n += 1;
                        }
                        cand
                    }
                };
                if self.guests.iter().any(|g| g.id == gid) {
                    return Err(format!("a guest called '{gid}' already exists"));
                }
                let peer = text("peer").map_or(gid.clone(), String::from);
                self.add_source_scene(
                    Source {
                        id: gid.clone(),
                        name: name.clone(),
                        kind: crate::scene::SourceKind::Phone { peer },
                    },
                    &name,
                )
                .map_err(|e| e.to_string())?;
                self.guests.push(Guest {
                    id: gid,
                    admitted: false,
                    muted: false,
                });
                Ok(())
            }
            "guest_admit" => {
                let i = pos(self)?;
                let on = flag("on").unwrap_or(true);
                let gid = self.guests[i].id.clone();
                if !on && self.guest_live(&gid) {
                    return Err(format!(
                        "'{}' is on air; switch away first",
                        self.guests[i].id
                    ));
                }
                self.guests[i].admitted = on;
                self.push_host_cue(
                    now,
                    "guests",
                    json!({"type": if on { "admit" } else { "hold" }, "id": gid}),
                );
                Ok(())
            }
            "guest_preview" => {
                let i = pos(self)?;
                let gid = self.guests[i].id.clone();
                let scene = self.guest_scene(&gid).ok_or("the guest has no scene")?;
                self.set_preview(&scene).map_err(|e| e.to_string())?;
                self.note_change(SceneChange {
                    at: now,
                    scene,
                    target: SceneTarget::Preview,
                    origin: Origin::Manual,
                });
                Ok(())
            }
            "guest_take" => {
                let i = pos(self)?;
                let gid = self.guests[i].id.clone();
                if !self.guests[i].admitted {
                    return Err(format!(
                        "'{}' is still in the green room; admit them first",
                        gid
                    ));
                }
                let scene = self.guest_scene(&gid).ok_or("the guest has no scene")?;
                self.switch(now, &scene, None, Origin::Manual)
                    .map_err(|e| e.to_string())
            }
            "guest_mute" => {
                let i = pos(self)?;
                let on = flag("on").unwrap_or(!self.guests[i].muted);
                self.guests[i].muted = on;
                let gid = self.guests[i].id.clone();
                self.push_host_cue(now, "guests", json!({"type": "mute", "id": gid, "on": on}));
                Ok(())
            }
            "guest_rename" => {
                let i = pos(self)?;
                let name = text("name")
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .ok_or("a guest needs a name")?
                    .to_string();
                let gid = self.guests[i].id.clone();
                for s in &mut self.project.sources {
                    if s.id == gid {
                        s.name = name.clone();
                    }
                }
                for sc in &mut self.project.scenes {
                    if sc.layers.len() == 1 && sc.layers[0].source == gid {
                        sc.name = name.clone();
                    }
                }
                Ok(())
            }
            _ => {
                // guest_remove
                let i = pos(self)?;
                let gid = self.guests[i].id.clone();
                if self.guest_live(&gid) {
                    return Err(format!("'{gid}' is on air; switch away first"));
                }
                self.remove_source(&gid).map_err(|e| match e {
                    StudioError::SourceInUse(_) => {
                        format!("'{gid}' is in preview or used by another scene; switch away first")
                    }
                    other => other.to_string(),
                })?;
                self.guests.remove(i);
                self.push_host_cue(now, "guests", json!({"type": "remove", "id": gid}));
                Ok(())
            }
        }
    }

    fn guest_scene(&self, gid: &str) -> Option<Id> {
        self.project
            .scenes
            .iter()
            .find(|sc| sc.layers.len() == 1 && sc.layers[0].source == gid)
            .map(|sc| sc.id.clone())
    }

    // ----- comments -----

    fn comment_press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), String> {
        let empty = Value::Null;
        let a = arg.unwrap_or(&empty);
        let text = |k: &str| a.get(k).and_then(Value::as_str);
        let flag = |k: &str| a.get(k).and_then(Value::as_bool);
        let cid = text("id").or(a.as_str()).filter(|i| !i.is_empty());
        let pos = |s: &Self| -> Result<usize, String> {
            let c = cid.ok_or("name the comment by 'id'")?;
            s.comments
                .iter()
                .position(|x| x.id == c)
                .ok_or_else(|| format!("there is no comment '{c}'"))
        };
        match id {
            "comment_add" => {
                // comment_add {text, author?, platform?, at?, id?}: the host pushes what the chat says
                let body = text("text")
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .ok_or("a comment needs text")?;
                if body.chars().count() > 1000 {
                    return Err("a comment is at most 1000 characters".into());
                }
                let new_id = match cid {
                    Some(i) => {
                        if self.comments.iter().any(|c| c.id == i) {
                            return Err(format!("a comment called '{i}' already exists"));
                        }
                        i.to_string()
                    }
                    None => {
                        self.comment_seq += 1;
                        format!("comment-{}", self.comment_seq)
                    }
                };
                self.comments.push(Comment {
                    id: new_id,
                    author: text("author")
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .unwrap_or("Viewer")
                        .to_string(),
                    text: body.to_string(),
                    platform: text("platform").unwrap_or_default().to_string(),
                    at: a.get("at").and_then(Value::as_i64).unwrap_or(0),
                    pinned: false,
                    hidden: false,
                });
                if self.comments.len() > MAX_COMMENTS {
                    if let Some(i) = self.comments.iter().position(|c| !c.pinned) {
                        self.comments.remove(i);
                    }
                }
                Ok(())
            }
            "comment_pin" => {
                let i = pos(self)?;
                self.comments[i].pinned = flag("on").unwrap_or(!self.comments[i].pinned);
                Ok(())
            }
            "comment_hide" | "comment_ban" => {
                let i = pos(self)?;
                let on = flag("on").unwrap_or(true);
                self.comments[i].hidden = on;
                let c = self.comments[i].clone();
                if on && id == "comment_ban" {
                    self.push_host_cue(now, "comments", json!({"type": "ban", "id": c.id, "author": c.author, "platform": c.platform}));
                } else if on {
                    self.push_host_cue(
                        now,
                        "comments",
                        json!({"type": "hide", "id": c.id, "platform": c.platform}),
                    );
                }
                if on && self.comment_on_screen.as_deref() == Some(c.id.as_str()) {
                    self.comment_clear(now);
                }
                Ok(())
            }
            "comment_show" => {
                let i = pos(self)?;
                if self.comments[i].hidden {
                    return Err("that comment is hidden; show it in the list first".into());
                }
                let c = self.comments[i].clone();
                if !self.project.overlays.iter().any(|o| o.id == "comment") {
                    let o = crate::overlay::Overlay::from_preset(
                        "comment",
                        "comment",
                        "Viewer comment",
                    )
                    .expect("built-in preset");
                    self.note_overlay(
                        now,
                        "comment",
                        crate::edit::OverlayOp::Set { def: o.clone() },
                    );
                    self.project.overlays.push(o);
                }
                let o = self
                    .project
                    .overlays
                    .iter_mut()
                    .find(|o| o.id == "comment")
                    .expect("made above");
                o.fields.insert("author".into(), c.author.clone());
                o.fields.insert("text".into(), c.text.clone());
                o.fields.insert("platform".into(), c.platform.clone());
                let def = o.clone();
                self.note_overlay(now, "comment", crate::edit::OverlayOp::Set { def });
                self.overlay_show(now, "comment")
                    .map_err(|e| e.to_string())?;
                self.comment_on_screen = Some(c.id);
                Ok(())
            }
            _ => {
                // comment_clear
                self.comment_clear(now);
                Ok(())
            }
        }
    }

    fn comment_clear(&mut self, now: Micros) {
        if self.comment_on_screen.take().is_some() {
            let _ = self.overlay_hide(now, Some("comment"));
        }
    }
}

/// The name of the project's own copy of a layout that belongs to a scene is `<kind> (set up) · <scene id>` (the apps write it
/// when a person changes a layout on that scene). Given such a name for `scene`, the same name for `to`; `None` for any other.
fn scene_copy_name(name: &str, scene: &str, to: &str) -> Option<String> {
    let kind = name.strip_suffix(scene)?.strip_suffix(" \u{b7} ")?;
    kind.ends_with(" (set up)")
        .then(|| format!("{kind} \u{b7} {to}"))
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
        for (id, scene) in [("cam1", "wide"), ("cam2", "speaker"), ("cam3", "standby")] {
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
                    scene("speaker"),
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
        s.set_preview("speaker").unwrap();
        s.take(secs(1), Origin::Manual).unwrap();
        assert_eq!(s.preview().map(String::as_str), Some("wide"));
        let (from, to, f) = s.transition_frame(secs(1) + ms(250)).unwrap();
        assert_eq!((from.unwrap().as_str(), to.as_str()), ("wide", "speaker"));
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
        s.switch(secs(14), "speaker", Some(Transition::Cut), Origin::Auto)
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
                (secs(4), "speaker", "cam2", Origin::Auto),
                (secs(10), "wide", "cam1", Origin::Manual)
            ]
        );
        assert_eq!(s.stop_recording(0), Err(StudioError::NotRecording));
        assert!(s.edit_list().is_some(), "kept after stopping");
    }

    #[test]
    fn standby_remembers_and_resume_returns() {
        let mut s = Studio::new(project());
        s.switch(0, "speaker", None, Origin::Manual).unwrap();
        s.standby(secs(1), Origin::Voice).unwrap();
        assert_eq!(s.program().map(String::as_str), Some("standby"));
        assert_eq!(
            s.standby(secs(2), Origin::Voice),
            Err(StudioError::AlreadyStandby)
        );
        s.resume(secs(3), Origin::Voice).unwrap();
        assert_eq!(s.program().map(String::as_str), Some("speaker"));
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
            Some("speaker"),
            "the timer advanced"
        );
        let looks = s.title_looks(secs(5));
        assert_eq!(looks.len(), 1);
        assert!(looks[0].0.contains("Ann"));
        s.hide_titles(secs(5));
        assert!(s.title_looks(secs(7)).is_empty());
    }

    #[test]
    fn a_pushed_source_gets_a_scene_and_goes_again_when_off_air() {
        use crate::scene::SourceKind;
        let mut s = Studio::new(project());
        let n = s.project().scenes.len();
        let src = Source {
            id: "phone1".into(),
            name: "Ann's phone".into(),
            kind: SourceKind::Phone { peer: "p1".into() },
        };
        let id = s.add_source_scene(src.clone(), "Ann's phone").unwrap();
        assert_eq!(id, "phone1");
        assert_eq!(s.project().scenes.len(), n + 1);
        assert!(s.state().controls.iter().any(|c| c.id == "preview:phone1"));
        assert!(matches!(
            s.add_source_scene(src, "again"),
            Err(StudioError::DuplicateSource(_))
        ));
        // a scene id already taken is made unique
        s.project.scenes.push(Scene {
            id: "phone2".into(),
            name: "x".into(),
            layers: vec![],
        });
        let two = Source {
            id: "phone2".into(),
            name: "p2".into(),
            kind: SourceKind::Phone { peer: "p2".into() },
        };
        assert_eq!(s.add_source_scene(two, "p2").unwrap(), "phone2-2");
        // on air it cannot go; once something else is on, it can
        s.switch(0, "phone1", None, Origin::Manual).unwrap();
        assert!(matches!(
            s.remove_source("phone1"),
            Err(StudioError::SourceInUse(_))
        ));
        s.switch(secs(1), "wide", None, Origin::Manual).unwrap();
        // still fading away from it: not yet
        s.tick(secs(10)).unwrap();
        s.remove_source("phone1").unwrap();
        assert!(s.project().scene("phone1").is_none());
        assert!(s.project().sources.iter().all(|x| x.id != "phone1"));
        assert!(matches!(
            s.remove_source("phone1"),
            Err(StudioError::UnknownSource(_))
        ));
        assert!(
            s.project().problems().len() <= 1,
            "{:?}",
            s.project().problems()
        );
    }

    #[test]
    fn titles_shown_while_recording_are_in_the_edit_list_and_exports() {
        let mut s = Studio::new(project());
        s.switch(0, "wide", None, Origin::Manual).unwrap();
        s.start_recording(secs(1)).unwrap();
        let v = |n: &str| BTreeMap::from([("name".to_string(), n.to_string())]);
        s.show_title(secs(3), "lower-third", v("Ann")).unwrap();
        s.show_title(secs(4), "lower-third", v("Bob")).unwrap();
        s.hide_titles(secs(6));
        s.hide_titles(secs(7)); // nothing up any more: not logged again
        let (edit, _) = s.stop_recording(secs(9)).unwrap();
        assert_eq!(edit.title_events.len(), 4, "{:?}", edit.title_events);
        // times are on the recording clock
        assert_eq!(edit.title_events[0].at, secs(2));
        assert!(edit.titles_at(secs(1)).is_empty());
        let up = edit.titles_at(secs(2) + 1);
        assert_eq!(up.len(), 1);
        assert_eq!(up[0].1["name"], "Ann");
        let later = edit.titles_at(secs(3) + 1);
        assert_eq!(later.len(), 1, "a second showing replaces the first");
        assert_eq!(later[0].1["name"], "Bob");
        assert!(edit.titles_at(secs(5) + 1).is_empty());
        // JSON round trip keeps them; an older file without the field still loads
        assert_eq!(EditList::from_json(&edit.to_json()).unwrap(), edit);
        let mut v2: serde_json::Value = serde_json::from_str(&edit.to_json()).unwrap();
        v2.as_object_mut().unwrap().remove("title_events");
        assert!(EditList::from_json(&v2.to_string())
            .unwrap()
            .title_events
            .is_empty());
        // exports mention them, and stay structurally the same shots
        let edl = crate::edl::to_cmx3600(&edit, secs(8), &Default::default());
        assert!(edl.contains("* TITLE lower-third UP AT"), "{edl}");
        assert!(edl.contains("* TITLE ALL DOWN AT"), "{edl}");
        let xml = crate::fcpxml::to_fcpxml(
            &edit,
            secs(8),
            &crate::fcpxml::FcpxmlOptions {
                name: "T".into(),
                width: 1920,
                height: 1080,
                media: BTreeMap::new(),
            },
        );
        assert!(xml.contains("Title up: lower-third"), "{xml}");
        assert!(xml.contains("Titles down"), "{xml}");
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
        s.switch(secs(3), "speaker", None, Origin::Auto).unwrap();
        s.switch(secs(4), "speaker", None, Origin::Auto).unwrap(); // already on: nothing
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
                    "speaker".to_string(),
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

    fn with_layouts() -> Studio {
        use crate::layout::LayoutUse;
        let mut p = project();
        p.sources.push(Source {
            id: "deck".into(),
            name: "deck".into(),
            kind: SourceKind::Image {
                path: "d.png".into(),
            },
        });
        p.scenes.push(Scene {
            id: "talk".into(),
            name: "Talk".into(),
            layers: vec![Layer::full("deck")],
        });
        let slots = [("content", "deck"), ("cam1", "cam1")]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        p.scene_layouts.insert(
            "talk".into(),
            LayoutUse {
                layout: "full-content".into(),
                slots,
            },
        );
        let mut s = Studio::new(p);
        s.switch(0, "talk", None, Origin::Manual).unwrap();
        s
    }

    #[test]
    fn a_layout_change_moves_the_tiles_and_ends_on_the_new_arrangement() {
        use crate::layout::{Easing, LayoutMove};
        let mut s = with_layouts();
        let mv = LayoutMove {
            duration_us: secs(1),
            easing: Easing::Linear,
        };
        assert_eq!(
            s.scene_tiles("talk", 0).len(),
            1,
            "full-screen content only"
        );
        s.set_layout(secs(2), None, "pip-br", Some(mv), Origin::Manual)
            .unwrap();
        let cam = |s: &Studio, t| {
            s.scene_tiles("talk", t)
                .into_iter()
                .find(|x| x.slot == "cam1")
                .map(|x| (x.layer.opacity, x.layer.transform.rect.w))
        };
        assert_eq!(
            cam(&s, secs(2)),
            None,
            "at the first instant the old arrangement is still shown"
        );
        assert!(
            (cam(&s, secs(2) + ms(100)).unwrap().0 - 0.1).abs() < 1e-5,
            "then the camera fades in"
        );
        let mid = cam(&s, secs(2) + ms(500)).unwrap();
        assert!((mid.0 - 0.5).abs() < 1e-5);
        assert_eq!(cam(&s, secs(4)).map(|c| c.0), Some(1.0));
        assert_eq!(
            s.layout_progress("talk", secs(2) + ms(250))
                .map(|p| (p * 100.0).round()),
            Some(25.0)
        );
        assert_eq!(s.layout_progress("talk", secs(5)), None);
        assert_eq!(s.current_layout("talk").map(String::as_str), Some("pip-br"));
    }

    #[test]
    fn interrupting_a_move_continues_from_what_was_on_screen() {
        use crate::layout::{Easing, LayoutMove};
        let mut s = with_layouts();
        let mv = LayoutMove {
            duration_us: secs(1),
            easing: Easing::Linear,
        };
        s.set_layout(0, None, "side-by-side", Some(mv), Origin::Manual)
            .unwrap();
        let before = s.scene_tiles("talk", ms(500));
        s.set_layout(ms(500), None, "pip-br", Some(mv), Origin::Manual)
            .unwrap();
        assert_eq!(
            s.scene_tiles("talk", ms(500)),
            before,
            "no jump at the interruption"
        );
    }

    #[test]
    fn every_layout_can_be_pressed_on_a_scene_with_no_slots_filled() {
        // The iPhone sends the layout alone: the scene "wide" shows cam1 and has no slots.
        for l in layout::presets::all() {
            let mut s = Studio::new(project());
            s.switch(0, "wide", None, Origin::Manual).unwrap();
            let r = s.press(
                ms(10),
                &format!("layout:{}", l.id),
                Some(&json!({"scene": "wide"})),
            );
            assert_eq!(r, Ok(()), "layout {}", l.id);
            let u = &s.project().scene_layouts["wide"];
            let needs: std::collections::BTreeSet<_> = l.tiles.iter().map(|t| &t.slot).collect();
            // The first position gets what the scene shows now, the next ones the other sources
            // in project order; each source once, and positions past the sources stay empty.
            let first = l.tiles[0].slot.clone();
            assert_eq!(
                u.slots.get(&first).map(String::as_str),
                Some("cam1"),
                "{}",
                l.id
            );
            assert_eq!(u.slots.len(), needs.len().min(3), "{}", l.id);
            let mut used: Vec<_> = u.slots.values().collect();
            used.sort();
            used.dedup();
            assert_eq!(used.len(), u.slots.len(), "each source once in {}", l.id);
            // And it ends on the layout, with its tiles on screen.
            assert_eq!(
                s.current_layout("wide").map(String::as_str),
                Some(l.id.as_str())
            );
            assert!(!s.scene_tiles("wide", secs(60)).is_empty(), "{}", l.id);
        }
    }

    #[test]
    fn a_layout_press_can_bring_the_sources_for_its_positions() {
        let mut s = Studio::new(project());
        s.switch(0, "wide", None, Origin::Manual).unwrap();
        let r = s.press(
            ms(10),
            "layout:side-by-side",
            Some(&json!({"scene": "wide", "slots": {"cam1": "cam2", "cam2": "cam3"}})),
        );
        assert_eq!(r, Ok(()));
        let u = &s.project().scene_layouts["wide"];
        assert_eq!(u.slots["cam1"], "cam2");
        assert_eq!(u.slots["cam2"], "cam3");
        let r = s.press(
            ms(20),
            "layout:pip-br",
            Some(&json!({"slots": {"cam1": "ghost"}})),
        );
        assert!(
            matches!(&r, Err(PressError::Coded { code, .. }) if code == "unknown_source"),
            "{r:?}"
        );
    }

    #[test]
    fn a_layout_with_nothing_to_show_is_refused_with_a_stable_code() {
        let mut p = Project::new("empty");
        p.scenes.push(Scene {
            id: "blank".into(),
            name: "Blank".into(),
            layers: vec![],
        });
        let mut s = Studio::new(p);
        s.switch(0, "blank", None, Origin::Manual).unwrap();
        let r = dispatch(
            &mut s,
            ms(10),
            &json!({"op": "press", "id": "layout:pip-br", "arg": {"scene": "blank"}}),
        );
        assert_eq!(r["ok"], false);
        assert_eq!(r["code"], "layout_nothing_to_show");
        let r = dispatch(
            &mut s,
            ms(20),
            &json!({"op": "press", "id": "layout:nope", "arg": {"scene": "blank"}}),
        );
        assert_eq!(r["code"], "unknown_layout");
    }

    #[test]
    fn bad_layout_requests_are_refused_with_a_reason() {
        let mut s = with_layouts();
        assert_eq!(
            s.set_layout(0, None, "nope", None, Origin::Manual),
            Err(StudioError::UnknownLayout("nope".into()))
        );
        assert_eq!(
            s.set_layout(0, Some("wide"), "pip-br", None, Origin::Manual),
            Err(StudioError::NoSlots("wide".into()))
        );
        assert_eq!(
            s.set_layout(0, Some("ghost"), "pip-br", None, Origin::Manual),
            Err(StudioError::UnknownScene("ghost".into()))
        );
        assert_eq!(
            s.scene_tiles("wide", 0).len(),
            1,
            "a scene without a layout draws its own layers"
        );
        assert!(
            s.set_layout(0, None, "full-content", None, Origin::Manual)
                .is_ok(),
            "already there: nothing happens"
        );
    }

    #[test]
    fn layout_changes_are_recorded_and_reproduced_by_the_edit_list() {
        use crate::layout::{tiles_at, Easing, LayoutMove};
        let mut s = with_layouts();
        s.start_recording(secs(10)).unwrap();
        let mv = LayoutMove {
            duration_us: secs(1),
            easing: Easing::Linear,
        };
        s.set_layout(secs(15), None, "pip-br", Some(mv), Origin::Cue)
            .unwrap();
        let live = s.scene_tiles("talk", secs(15) + ms(400));
        let (list, _) = s.stop_recording(secs(20)).unwrap();
        assert_eq!(list.layout_events.len(), 1);
        assert_eq!(
            (list.layout_events[0].at, list.layout_events[0].origin),
            (secs(5), Origin::Cue)
        );
        let replay = tiles_at(s.project(), &list, secs(5) + ms(400));
        assert_eq!(replay, live, "the re-render draws what the show drew");
        assert_eq!(
            tiles_at(s.project(), &list, secs(4)).len(),
            1,
            "before the change: the scene's own layout"
        );
        assert_eq!(
            tiles_at(s.project(), &list, secs(7)).len(),
            2,
            "after: picture in picture"
        );
    }

    #[test]
    fn a_cue_and_a_press_switch_layouts_and_the_state_shows_it() {
        let mut s = with_layouts();
        let mut p = s.project().clone();
        p.rundown.cues.push(Cue {
            id: "pip".into(),
            name: "PiP".into(),
            actions: vec![CueAction::Layout {
                scene: None,
                layout: "pip-br".into(),
                motion: None,
            }],
            timer_us: None,
        });
        assert!(p.problems().is_empty(), "{:?}", p.problems());
        s = Studio::new(p);
        s.switch(0, "talk", None, Origin::Manual).unwrap();
        s.press(secs(1), "cue:pip", None).unwrap();
        assert_eq!(s.current_layout("talk").map(String::as_str), Some("pip-br"));
        let r = crate::ui::dispatch(
            &mut s,
            secs(2),
            &json!({"op": "press", "id": "layout:side-by-side"}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let items = r["state"]["items"].as_array().unwrap();
        assert!(items
            .iter()
            .any(|i| i["kind"] == "layout" && i["id"] == "side-by-side" && i["active"] == true));
        assert_eq!(r["state"]["preview"]["layout"]["current"], "side-by-side");
        assert_eq!(
            crate::ui::dispatch(
                &mut s,
                0,
                &json!({"op": "set_option", "id": "layout_ms", "value": 900})
            )["ok"],
            true
        );
        assert_eq!(
            crate::ui::dispatch(
                &mut s,
                0,
                &json!({"op": "set_option", "id": "layout_easing", "value": "ease_out"})
            )["ok"],
            true
        );
        assert_eq!(
            crate::ui::dispatch(
                &mut s,
                0,
                &json!({"op": "set_option", "id": "layout_easing", "value": "bouncy"})
            )["ok"],
            false
        );
        assert_eq!(
            crate::ui::dispatch(&mut s, 0, &json!({"op": "press", "id": "layout:nope"}))["ok"],
            false
        );
    }

    #[test]
    fn project_layout_fields_are_additive_and_checked() {
        let p = with_layouts().project().clone();
        assert_eq!(Project::from_json(&p.to_json()).unwrap(), p);
        let old = r#"{"version":2,"name":"Old","canvas":{"width":1920,"height":1080},"fps":{"num":30,"den":1}}"#;
        let q = Project::from_json(old).unwrap();
        assert!(q.layouts.is_empty() && q.scene_layouts.is_empty());
        let mut bad = p.clone();
        bad.scene_layouts
            .get_mut("talk")
            .unwrap()
            .slots
            .insert("nonslot".into(), "ghost".into());
        let probs = bad.problems().join("|");
        assert!(probs.contains("unknown source 'ghost'"), "{probs}");
    }

    #[test]
    fn speaking_slots_are_marked_on_tiles_and_recorded_for_the_re_render() {
        use crate::layout::tiles_at;
        let mut s = with_layouts();
        s.start_recording(secs(10)).unwrap();
        s.set_layout(
            secs(10),
            None,
            "side-by-side",
            Some(crate::layout::LayoutMove {
                duration_us: 0,
                easing: crate::layout::Easing::Linear,
            }),
            Origin::Manual,
        )
        .unwrap();
        s.set_speaking(secs(12), "cam1", true);
        s.set_speaking(secs(12), "cam1", true); // repeat: ignored
        let flag = |s: &Studio, t| {
            s.scene_tiles("talk", t)
                .into_iter()
                .find(|x| x.slot == "cam1")
                .map(|x| x.speaking)
        };
        assert_eq!(flag(&s, secs(13)), Some(true));
        s.set_speaking(secs(15), "cam1", false);
        assert_eq!(flag(&s, secs(16)), Some(false));
        let (list, _) = s.stop_recording(secs(20)).unwrap();
        assert_eq!(list.speaking_events.len(), 2);
        let at = |t| {
            tiles_at(s.project(), &list, t)
                .into_iter()
                .find(|x| x.slot == "cam1")
                .map(|x| x.speaking)
        };
        assert_eq!(
            (at(secs(1)), at(secs(3)), at(secs(6))),
            (Some(false), Some(true), Some(false))
        );
        assert_eq!(list.speaking_at(secs(3)), vec![&"cam1".to_string()]);
    }

    #[test]
    fn the_layout_editor_can_save_assign_clear_delete_and_attach_to_a_cue() {
        let mut s = with_layouts();
        let go = |s: &mut Studio, id: &str, arg: Value| {
            crate::ui::dispatch(s, secs(1), &json!({"op": "press", "id": id, "arg": arg}))
        };
        let tiles = json!([
            {"slot": "content", "rect": {"x": 0, "y": 0, "w": 1, "h": 1}},
            {"slot": "cam1", "rect": {"x": 0.7, "y": 0.7, "w": 0.28, "h": 0.28}, "z": 1, "style": {"border": {"width": 0.004, "color": [255, 255, 255]}, "corner_radius": 0.1, "crop": [0.1, 0, 0.1, 0], "zoom": 1.5}}
        ]);
        // save: a new one gets an id and is the last layout item
        let r = go(
            &mut s,
            "layout_save",
            json!({"name": "My PiP", "tiles": tiles}),
        );
        assert_eq!(r["ok"], true, "{r}");
        let layouts: Vec<&Value> = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "layout")
            .collect();
        let last = layouts.last().unwrap();
        assert_eq!(
            (
                last["id"].as_str(),
                last["custom"].as_bool(),
                last["name"].as_str()
            ),
            (Some("custom-1"), Some(true), Some("My PiP"))
        );
        assert_eq!(
            last["tiles"][1]["style"]["crop"],
            json!([0.1f32 as f64, 0.0, 0.1f32 as f64, 0.0])
        );
        assert_eq!(
            layouts[0]["custom"], false,
            "presets come first and are not custom"
        );
        // update in place; presets and unknown ids cannot be "updated"
        let mut t2 = tiles.clone();
        t2[1]["rect"]["x"] = json!(0.5);
        assert_eq!(
            go(
                &mut s,
                "layout_save",
                json!({"id": "custom-1", "name": "Wider", "tiles": t2})
            )["ok"],
            true
        );
        assert_eq!(s.project().layouts.len(), 1);
        assert_eq!(
            go(
                &mut s,
                "layout_save",
                json!({"id": "pip-br", "name": "x", "tiles": tiles})
            )["ok"],
            false
        );
        // bad input is refused with a reason and changes nothing
        let bad = go(
            &mut s,
            "layout_save",
            json!({"name": "Off canvas", "tiles": [{"slot": "a", "rect": {"x": 0.9, "y": 0, "w": 0.5, "h": 1}}]}),
        );
        assert_eq!(
            (bad["ok"].as_bool(), s.project().layouts.len()),
            (Some(false), 1),
            "{bad}"
        );
        assert_eq!(
            go(&mut s, "layout_save", json!({"name": "  ", "tiles": tiles}))["ok"],
            false
        );
        // the saved layout can be used, and is then protected from deletion
        s.assign_layout(
            "talk",
            LayoutUse {
                layout: "custom-1".into(),
                slots: s.project().scene_layouts["talk"].slots.clone(),
            },
        )
        .unwrap();
        assert_eq!(
            go(&mut s, "layout_delete", json!({"id": "custom-1"}))["ok"],
            false,
            "a scene uses it"
        );
        // assign and clear slots
        assert_eq!(
            go(
                &mut s,
                "layout_assign",
                json!({"scene": "talk", "slot": "cam2", "source": "cam2"})
            )["ok"],
            true
        );
        assert_eq!(s.project().scene_layouts["talk"].slots["cam2"], "cam2");
        assert_eq!(
            go(
                &mut s,
                "layout_assign",
                json!({"scene": "talk", "slot": "cam2", "source": null})
            )["ok"],
            true
        );
        assert!(!s.project().scene_layouts["talk"].slots.contains_key("cam2"));
        assert_eq!(
            go(
                &mut s,
                "layout_assign",
                json!({"scene": "talk", "slot": "x", "source": "nope"})
            )["ok"],
            false
        );
        assert_eq!(
            go(
                &mut s,
                "layout_assign",
                json!({"scene": "ghost", "slot": "x", "source": "cam1"})
            )["ok"],
            false
        );
        let r = go(
            &mut s,
            "layout_assign",
            json!({"scene": "wide", "slot": "content", "source": "cam1"}),
        );
        assert!(r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "scene_layout"
                && i["scene"] == "wide"
                && i["slots"]["content"] == "cam1"));
        assert_eq!(
            go(&mut s, "layout_clear", json!({"scene": "wide"}))["ok"],
            true
        );
        assert!(!s.project().scene_layouts.contains_key("wide"));
        // cue_layout sets and removes the cue's layout action, and the runner follows
        assert_eq!(
            go(
                &mut s,
                "cue_layout",
                json!({"index": 0, "layout": "pip-br"})
            )["ok"],
            true
        );
        assert!(
            matches!(s.project().rundown.cues[0].actions.last(), Some(CueAction::Layout { layout, .. }) if layout == "pip-br")
        );
        assert_eq!(
            go(&mut s, "cue_layout", json!({"index": 0, "layout": "nope"}))["ok"],
            false
        );
        assert_eq!(
            go(
                &mut s,
                "cue_layout",
                json!({"index": 99, "layout": "pip-br"})
            )["ok"],
            false
        );
        assert_eq!(
            go(&mut s, "cue_layout", json!({"index": 0, "layout": null}))["ok"],
            true
        );
        assert!(!s.project().rundown.cues[0]
            .actions
            .iter()
            .any(|a| matches!(a, CueAction::Layout { .. })));
        // delete once nothing uses it
        s.assign_layout(
            "talk",
            LayoutUse {
                layout: "full-content".into(),
                slots: s.project().scene_layouts["talk"].slots.clone(),
            },
        )
        .unwrap();
        assert_eq!(
            go(&mut s, "layout_delete", json!({"id": "pip-br"}))["ok"],
            false,
            "presets cannot be deleted"
        );
        assert_eq!(
            go(&mut s, "layout_delete", json!({"id": "custom-1"}))["ok"],
            true
        );
        assert!(s.project().layouts.is_empty());
        // missing arguments are refused, not unknown
        for id in [
            "layout_save",
            "layout_delete",
            "layout_assign",
            "layout_clear",
            "cue_layout",
        ] {
            let r = crate::ui::dispatch(&mut s, 0, &json!({"op": "press", "id": id}));
            assert_eq!(r["ok"], false);
            assert!(
                !r["error"].as_str().unwrap().starts_with("no control"),
                "{id}: {r}"
            );
        }
    }

    #[test]
    fn a_slides_cue_is_handed_to_the_host_not_interpreted() {
        let mut p = project();
        p.rundown.cues.push(Cue {
            id: "next".into(),
            name: "Next slide".into(),
            actions: vec![CueAction::Slides {
                action: json!({"type": "goto", "index": 3}),
            }],
            timer_us: None,
        });
        let mut s = Studio::new(p);
        s.press(secs(2), "cue:next", None).unwrap();
        let cues = s.take_host_cues();
        assert_eq!(
            (cues.len(), cues[0].target.as_str(), cues[0].at),
            (1, "slides", secs(2))
        );
        assert_eq!(cues[0].payload, json!({"type": "goto", "index": 3}));
        assert!(s.take_host_cues().is_empty());
        let j = serde_json::to_string(&CueAction::Slides {
            action: json!({"type": "next"}),
        })
        .unwrap();
        assert_eq!(j, r#"{"type":"slides","action":{"type":"next"}}"#);
    }

    #[test]
    fn a_presentation_overlay_source_round_trips() {
        let k = SourceKind::PresentationOverlay;
        let j = serde_json::to_string(&k).unwrap();
        assert_eq!(j, r#"{"type":"presentation_overlay"}"#);
        assert_eq!(serde_json::from_str::<SourceKind>(&j).unwrap(), k);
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
