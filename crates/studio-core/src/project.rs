//! The project file: sources, scenes, titles and the rundown as plain JSON, versioned, with
//! migration from older versions. Other crates keep their own sections under `extensions`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::layout::{Layout, LayoutUse};
use crate::rundown::Rundown;
use crate::scene::{Id, Scene, Source};
use crate::time::Fps;
use crate::title::{builtin_templates, TitleTemplate};
use crate::transition::Transition;

pub const PROJECT_VERSION: u32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub name: String,
    pub canvas: Canvas,
    pub fps: Fps,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub titles: Vec<TitleTemplate>,
    #[serde(default)]
    pub rundown: Rundown,
    /// Name of the rundown in use, when it was saved or loaded under one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rundown_name: Option<String>,
    /// Rundowns saved under a name (additive).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rundowns: BTreeMap<String, Rundown>,
    /// Planned shows (local only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shows: Vec<crate::show::Show>,
    /// Saved set-ups, by id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub presets: BTreeMap<Id, crate::show::Preset>,
    /// Where the program holds when paused.
    #[serde(default, skip_serializing_if = "crate::show::PauseConfig::is_default")]
    pub pause: crate::show::PauseConfig,
    /// Outputs that are not the canvas's own shape, by output name (`stream`, `recording`, `vcam`,
    /// `ndi`, `srt`, `preview`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub output_formats: BTreeMap<String, crate::outformat::OutputFormat>,
    /// How the audio-only picture moves (bars or a wave).
    #[serde(
        default,
        skip_serializing_if = "crate::show::VisualizerStyle::is_default"
    )]
    pub visualizer: crate::show::VisualizerStyle,
    /// How each source's picture is turned, mirrored and cropped before layout, by source id
    /// (additive).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub orientations: BTreeMap<Id, crate::scene::Orientation>,
    /// The overlay library (additive).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlays: Vec<crate::overlay::Overlay>,
    /// The person's own title designs, saved as presets (additive).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub design_presets: Vec<crate::design::SavedDesign>,
    /// The bug: corner marks over the program (additive).
    #[serde(default, skip_serializing_if = "crate::bug::BugConfig::is_empty")]
    pub bug: crate::bug::BugConfig,
    /// The media pool: files clips can play (additive).
    #[serde(default)]
    pub media: Vec<crate::media::MediaItem>,
    /// Custom multi-view layouts (additive; the built-in presets need not be saved).
    #[serde(default)]
    pub layouts: Vec<Layout>,
    /// Which layout a scene starts with and which source fills each slot, by scene id.
    #[serde(default)]
    pub scene_layouts: BTreeMap<Id, LayoutUse>,
    #[serde(default = "default_transition")]
    pub default_transition: Transition,
    /// Sections owned by other crates (`director`, `mixer`, `voice`, ...), kept verbatim.
    #[serde(default)]
    pub extensions: BTreeMap<String, Value>,
}

fn default_transition() -> Transition {
    Transition::Fade {
        duration_us: 500_000,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProjectError {
    #[error("not a SnapEye Studio project: {0}")]
    Invalid(String),
    #[error("this project is version {0}; this app understands up to {PROJECT_VERSION}")]
    TooNew(u32),
}

impl Project {
    pub fn new(name: &str) -> Self {
        Project {
            version: PROJECT_VERSION,
            name: name.into(),
            canvas: Canvas {
                width: 1920,
                height: 1080,
            },
            fps: Fps::F30,
            sources: vec![],
            scenes: vec![],
            titles: builtin_templates(),
            rundown: Rundown::default(),
            rundown_name: None,
            rundowns: BTreeMap::new(),
            media: vec![],
            bug: Default::default(),
            orientations: BTreeMap::new(),
            overlays: vec![],
            design_presets: vec![],
            visualizer: Default::default(),
            output_formats: BTreeMap::new(),
            shows: vec![],
            presets: BTreeMap::new(),
            pause: Default::default(),
            layouts: vec![],
            scene_layouts: BTreeMap::new(),
            default_transition: default_transition(),
            extensions: BTreeMap::new(),
        }
    }

    /// A layout by id: the project's own, else a built-in preset.
    pub fn layout(&self, id: &str) -> Option<Layout> {
        self.layouts
            .iter()
            .find(|l| l.id == id)
            .cloned()
            .or_else(|| {
                crate::layout::presets::all()
                    .into_iter()
                    .find(|l| l.id == id)
            })
    }

    /// Add the scenes over the engine's own pictures if they are not there: `pause-card` named
    /// "Paused" (the holding card) and `audio-only` (bars or a wave for a show with no cameras).
    /// They stay out of the strip until used (see the scene items' `hidden`).
    pub fn add_builtin_scenes(&mut self) {
        for (src, scene, name) in [
            ("pause_card", "pause-card", "Paused"),
            ("visualizer", "audio-only", "Audio only"),
        ] {
            if !self.sources.iter().any(|s| s.id == src) {
                self.sources.push(Source {
                    id: src.into(),
                    name: name.into(),
                    kind: crate::scene::SourceKind::Generated { name: src.into() },
                });
            }
            if self.scene(scene).is_none() {
                self.scenes.push(Scene {
                    id: scene.into(),
                    name: name.into(),
                    layers: vec![crate::scene::Layer::full(src)],
                });
            }
        }
    }

    pub fn scene(&self, id: &str) -> Option<&Scene> {
        self.scenes.iter().find(|s| s.id == id)
    }

    /// Everything wrong with the project, in plain words (empty when it is sound).
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let dup = |ids: Vec<&Id>, what: &str, out: &mut Vec<String>| {
            for (i, a) in ids.iter().enumerate() {
                if ids[..i].contains(a) {
                    out.push(format!("two {what} are called '{a}'"));
                }
            }
        };
        dup(
            self.sources.iter().map(|s| &s.id).collect(),
            "sources",
            &mut out,
        );
        dup(
            self.scenes.iter().map(|s| &s.id).collect(),
            "scenes",
            &mut out,
        );
        dup(
            self.rundown.cues.iter().map(|s| &s.id).collect(),
            "cues",
            &mut out,
        );
        for s in &self.scenes {
            out.extend(
                s.problems(&self.sources)
                    .into_iter()
                    .map(|p| format!("scene '{}': {p}", s.id)),
            );
        }
        for c in &self.rundown.cues {
            out.extend(self.cue_problems(c));
        }
        dup(
            self.layouts.iter().map(|l| &l.id).collect(),
            "layouts",
            &mut out,
        );
        for l in &self.layouts {
            out.extend(
                l.problems()
                    .into_iter()
                    .map(|p| format!("layout '{}': {p}", l.id)),
            );
        }
        for (scene, u) in &self.scene_layouts {
            if self.scene(scene).is_none() {
                out.push(format!("layout use for unknown scene '{scene}'"));
            }
            if self.layout(&u.layout).is_none() {
                out.push(format!(
                    "scene '{scene}' uses unknown layout '{}'",
                    u.layout
                ));
                continue;
            }
            for (slot, source) in &u.slots {
                if !self.sources.iter().any(|s| &s.id == source) {
                    out.push(format!(
                        "scene '{scene}' slot '{slot}' uses unknown source '{source}'"
                    ));
                }
            }
        }
        for src in &self.sources {
            if let crate::scene::SourceKind::Media {
                start_at_us,
                end_at_us,
                volume,
                ..
            } = &src.kind
            {
                if end_at_us.is_some_and(|e| e <= *start_at_us) {
                    out.push(format!("clip '{}' ends before it starts", src.id));
                }
                if !(0.0..=1.5).contains(volume) {
                    out.push(format!("clip '{}' has a volume outside 0..1.5", src.id));
                }
            }
        }
        for (name, f) in &self.output_formats {
            if crate::outformat::parse_output(name).is_none() {
                out.push(format!("no output called '{name}'"));
            }
            out.extend(
                f.problems()
                    .into_iter()
                    .map(|p| format!("output '{name}': {p}")),
            );
            if let crate::outformat::Crop::FollowSource { id } = &f.crop {
                if !self.sources.iter().any(|s| &s.id == id) {
                    out.push(format!("output '{name}' follows unknown source '{id}'"));
                }
            }
        }
        dup(
            self.overlays.iter().map(|o| &o.id).collect(),
            "overlays",
            &mut out,
        );
        for o in &self.overlays {
            out.extend(
                o.problems()
                    .into_iter()
                    .map(|p| format!("overlay '{}': {p}", o.id)),
            );
        }
        dup(
            self.design_presets.iter().map(|d| &d.id).collect(),
            "design presets",
            &mut out,
        );
        for d in &self.design_presets {
            out.extend(
                d.design
                    .problems()
                    .into_iter()
                    .map(|p| format!("design preset '{}': {p}", d.id)),
            );
        }
        dup(
            self.media.iter().map(|m| &m.id).collect(),
            "media files",
            &mut out,
        );
        for t in &self.titles {
            if let Err(e) = t.validate() {
                out.push(format!("title '{}': {e}", t.id));
            }
        }
        out
    }

    /// Everything wrong with one cue's actions (they must name scenes, layouts, titles, clips and
    /// marks that exist).
    pub fn cue_problems(&self, c: &crate::rundown::Cue) -> Vec<String> {
        let mut out = Vec::new();
        for a in &c.actions {
            match a {
                crate::rundown::CueAction::Scene { scene, .. } if self.scene(scene).is_none() => {
                    out.push(format!(
                        "cue '{}' switches to unknown scene '{scene}'",
                        c.id
                    ))
                }
                crate::rundown::CueAction::Layout { scene, layout, .. } => {
                    if self.layout(layout).is_none() {
                        out.push(format!(
                            "cue '{}' switches to unknown layout '{layout}'",
                            c.id
                        ));
                    }
                    if let Some(s) = scene.as_ref().filter(|s| self.scene(s).is_none()) {
                        out.push(format!(
                            "cue '{}' changes the layout of unknown scene '{s}'",
                            c.id
                        ));
                    }
                }
                crate::rundown::CueAction::Overlay { overlay, .. }
                    if !self.overlays.iter().any(|o| &o.id == overlay) =>
                {
                    out.push(format!(
                        "cue '{}' controls unknown overlay '{overlay}'",
                        c.id
                    ))
                }
                crate::rundown::CueAction::Host { target, .. } if target.is_empty() => {
                    out.push(format!("cue '{}' has a host command with no target", c.id))
                }
                crate::rundown::CueAction::Bug { mark: Some(m), .. }
                    if !self.bug.marks.iter().any(|x| &x.id == m) =>
                {
                    out.push(format!("cue '{}' controls unknown bug mark '{m}'", c.id))
                }
                crate::rundown::CueAction::Media { clip, .. }
                    if !self.sources.iter().any(|s| {
                        &s.id == clip && matches!(s.kind, crate::scene::SourceKind::Media { .. })
                    }) =>
                {
                    out.push(format!("cue '{}' controls unknown clip '{clip}'", c.id))
                }
                crate::rundown::CueAction::Title { template, .. }
                    if !self.titles.iter().any(|t| &t.id == template) =>
                {
                    out.push(format!("cue '{}' shows unknown title '{template}'", c.id))
                }
                _ => {}
            }
        }
        out
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a project is always serialisable")
    }

    /// Load a project of any known version, migrating it to the current one.
    pub fn from_json(text: &str) -> Result<Project, ProjectError> {
        let v: Value =
            serde_json::from_str(text).map_err(|e| ProjectError::Invalid(e.to_string()))?;
        let v = migrate(v)?;
        serde_json::from_value(v).map_err(|e| ProjectError::Invalid(e.to_string()))
    }
}

/// Bring a project document up to [`PROJECT_VERSION`], one version at a time.
pub fn migrate(mut v: Value) -> Result<Value, ProjectError> {
    let version = v
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| ProjectError::Invalid("no version".into()))? as u32;
    if version > PROJECT_VERSION {
        return Err(ProjectError::TooNew(version));
    }
    if version == 0 {
        return Err(ProjectError::Invalid("version 0".into()));
    }
    if version == 1 {
        v = v1_to_v2(v);
    }
    Ok(v)
}

/// Version 1 kept scenes as flat lists of source ids, the frame rate as a number, the fade as
/// `transition_ms`, and cues as `{id, name, scene}`.
fn v1_to_v2(mut v: Value) -> Value {
    let o = v
        .as_object_mut()
        .expect("checked by the caller reading a field");
    o.insert("version".into(), json!(2));
    if let Some(n) = o.get("fps").and_then(Value::as_u64) {
        o.insert("fps".into(), json!({"num": n, "den": 1}));
    }
    o.entry("canvas")
        .or_insert(json!({"width": 1920, "height": 1080}));
    if let Some(ms) = o.remove("transition_ms").and_then(|x| x.as_u64()) {
        let t = if ms == 0 {
            json!({"type": "cut"})
        } else {
            json!({"type": "fade", "duration_us": ms * 1000})
        };
        o.insert("default_transition".into(), t);
    }
    if let Some(Value::Array(scenes)) = o.get_mut("scenes") {
        for s in scenes {
            if let Some(so) = s.as_object_mut() {
                let sources = so.remove("sources").unwrap_or(json!([]));
                let layers: Vec<Value> = sources
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|id| json!({"source": id, "transform": {"rect": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0}}}))
                    .collect();
                so.insert("layers".into(), json!(layers));
            }
        }
    }
    if let Some(Value::Array(cues)) = o.remove("cues") {
        let cues: Vec<Value> = cues
            .into_iter()
            .map(|c| json!({"id": c["id"], "name": c["name"], "actions": [{"type": "scene", "scene": c["scene"]}]}))
            .collect();
        o.insert("rundown".into(), json!({"cues": cues}));
    }
    o.entry("titles").or_insert(json!(builtin_templates()));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rundown::{Cue, CueAction};
    use crate::scene::{Layer, SourceKind};

    fn sample() -> Project {
        let mut p = Project::new("Sunday");
        p.sources.push(Source {
            id: "cam1".into(),
            name: "Cam 1".into(),
            kind: SourceKind::Camera { device: "0".into() },
        });
        p.scenes.push(Scene {
            id: "wide".into(),
            name: "Wide".into(),
            layers: vec![Layer::full("cam1")],
        });
        p.rundown.cues.push(Cue {
            id: "c1".into(),
            name: "Open".into(),
            actions: vec![CueAction::Scene {
                scene: "wide".into(),
                transition: None,
            }],
            timer_us: None,
        });
        p.extensions.insert("director".into(), json!({"pace": 0.4}));
        p
    }

    #[test]
    fn round_trips_and_keeps_extension_sections() {
        let p = sample();
        let q = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(p, q);
        assert_eq!(q.extensions["director"]["pace"], 0.4);
        assert!(q.problems().is_empty(), "{:?}", q.problems());
    }

    #[test]
    fn version_1_is_migrated() {
        let v1 = r#"{
          "version": 1, "name": "Old show", "fps": 30, "transition_ms": 750,
          "sources": [{"id":"cam1","name":"Cam","kind":{"type":"camera","device":"0"}}],
          "scenes": [{"id":"wide","name":"Wide","sources":["cam1"]}],
          "cues": [{"id":"c1","name":"Open","scene":"wide"}]
        }"#;
        let p = Project::from_json(v1).unwrap();
        assert_eq!(p.version, PROJECT_VERSION);
        assert_eq!(p.fps, Fps::F30);
        assert_eq!(
            p.default_transition,
            Transition::Fade {
                duration_us: 750_000
            }
        );
        assert_eq!(p.scenes[0].layers[0].source, "cam1");
        assert!(
            matches!(&p.rundown.cues[0].actions[0], CueAction::Scene { scene, .. } if scene == "wide")
        );
        assert_eq!(p.titles.len(), 2);
        assert!(p.problems().is_empty(), "{:?}", p.problems());
    }

    #[test]
    fn newer_and_broken_files_are_refused_not_guessed() {
        assert_eq!(
            Project::from_json(r#"{"version": 99}"#),
            Err(ProjectError::TooNew(99))
        );
        assert!(matches!(
            Project::from_json("[]"),
            Err(ProjectError::Invalid(_))
        ));
        assert!(matches!(
            Project::from_json(r#"{"version":0}"#),
            Err(ProjectError::Invalid(_))
        ));
        assert!(matches!(
            Project::from_json(r#"{"version":2,"name":3}"#),
            Err(ProjectError::Invalid(_))
        ));
    }

    #[test]
    fn problems_name_the_culprit() {
        let mut p = sample();
        p.scenes.push(p.scenes[0].clone());
        p.rundown.cues[0].actions.push(CueAction::Scene {
            scene: "nope".into(),
            transition: None,
        });
        p.rundown.cues[0].actions.push(CueAction::Title {
            template: "ghost".into(),
            values: Default::default(),
        });
        let probs = p.problems().join("|");
        assert!(probs.contains("two scenes are called 'wide'"));
        assert!(probs.contains("unknown scene 'nope'"));
        assert!(probs.contains("unknown title 'ghost'"));
    }
}
