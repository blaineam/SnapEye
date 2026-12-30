//! The sample production ("Open Desk") for a computer shell: loads design/demo-studio (format
//! version 1) into the engine with ordinary presses, when the person asks for it (the first-run
//! choice, or a capture that names it). Everything it adds has an id that starts `demo-`, so one
//! call clears it, and nothing that already exists is touched. The Apple shells load it in Swift
//! (`DemoStudio.swift`; the steps here follow theirs) and clear it here, through the engine's
//! `project_samples {on: false}`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::{handle, Frame, StudioState};

pub use studio_core::samples::{is_sample, PREFIX};

/// Scenes and sources a fresh engine starts with; anything else that is not a sample is the
/// person's own.
const STARTER: [&str; 10] = [
    "scene-1",
    "wide",
    "closeup",
    "standby",
    "pause-card",
    "audio-only",
    "cam1",
    "cam2",
    "guest",
    "slides",
];

/// The engine's own holding scenes (the strip keeps them out of sight until used).
const BUILTIN: [&str; 2] = ["pause-card", "audio-only"];

/// One thing the loader asks the engine to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Press(String, Value),
    /// A fader or other option.
    Set(String, Value),
    /// A scene made from several layers: save a layout from the tiles, give it to the scene, fill
    /// each slot, and switch the scene to it.
    Layers {
        scene: String,
        tiles: Vec<(String, String, [f64; 4], bool)>,
    },
}

/// A picture to push into a pushed source: the sources' ids and the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub source: String,
    pub file: PathBuf,
}

pub struct Pack {
    pub dir: PathBuf,
    pub manifest: Value,
}

impl Pack {
    pub fn load(dir: &Path) -> Result<Pack, String> {
        let text = std::fs::read_to_string(dir.join("demo-studio.json"))
            .map_err(|e| format!("no sample studio at {}: {e}", dir.display()))?;
        let manifest: Value =
            serde_json::from_str(&text).map_err(|e| format!("the sample studio file: {e}"))?;
        if manifest["format"] != "snapeye-demo-studio" || manifest["version"] != 1 {
            return Err("the sample studio is a version this app does not know".into());
        }
        Ok(Pack {
            dir: dir.into(),
            manifest,
        })
    }

    fn list(&self, key: &str) -> Vec<&Value> {
        self.manifest[key]
            .as_array()
            .map(|a| a.iter().collect())
            .unwrap_or_default()
    }
    fn path(&self, rel: &str) -> String {
        self.dir.join(rel).to_string_lossy().into_owned()
    }

    /// Cameras and the full-screen graphics (title card, slide) are pictures pushed into sources.
    pub fn pictures(&self) -> Vec<Picture> {
        let mut out: Vec<Picture> = self
            .list("cameras")
            .iter()
            .filter_map(|c| Some((c["id"].as_str()?, c["image"].as_str()?)))
            .map(|(id, f)| Picture {
                source: id.into(),
                file: self.dir.join(f),
            })
            .collect();
        for g in self.list("graphics") {
            if matches!(g["kind"].as_str(), Some("full_screen" | "slide")) {
                if let (Some(id), Some(f)) = (g["id"].as_str(), g["image"].as_str()) {
                    out.push(Picture {
                        source: id.into(),
                        file: self.dir.join(f),
                    });
                }
            }
        }
        out
    }

    pub fn steps(&self) -> Vec<Step> {
        let mut out = vec![];
        let name = |v: &Value| v["name"].as_str().unwrap_or_default().to_string();
        let phone = |id: &str| json!({"type": "phone", "peer": id});
        for p in self.pictures() {
            let nm = self
                .list("cameras")
                .iter()
                .chain(self.list("graphics").iter())
                .find(|v| v["id"] == p.source.as_str())
                .map(|v| name(v))
                .unwrap_or_else(|| p.source.clone());
            out.push(Step::Press(
                "source_add".into(),
                json!({"id": p.source, "name": nm, "scene": false, "kind": phone(&p.source)}),
            ));
        }
        for g in self.list("graphics") {
            if !matches!(
                g["kind"].as_str(),
                Some("lower_third" | "name_strap" | "logo_bug")
            ) {
                continue;
            }
            // The sample titles are the person's own kind of title (a design from the gallery), so
            // they can be edited, moved and deleted like any other; the logo is a picture overlay.
            let design = match g["kind"].as_str() {
                Some("lower_third") => Some("lower-third-bar"),
                Some("name_strap") => Some("name-strap"),
                _ => None,
            };
            if let Some(preset) = design {
                // The sample titles show on every stage, as they always did.
                let mut a =
                    json!({"preset": preset, "id": g["id"], "name": g["name"], "global": true});
                if g["fields"].is_object() {
                    a["fields"] = g["fields"].clone();
                }
                out.push(Step::Press("design_add".into(), a));
                continue;
            }
            let mut a = json!({"preset": "image-corner", "id": g["id"], "name": g["name"],
                "image": self.path(g["image"].as_str().unwrap_or_default()),
                "anchor": "top_left", "margin_pct": 0, "size_pct": 100, "global": true});
            if g["fields"].is_object() {
                a["fields"] = g["fields"].clone();
            }
            out.push(Step::Press("overlay_add".into(), a));
        }
        for c in self.list("media") {
            out.push(Step::Press(
                "media_import".into(),
                json!({"path": self.path(c["path"].as_str().unwrap_or_default()), "id": c["id"],
                    "name": c["name"], "duration_us": c["duration_s"].as_f64().unwrap_or(0.0) * 1e6,
                    "has_audio": false}),
            ));
        }
        for ch in self.list("mixer") {
            let mut a = json!({"id": ch["id"], "name": ch["name"], "channels": 1});
            if let Some(bed) = ch["bed"].as_str() {
                // the engine plays its own sample sound
                a["demo"] = json!(if bed.contains("music") {
                    "music"
                } else {
                    "voice"
                });
            }
            out.push(Step::Press("channel_add".into(), a));
            let id = ch["id"].as_str().unwrap_or_default();
            out.push(Step::Set(format!("gain:{id}"), ch["gain_db"].clone()));
            out.push(Step::Set(
                format!("pan:{id}"),
                json!(ch["pan"].as_f64().unwrap_or(0.0) * 100.0),
            ));
        }
        let clips: BTreeSet<&str> = self
            .list("media")
            .iter()
            .filter_map(|m| m["id"].as_str())
            .collect();
        for s in self.list("scenes") {
            let layers = s["layers"].as_array().cloned().unwrap_or_default();
            let sid = s["id"].as_str().unwrap_or_default();
            if let [only] = layers.as_slice() {
                if let Some(src) = only["source"].as_str() {
                    if clips.contains(src) {
                        out.push(Step::Press("media_scene".into(), json!({"id": src})));
                        continue;
                    }
                }
            }
            out.push(Step::Press(
                "source_add".into(),
                json!({"id": sid, "name": s["name"], "scene": true, "kind": phone(sid)}),
            ));
            let rect = |l: &Value| -> [f64; 4] {
                let r = l["rect"].as_array().cloned().unwrap_or_default();
                let n = |i: usize| r.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                [n(0), n(1), n(2), n(3)]
            };
            let plain = layers.len() == 1
                && rect(&layers[0]) == [0.0, 0.0, 1.0, 1.0]
                && layers[0]["source"] == sid;
            if !plain {
                out.push(Step::Layers {
                    scene: sid.into(),
                    tiles: layers
                        .iter()
                        .enumerate()
                        .map(|(i, l)| {
                            (
                                format!("s{i}"),
                                l["source"].as_str().unwrap_or_default().into(),
                                rect(l),
                                l["frame"].as_bool().unwrap_or(false),
                            )
                        })
                        .collect(),
                });
            }
        }
        let titles: Vec<&str> = self
            .list("graphics")
            .iter()
            .filter(|g| matches!(g["kind"].as_str(), Some("lower_third" | "name_strap")))
            .filter_map(|g| g["id"].as_str())
            .collect();
        for (i, c) in self.list("rundown").iter().enumerate() {
            let wanted = c["scene"].as_str().unwrap_or_default();
            // a clip's scene is the engine's own, with the clip's id
            let scene = self
                .list("scenes")
                .iter()
                .find(|s| s["id"] == wanted)
                .and_then(|s| s["layers"][0]["source"].as_str())
                .filter(|src| clips.contains(src))
                .map_or_else(|| wanted.to_string(), str::to_string);
            let mut actions = vec![json!({"type": "scene", "scene": scene})];
            // each cue leaves exactly its own title up
            for t in &titles {
                actions.push(json!({"type": "overlay", "overlay": t, "on": c["title"] == *t}));
            }
            out.push(Step::Press(
                "cue_add".into(),
                json!({"name": c["name"], "id": format!("demo-cue-{}", i + 1), "actions": actions}),
            ));
        }
        out
    }
}

/// A person with their own set-up gets no samples: any scene or source that is neither a sample
/// nor part of the fresh start.
pub fn has_own_setup(scene_ids: &[String], source_ids: &[String]) -> bool {
    let own = |id: &String| {
        !is_sample(id) && !STARTER.contains(&id.as_str()) && !id.starts_with("builtin")
    };
    scene_ids.iter().any(own) || source_ids.iter().any(own)
}

fn items(state: &Value, kind: &str) -> Vec<Value> {
    state["items"]
        .as_array()
        .map(|a| a.iter().filter(|i| i["kind"] == kind).cloned().collect())
        .unwrap_or_default()
}
fn ids(state: &Value, kind: &str) -> Vec<String> {
    items(state, kind)
        .iter()
        .filter_map(|i| i["id"].as_str().map(String::from))
        .collect()
}

/// The engine's state, or an error in words.
fn state(s: &StudioState) -> Result<Value, String> {
    let r = handle(s, &json!({"op": "state"}));
    if r["ok"] != true {
        return Err(r["error"]
            .as_str()
            .unwrap_or("the engine did not answer")
            .into());
    }
    Ok(r["state"].clone())
}

fn press(s: &StudioState, id: &str, arg: Value) -> Result<Value, String> {
    let r = handle(s, &json!({"op": "press", "id": id, "arg": arg}));
    if r["ok"] == true {
        Ok(r["state"].clone())
    } else {
        Err(r["error"].as_str().unwrap_or("refused").to_string())
    }
}

/// Whether the engine has a set-up of the person's own (so no samples are added).
pub fn own_setup(s: &StudioState) -> Result<bool, String> {
    let st = state(s)?;
    Ok(has_own_setup(&ids(&st, "scene"), &[]))
}

/// What the engine lists as samples right now.
pub fn loaded(s: &StudioState) -> bool {
    state(s)
        .map(|st| ids(&st, "scene").iter().any(|i| is_sample(i)))
        .unwrap_or(false)
}

/// Whether anything of the sample production is in the set-up (a scene, a channel, a title, a cue
/// or a clip), so there is something for [`clear`] to take out.
pub fn present(s: &StudioState) -> bool {
    state(s)
        .map(|st| {
            ["scene", "channel", "overlay", "cue", "media_item"]
                .iter()
                .any(|k| ids(&st, k).iter().any(|i| is_sample(i)))
        })
        .unwrap_or(false)
}

fn picture(file: &Path) -> Option<Frame> {
    let img = image::open(file).ok()?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    // 1280 wide is plenty for the program and keeps the push cheap
    let img = if w > 1280 {
        image::imageops::resize(
            &img,
            1280,
            h * 1280 / w,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    Some(Frame {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

/// Put the pack's pictures into the sample sources again (after a saved project is opened, whose
/// sample sources start without a picture).
pub fn refresh_pictures(s: &StudioState, pack: &Pack) {
    for p in pack.pictures() {
        if let Some(f) = picture(&p.file) {
            s.set_source_frame(&p.source, &f);
        }
    }
}

/// Load the pack. Steps the engine refuses are collected, not fatal (a clip that cannot be probed
/// leaves the rest in place). `skip` holds ids the person deleted by hand earlier.
pub fn load(s: &StudioState, pack: &Pack, skip: &BTreeSet<String>) -> Result<Vec<String>, String> {
    let mut problems = vec![];
    // A blank studio's one empty scene makes way for the samples (it comes back when they are
    // cleared); a scene beside others is the person's and stays.
    // (Empty means as the engine made it: still called "Scene 1" and holding only itself. One the
    // person renamed or put something in stays beside the samples.)
    let before = state(s)?;
    let own: Vec<String> = ids(&before, "scene")
        .into_iter()
        .filter(|i| !is_sample(i) && !BUILTIN.contains(&i.as_str()))
        .collect();
    // (A layout the person gave it, with their camera in a slot, is something put in too.)
    let untouched = items(&before, "scene")
        .iter()
        .any(|i| i["id"] == "scene-1" && i["name"] == "Scene 1")
        && items(&before, "layer")
            .iter()
            .filter(|l| l["scene"] == "scene-1")
            .count()
            <= 1
        && !items(&before, "scene_layout")
            .iter()
            .any(|u| u["scene"] == "scene-1");
    let blank = own == ["scene-1"] && untouched;
    // a clip this computer cannot read (no video decoder) takes its scene and its cue's switch
    // with it, instead of failing three times
    let mut unread: BTreeSet<String> = BTreeSet::new();
    for mut step in pack.steps() {
        if let Step::Press(id, arg) = &mut step {
            if id == "media_scene" && arg["id"].as_str().is_some_and(|c| unread.contains(c)) {
                continue;
            }
            if id == "cue_add" {
                if let Some(a) = arg["actions"].as_array_mut() {
                    a.retain(|x| x["scene"].as_str().is_none_or(|s| !unread.contains(s)));
                }
            }
        }
        let added = match &step {
            Step::Press(_, a) => a["id"].as_str().filter(|i| is_sample(i)).map(String::from),
            Step::Layers { scene, .. } => Some(scene.clone()),
            Step::Set(id, _) => id.split_once(':').map(|(_, c)| c.to_string()),
        };
        if added.as_ref().is_some_and(|i| skip.contains(i)) {
            continue;
        }
        match step {
            Step::Set(id, value) => {
                let r = handle(s, &json!({"op": "set_option", "id": id, "value": value}));
                if r["ok"] != true {
                    problems.push(format!("{id}: {}", r["error"]));
                }
            }
            Step::Press(id, arg) => {
                let clip = (id == "media_import")
                    .then(|| arg["id"].as_str().map(String::from))
                    .flatten();
                if let Err(e) = press(s, &id, arg) {
                    problems.push(format!("{id}: {e}"));
                    unread.extend(clip);
                }
            }
            Step::Layers { scene, tiles } => {
                let wire: Vec<Value> = tiles
                    .iter()
                    .map(|(slot, _, r, frame)| {
                        json!({"slot": slot, "rect": {"x": r[0], "y": r[1], "w": r[2], "h": r[3]}, "z": 0,
                            "style": if *frame { json!({"border": {"width": 0.003, "color": [255, 255, 255]}, "corner_radius": 0.06, "shadow": true}) } else { json!({}) }})
                    })
                    .collect();
                let before = ids(&state(s)?, "layout");
                if let Err(e) = press(
                    s,
                    "layout_save",
                    json!({"name": format!("Sample {scene}"), "tiles": wire}),
                ) {
                    problems.push(format!("layout_save: {e}"));
                    continue;
                }
                let st = state(s)?;
                let Some(layout) = ids(&st, "layout").into_iter().find(|l| !before.contains(l))
                else {
                    continue;
                };
                for (slot, source, _, _) in &tiles {
                    if let Err(e) = press(
                        s,
                        "layout_assign",
                        json!({"scene": scene, "slot": slot, "source": source}),
                    ) {
                        problems.push(format!("layout_assign: {e}"));
                    }
                }
                // `layout:` switches the program scene: put this scene there for the moment
                let _ = press(s, &format!("preview:{scene}"), Value::Null);
                let _ = press(s, "cut", Value::Null);
                if let Err(e) = press(s, &format!("layout:{layout}"), Value::Null) {
                    problems.push(format!("layout: {e}"));
                }
            }
        }
    }
    for p in pack.pictures() {
        match picture(&p.file) {
            Some(f) => {
                s.set_source_frame(&p.source, &f);
            }
            None => problems.push(format!("picture {}: cannot read it", p.file.display())),
        }
    }
    if let Some(start) = pack.manifest["start"].as_object() {
        for (key, op) in [("preview", None), ("program", Some("cut"))] {
            if let Some(sc) = start.get(key).and_then(Value::as_str) {
                let _ = press(s, &format!("preview:{sc}"), Value::Null);
                if let Some(op) = op {
                    let _ = press(s, op, Value::Null);
                }
            }
        }
        if let Some(sc) = start.get("preview").and_then(Value::as_str) {
            let _ = press(s, &format!("preview:{sc}"), Value::Null);
        }
    }
    // The new set-up's flat colour scenes, unused cues and empty microphones only get in the way
    // once the samples are in (the same as the Mac). Removing a source takes its scenes with it.
    for cue in ["welcome", "message", "close"] {
        let _ = press(s, "cue_remove", json!({"id": cue}));
    }
    // (a person's Studio starts blank and has none of these; the test rig does)
    let have = ids(&state(s)?, "scene");
    for (source, scene) in [
        ("cam1", "closeup"),
        ("cam2", "wide"),
        ("standby", "standby"),
    ] {
        if !have.iter().any(|i| i == scene) {
            continue;
        }
        if let Err(e) = press(s, "source_remove", json!({"id": source})) {
            problems.push(format!("source_remove {source}: {e}"));
        }
    }
    for mic in ["mic1", "mic2"] {
        let _ = press(s, "channel_remove", json!({"id": mic}));
    }
    if blank {
        let _ = press(s, "source_remove", json!({"id": "scene-1"}));
    }
    // the overlays the pack wants up on the starting program
    if let Some(on) = pack.manifest["start"]["program"]
        .as_str()
        .and_then(|p| pack.manifest["overlays_on"][p].as_array())
    {
        for id in on.iter().filter_map(Value::as_str) {
            if let Err(e) = press(s, "overlay_show", json!({"id": id})) {
                problems.push(format!("overlay_show: {e}"));
            }
        }
    }
    Ok(problems)
}

/// Add what is missing of the pack to a set-up that already holds some of it (the person chose the
/// samples where a sample they made their own was kept): every sample the engine lists is left as
/// it is. A picture source is not listed, so one still there refuses its second add, which is no
/// problem.
pub fn load_missing(s: &StudioState, pack: &Pack) -> Result<Vec<String>, String> {
    let st = state(s)?;
    let there: BTreeSet<String> = st["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|i| i["id"].as_str())
                .filter(|i| is_sample(i))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    Ok(load(s, pack, &there)?
        .into_iter()
        .filter(|p| !p.starts_with("source_add:"))
        .collect())
}

/// Take every sample out: cues, overlays, channels, clips, scenes, sources, layouts ("Remove the
/// samples").
pub fn clear(s: &StudioState) -> Result<(), String> {
    clear_where(s, &|id| is_sample(id))
}

/// Take out the samples `gone` says go (only ever sample ids), and nothing else. A kept sample
/// scene counts as the person's own to cut to.
pub fn clear_where(s: &StudioState, gone: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let gone = |id: &str| is_sample(id) && gone(id);
    let st = state(s)?;
    // Samples cannot be removed while on air: cut to a scene of the person's own first; with none,
    // one empty scene is made (never the colour placeholders again).
    let own = ids(&st, "scene")
        .into_iter()
        .find(|i| !gone(i) && !BUILTIN.contains(&i.as_str()));
    let own = match own {
        Some(o) => o,
        None => {
            press(
                s,
                "source_add",
                json!({"id": "scene-1", "name": "Scene 1", "scene": true,
                    "kind": {"type": "phone", "peer": "scene-1"}}),
            )?;
            "scene-1".to_string()
        }
    };
    for op in [
        format!("preview:{own}"),
        "cut".into(),
        format!("preview:{own}"),
    ] {
        let _ = press(s, &op, Value::Null);
    }
    let mut steps: Vec<(&str, Value)> = vec![];
    for id in ids(&st, "cue").into_iter().filter(|i| gone(i)) {
        steps.push(("cue_remove", json!({"id": id})));
    }
    for id in ids(&st, "overlay").into_iter().filter(|i| gone(i)) {
        steps.push(("overlay_delete", json!({"id": id})));
    }
    for id in ids(&st, "channel").into_iter().filter(|i| gone(i)) {
        steps.push(("channel_remove", json!({"id": id})));
    }
    for id in ids(&st, "media_item").into_iter().filter(|i| gone(i)) {
        steps.push(("media_remove", json!({"id": id})));
    }
    for l in items(&st, "layout") {
        // The loader names the layout it saves for a sample scene "Sample " and that scene's id. A
        // layout of the person's own, whatever it is called, is not one of those.
        let ours = l["name"]
            .as_str()
            .and_then(|n| n.strip_prefix("Sample "))
            .is_some_and(gone);
        if l["custom"] == true && ours {
            // a layout in use by a scene is released with the scene below
            if let Some(id) = l["id"].as_str() {
                steps.push(("layout_delete", json!({"id": id})));
            }
        }
    }
    let scenes = ids(&st, "scene");
    for id in scenes.iter().filter(|i| gone(i)) {
        steps.push(("source_remove", json!({"id": id})));
    }
    let mut failed = vec![];
    // layouts are deleted after the scenes that use them
    steps.sort_by_key(|(id, _)| (*id == "layout_delete") as u8);
    for (id, arg) in steps {
        if let Err(e) = press(s, id, arg) {
            // a layout one of the person's own scenes uses stays, and that is not a failure
            if id != "layout_delete" {
                failed.push(format!("{id}: {e}"));
            }
        }
    }
    // the picture-only sources the scenes were built from
    for id in [
        "demo-wide",
        "demo-host",
        "demo-guest",
        "demo-desk",
        "demo-title-card",
        "demo-slide",
    ]
    .into_iter()
    .filter(|i| gone(i))
    {
        let _ = press(s, "source_remove", json!({"id": id}));
    }
    // A clip's file is listed in the pool only once no clip plays it: with the sample clip and its
    // scene gone, the sample file shows there, and it goes too.
    for id in ids(&state(s)?, "media_item")
        .into_iter()
        .filter(|i| gone(i))
    {
        if let Err(e) = press(s, "media_remove", json!({"id": id})) {
            failed.push(format!("media_remove: {e}"));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack() -> Pack {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/demo-studio");
        Pack::load(&dir).expect("the pack in the repository loads")
    }

    #[test]
    fn the_pack_in_the_repository_plans_a_production_every_id_a_sample() {
        let p = pack();
        let steps = p.steps();
        // four cameras, the title card and the slide, three overlays, a clip, four channels,
        // seven scenes, seven cues
        let presses = |name: &str| {
            steps
                .iter()
                .filter(|s| matches!(s, Step::Press(i, _) if i == name))
                .count()
        };
        assert_eq!(presses("overlay_add"), 1);
        assert_eq!(presses("design_add"), 2);
        assert_eq!(presses("channel_add"), 4);
        assert_eq!(presses("cue_add"), 7);
        assert_eq!(presses("media_import"), 1);
        assert!(steps.iter().any(|s| matches!(s, Step::Layers { scene, tiles, .. } if scene == "demo-two-up" && tiles.len() == 2)));
        for s in &steps {
            if let Step::Press(_, a) = s {
                if let Some(id) = a["id"].as_str() {
                    assert!(is_sample(id), "{id} is not marked as a sample");
                }
            }
        }
        // every picture the plan pushes exists and decodes
        for pic in p.pictures() {
            assert!(
                picture(&pic.file).is_some(),
                "{} decodes",
                pic.file.display()
            );
        }
    }

    #[test]
    fn a_persons_own_scene_means_no_samples() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(!has_own_setup(
            &s(&["wide", "closeup", "standby", "demo-wide-s"]),
            &[]
        ));
        assert!(has_own_setup(&s(&["wide", "my-camera"]), &[]));
        assert!(has_own_setup(&[], &s(&["lobby-cam"])));
    }

    /// Scene 1 with the person's webcam in a layout slot (still one layer) is theirs: loading the
    /// samples leaves it.
    #[test]
    fn a_scene_1_with_a_layout_of_the_persons_stays_when_the_samples_load() {
        let s = StudioState::new(crate::HostConfig {
            starter_rig: false,
            ..crate::HostConfig::default()
        });
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        assert!(ids(&state(&s).unwrap(), "scene").contains(&"scene-1".to_string()));
        press(
            &s,
            "source_add",
            json!({"id": "webcam", "name": "Webcam", "scene": false, "kind": {"type": "phone", "peer": "webcam"}}),
        )
        .unwrap();
        press(
            &s,
            "layout_assign",
            json!({"scene": "scene-1", "slot": "s0", "source": "webcam"}),
        )
        .unwrap();
        load(&s, &pack(), &BTreeSet::new()).unwrap();
        let after = state(&s).unwrap();
        assert!(
            ids(&after, "scene").contains(&"scene-1".to_string()),
            "{:?}",
            ids(&after, "scene")
        );
        assert!(items(&after, "scene_layout")
            .iter()
            .any(|u| u["scene"] == "scene-1"));
    }

    #[test]
    fn loading_replaces_the_colour_starters_and_clearing_leaves_one_empty_scene() {
        let s = StudioState::default();
        let st = handle(&s, &json!({"op": "state"}));
        if st["state"]["preview"]["video"].is_null() {
            eprintln!("skipped: no graphics adapter on this machine");
            return;
        }
        let before = ids(&state(&s).unwrap(), "scene");
        assert!(
            !has_own_setup(&before, &[]),
            "a fresh engine has no set-up of its own"
        );
        let problems = load(&s, &pack(), &BTreeSet::new()).unwrap();
        // The one thing allowed to fail: reading the clip on a computer with no video decoder,
        // which the engine says by naming what to install.
        assert!(
            problems
                .iter()
                .all(|p| p.starts_with("media_import:") && p.contains("GStreamer")),
            "the engine takes every step: {problems:?}"
        );
        let after = state(&s).unwrap();
        let scenes = ids(&after, "scene");
        for want in [
            "demo-single",
            "demo-two-up",
            "demo-pip",
            "demo-screen",
            "demo-title",
        ] {
            assert!(
                scenes.contains(&want.to_string()),
                "{want} in {scenes:?} (problems: {problems:?})"
            );
        }
        assert_eq!(
            ids(&after, "overlay")
                .iter()
                .filter(|i| is_sample(i))
                .count(),
            3,
            "{problems:?}"
        );
        assert_eq!(
            ids(&after, "cue").iter().filter(|i| is_sample(i)).count(),
            7,
            "{problems:?}"
        );
        assert!(
            ids(&after, "channel").iter().any(|i| i == "demo-mic-host"),
            "{problems:?}"
        );
        for gone in ["wide", "closeup", "standby"] {
            assert!(
                !scenes.contains(&gone.to_string()),
                "{gone} is still in {scenes:?}"
            );
        }
        let channels = ids(&after, "channel");
        assert!(
            !channels.iter().any(|c| c == "mic1" || c == "mic2"),
            "{channels:?}"
        );
        let items = after["items"].as_array().unwrap();
        let cue = items.iter().find(|i| i["id"] == "demo-cue-4").unwrap();
        assert_eq!(cue["actions"][0]["scene"], "demo-two-up", "{cue}");
        let options = after["options"].as_array().unwrap();
        let gain = options
            .iter()
            .find(|o| o["id"] == "gain:demo-mic-host")
            .unwrap();
        assert_eq!(gain["value"].as_f64(), Some(-6.0));
        // the sample sound moves the meters (it has pauses: watch for a while)
        let moved = (0..40).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            state(&s).unwrap()["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| {
                    i["id"] == "demo-mic-host" && i["peak_db"].as_f64().unwrap_or(-100.0) > -50.0
                })
        });
        assert!(moved, "the host mic's meter never moved");
        assert!(loaded(&s));
        // the sample titles are real designs: editable, and deleting one takes it off the stage
        let overlay = |st: &Value, id: &str| {
            st["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "overlay" && i["id"] == id)
                .cloned()
        };
        let lt = overlay(&after, "demo-lower-third").expect("the sample lower third");
        assert_eq!(lt["overlay_kind"], "design", "{lt}");
        let edited = press(
            &s,
            "design_edit",
            json!({"id": "demo-lower-third", "fields": {"name": "Robin"}}),
        )
        .unwrap();
        assert_eq!(
            overlay(&edited, "demo-lower-third").unwrap()["fields"]["name"],
            "Robin"
        );
        let shown = press(&s, "design_show", json!({"id": "demo-lower-third"})).unwrap();
        assert_eq!(overlay(&shown, "demo-lower-third").unwrap()["on"], true);
        let gone = press(&s, "design_delete", json!({"id": "demo-lower-third"})).unwrap();
        assert!(
            overlay(&gone, "demo-lower-third").is_none(),
            "deleted from the list"
        );
        assert!(
            ids(&gone, "overlay")
                .iter()
                .all(|i| i != "demo-lower-third"),
            "and from the stage"
        );
        clear(&s).unwrap();
        let end = state(&s).unwrap();
        assert!(!loaded(&s));
        let left: Vec<String> = ids(&end, "scene")
            .into_iter()
            .filter(|i| !BUILTIN.contains(&i.as_str()))
            .collect();
        assert_eq!(left, ["scene-1"], "one empty scene, no colour placeholders");
        assert!(
            before.contains(&"wide".to_string()),
            "a fresh engine had them"
        );
        assert!(ids(&end, "overlay").iter().all(|i| !is_sample(i)));
        assert!(ids(&end, "cue").iter().all(|i| !is_sample(i)));
        assert!(ids(&end, "channel").iter().all(|i| !is_sample(i)));
    }
}
