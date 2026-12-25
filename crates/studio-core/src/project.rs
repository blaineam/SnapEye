//! The project file: sources, scenes, titles and the rundown as plain JSON, versioned, with
//! migration from older versions. Other crates keep their own sections under `extensions`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::layout::{Layout, LayoutUse};
use crate::rundown::Rundown;
use crate::scene::{Corner, Id, Rect, Scene, Source};
use crate::time::Fps;
use crate::title::{builtin_templates, TitleTemplate};
use crate::transition::Transition;

pub const PROJECT_VERSION: u32 = 3;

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
    if version <= 2 {
        v = v2_to_v3(v);
    }
    Ok(v)
}

/// Version 2's corner picture was built 3.2:1 on screen (the aspect divided into canvas units): `h = w x 9/16` of a 16:9
/// canvas, at 25 % wide by default and any width the size slider gave it. Nobody could choose that shape (there was no
/// Shape row), so a saved layout's `cam1` tile that is exactly that shape, sitting in a corner with the 2 % margin, becomes
/// the 16:9 picture of the same width in the same corner. Any other geometry is the person's own and is left alone.
fn v2_to_v3(mut v: Value) -> Value {
    let Some(o) = v.as_object_mut() else {
        return v;
    };
    o.insert("version".into(), json!(3));
    let near = |x: f64, want: f64| (x - want).abs() < 1e-4;
    if let Some(Value::Array(layouts)) = o.get_mut("layouts") {
        for l in layouts {
            let Some(Value::Array(tiles)) = l.get_mut("tiles") else {
                continue;
            };
            for t in tiles {
                if t.get("slot").and_then(Value::as_str) != Some("cam1") {
                    continue;
                }
                let Some(r) = t.get_mut("rect").and_then(Value::as_object_mut) else {
                    continue;
                };
                let g =
                    |k: &str, r: &serde_json::Map<String, Value>| r.get(k).and_then(Value::as_f64);
                let (Some(x), Some(y), Some(w), Some(h)) =
                    (g("x", r), g("y", r), g("w", r), g("h", r))
                else {
                    continue;
                };
                if !(0.05..=0.6).contains(&w) || !near(h, w * 9.0 / 16.0) {
                    continue;
                }
                let (left, right) = (near(x, 0.02), near(x, 1.0 - 0.02 - w));
                let (top, bottom) = (near(y, 0.02), near(y, 1.0 - 0.02 - h));
                if (left || right) && (top || bottom) {
                    let c = match (left, top) {
                        (true, true) => Corner::TopLeft,
                        (false, true) => Corner::TopRight,
                        (true, false) => Corner::BottomLeft,
                        (false, false) => Corner::BottomRight,
                    };
                    let n = Rect::pip(c, w as f32, 16.0 / 9.0, 0.02);
                    r.insert("x".into(), json!(n.x));
                    r.insert("y".into(), json!(n.y));
                    r.insert("w".into(), json!(n.w));
                    r.insert("h".into(), json!(n.h));
                }
            }
        }
    }
    v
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

    fn v2_with_cam(x: f64, y: f64, w: f64, h: f64) -> String {
        json!({"version": 2, "name": "Old", "canvas": {"width": 1920, "height": 1080},
            "fps": {"num": 30, "den": 1},
            "layouts": [{"id": "custom-1", "name": "Mine", "tiles": [
                {"slot": "content", "rect": {"x": 0.0, "y": 0.0, "w": 1.0, "h": 1.0}},
                {"slot": "cam1", "rect": {"x": x, "y": y, "w": w, "h": h}}]}]})
        .to_string()
    }

    fn cam_rect(p: &Project) -> Rect {
        p.layouts[0].tiles[1].rect
    }

    /// The old corner picture (a 3.2:1 strip), at the default and at any size the slider gave it, keeps its width and corner and
    /// becomes 16:9.
    #[test]
    fn the_old_strip_at_any_size_migrates_to_16_9_in_the_same_corner() {
        for w in [0.15f64, 0.25, 0.33, 0.5] {
            let h = w * 9.0 / 16.0;
            let corners = [
                (1.0 - 0.02 - w, 1.0 - 0.02 - h, Corner::BottomRight),
                (0.02, 1.0 - 0.02 - h, Corner::BottomLeft),
                (1.0 - 0.02 - w, 0.02, Corner::TopRight),
                (0.02, 0.02, Corner::TopLeft),
            ];
            for (x, y, c) in corners {
                let p = Project::from_json(&v2_with_cam(x, y, w, h)).unwrap();
                assert_eq!(p.version, PROJECT_VERSION);
                let want = Rect::pip(c, w as f32, 16.0 / 9.0, 0.02);
                let got = cam_rect(&p);
                assert!(
                    (got.x - want.x).abs() < 1e-6
                        && (got.y - want.y).abs() < 1e-6
                        && (got.w - want.w).abs() < 1e-6
                        && (got.h - want.h).abs() < 1e-6,
                    "{w} {c:?} {got:?} {want:?}"
                );
                assert!(((got.w * 16.0 / 9.0) / got.h - 16.0 / 9.0).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn a_picture_the_person_shaped_is_left_alone() {
        for (x, y, w, h) in [
            (0.73, 0.859375, 0.3, 0.168),
            (0.4, 0.4, 0.25, 0.140625),
            (0.73, 0.859375, 0.25, 0.2),
            (0.73, 0.859375, 0.3, 0.3),
            (0.4, 0.4, 0.3, 0.16875),
            (0.72, 0.859375, 0.25, 0.140625),
        ] {
            let p = Project::from_json(&v2_with_cam(x, y, w, h)).unwrap();
            let r = cam_rect(&p);
            assert_eq!(
                (r.x, r.y, r.w, r.h),
                (x as f32, y as f32, w as f32, h as f32)
            );
        }
        // Saved by this version, the old numbers are a choice and stay.
        let mut doc: Value =
            serde_json::from_str(&v2_with_cam(0.73, 0.859375, 0.25, 0.140625)).unwrap();
        doc["version"] = json!(3);
        let p = Project::from_json(&doc.to_string()).unwrap();
        assert_eq!(cam_rect(&p).h, 0.140625);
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
