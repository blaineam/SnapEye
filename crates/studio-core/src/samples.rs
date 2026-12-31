//! Which things in a saved set-up are the sample production's, and taking them out of a set-up
//! whose owner never asked for them.
//!
//! The sample production ("Open Desk", design/demo-studio) is put in by a shell with ordinary
//! presses, every id starting `demo-`. Builds before the samples were a choice loaded them by
//! themselves and the last session then carried them into every later launch; the same builds
//! started every new set-up on a rig of flat colour "cameras" and two microphones bound to nothing.
//! [`strip_unchosen`] and [`strip_untouched_starter`] clean a saved set-up of both, by id and by what
//! the item still is, never by its display name alone: a thing the person renamed, bound to a real
//! input, or built their own scene on, stays.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::layout::LayoutUse;
use crate::project::Project;
use crate::rundown::{CueAction, Rundown};
use crate::scene::{Layer, Scene, Source, SourceKind};

/// The prefix every sample id starts with. Not every id with it is a sample: a person's own clip
/// `demo-reel.mp4` or title "Demo night" gets one too (ids are made from file and typed names).
pub const PREFIX: &str = "demo-";

/// The engine's own holding scenes (never samples, never the person's).
const BUILTIN_SCENES: [&str; 2] = ["pause-card", "audio-only"];

/// The pack's clips (the engine names a clip's own scene "c-" and the clip's id).
const PACK_CLIPS: [&str; 1] = ["demo-clip"];

/// Whether an id is one the sample pack gives: one of its own ids, a cue `demo-cue-1` to
/// `demo-cue-7`, or a pack clip's own scene. Any other id is the person's, whatever it starts with.
pub fn is_sample(id: &str) -> bool {
    if let Some(clip) = id.strip_prefix("c-") {
        return PACK_CLIPS.contains(&clip);
    }
    pack_name(id).is_some()
}

/// The pack's own name for each of its ids (design/demo-studio/demo-studio.json; a test holds the
/// two together). An item that still carries this name has not been renamed.
const PACK_NAMES: [(&str, &str); 21] = [
    ("demo-wide", "Camera 1 (wide)"),
    ("demo-host", "Camera 2 (host)"),
    ("demo-guest", "Camera 3 (guest)"),
    ("demo-desk", "Camera 4 (desk)"),
    ("demo-lower-third", "Lower third"),
    ("demo-name-strap", "Name strap"),
    ("demo-logo-bug", "Logo bug"),
    ("demo-title-card", "Title card"),
    ("demo-slide", "Slide"),
    ("demo-clip", "Sample clip"),
    ("demo-mic-host", "Host mic"),
    ("demo-mic-guest", "Guest mic"),
    ("demo-music", "Music bed"),
    ("demo-clip-sound", "Clip sound"),
    ("demo-single", "Host"),
    ("demo-wide-s", "Wide"),
    ("demo-two-up", "Two-up"),
    ("demo-pip", "Picture in picture"),
    ("demo-screen", "Screen and camera"),
    ("demo-clip-s", "Clip"),
    ("demo-title", "Title card"),
];

/// The pack's cue names, in order (`demo-cue-1` is the first).
const PACK_CUES: [&str; 7] = [
    "Open",
    "Welcome",
    "Introduce",
    "Conversation",
    "Slides",
    "Clip",
    "Close",
];

/// The words the pack's two titles start with.
const PACK_FIELDS: [(&str, &[(&str, &str)]); 2] = [
    ("demo-lower-third", &[("name", "Alex"), ("role", "Host")]),
    ("demo-name-strap", &[("name", "Guest"), ("role", "Open Desk")]),
];

fn pack_name(id: &str) -> Option<&'static str> {
    if let Some(n) = id
        .strip_prefix("demo-cue-")
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| id == format!("demo-cue-{n}"))
    {
        return PACK_CUES.get(n.wrapping_sub(1)).copied();
    }
    PACK_NAMES.iter().find(|(i, _)| *i == id).map(|(_, n)| *n)
}

/// A sample the person gave a name of their own (only asked of ids [`is_sample`] knows).
fn renamed(id: &str, name: &str) -> bool {
    pack_name(id).is_some_and(|n| n != name)
}

/// What a clean-up did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stripped {
    /// Ids taken out (sources, scenes, overlays, cues, clips, channels, layouts).
    pub removed: Vec<String>,
    /// Sample ids left in place because the person changed or uses them.
    pub kept: Vec<String>,
}

impl Stripped {
    pub fn changed(&self) -> bool {
        !self.removed.is_empty()
    }
}

/// Whether a saved set-up holds anything of the sample production.
pub fn holds_samples(p: &Project, mixer: &[Value]) -> bool {
    p.sources.iter().any(|s| is_sample(&s.id))
        || p.scenes.iter().any(|s| is_sample(&s.id))
        || p.overlays.iter().any(|o| is_sample(&o.id))
        || p.rundown.cues.iter().any(|c| is_sample(&c.id))
        || p.media.iter().any(|m| is_sample(&m.id))
        || mixer
            .iter()
            .any(|c| c["id"].as_str().is_some_and(is_sample))
}

fn sample_layout_name(name: &str) -> bool {
    name.strip_prefix("Sample ").is_some_and(is_sample)
}

/// Drop what points at things that are gone, so the project is whole again.
fn mend(p: &mut Project) {
    let scenes: BTreeSet<String> = p.scenes.iter().map(|s| s.id.clone()).collect();
    let sources: BTreeSet<String> = p.sources.iter().map(|s| s.id.clone()).collect();
    let overlays: BTreeSet<String> = p.overlays.iter().map(|o| o.id.clone()).collect();
    let clips: BTreeSet<String> = p
        .sources
        .iter()
        .filter(|s| matches!(s.kind, SourceKind::Media { .. }))
        .map(|s| s.id.clone())
        .collect();
    p.scene_layouts.retain(|scene, _| scenes.contains(scene));
    for u in p.scene_layouts.values_mut() {
        u.slots.retain(|_, src| sources.contains(src));
    }
    let layouts: BTreeSet<String> = p.layouts.iter().map(|l| l.id.clone()).collect();
    let known_layout =
        |id: &str| layouts.contains(id) || crate::layout::presets::all().iter().any(|l| l.id == id);
    p.scene_layouts.retain(|_, u| known_layout(&u.layout));
    p.orientations.retain(|src, _| sources.contains(src));
    for f in p.output_formats.values_mut() {
        if matches!(&f.crop, crate::outformat::Crop::FollowSource { id } if !sources.contains(id)) {
            f.crop = crate::outformat::Crop::Center;
        }
    }
    if p.pause.scene.as_ref().is_some_and(|s| !scenes.contains(s)) {
        p.pause.scene = None;
    }
    let tidy = |r: &mut Rundown| {
        for cue in &mut r.cues {
            cue.actions.retain(|a| match a {
                CueAction::Scene { scene, .. } => scenes.contains(scene),
                CueAction::Layout { scene, layout, .. } => {
                    known_layout(layout) && scene.as_ref().is_none_or(|s| scenes.contains(s))
                }
                CueAction::Overlay { overlay, .. } => overlays.contains(overlay),
                CueAction::Media { clip, .. } => clips.contains(clip),
                CueAction::Music { source, .. } => sources.contains(source),
                _ => true,
            });
        }
    };
    tidy(&mut p.rundown);
    for r in p.rundowns.values_mut() {
        tidy(r);
    }
}

/// Sources a scene shows: its layers and the slots of its layout.
fn uses<'a>(scene: &'a Scene, layouts: Option<&'a LayoutUse>) -> impl Iterator<Item = &'a String> {
    scene
        .layers
        .iter()
        .map(|l| &l.source)
        .chain(layouts.into_iter().flat_map(|u| u.slots.values()))
}

/// Take the samples out of a saved set-up whose owner did not choose them. `mixer` is the saved
/// file's channel list (`{id, name, input, demo, ...}`).
///
/// A sample is left alone when the person made it theirs: a scene, picture, title, clip or cue they
/// renamed; a title whose words they changed; a channel they renamed or bound to a real input; and
/// any sample picture one of their own (or kept) scenes shows. Everything else with a sample id
/// goes, with the layouts the loader made for the sample scenes.
pub fn strip_unchosen(p: &mut Project, mixer: &mut Vec<Value>) -> Stripped {
    let mut out = Stripped::default();
    // channels
    mixer.retain(|c| {
        let id = c["id"].as_str().unwrap_or_default();
        if !is_sample(id) {
            return true;
        }
        let real_input = c["demo"].is_null() && c["input"].is_object();
        if real_input || renamed(id, c["name"].as_str().unwrap_or_default()) {
            out.kept.push(id.to_string());
            return true;
        }
        out.removed.push(id.to_string());
        false
    });
    // titles and other overlays
    p.overlays.retain(|o| {
        if !is_sample(&o.id) {
            return true;
        }
        let words = PACK_FIELDS
            .iter()
            .find(|(i, _)| *i == o.id)
            .is_some_and(|(_, f)| {
                f.iter()
                    .any(|(k, v)| o.fields.get(*k).is_some_and(|have| have != v))
            });
        if words || renamed(&o.id, &o.name) {
            out.kept.push(o.id.clone());
            return true;
        }
        out.removed.push(o.id.clone());
        false
    });
    // cues (those kept lose the steps that pointed at what goes, in `mend`)
    let cue_gone = |id: &str, name: &str| is_sample(id) && !renamed(id, name);
    for c in p.rundown.cues.iter().filter(|c| is_sample(&c.id)) {
        if cue_gone(&c.id, &c.name) {
            out.removed.push(c.id.clone());
        } else {
            out.kept.push(c.id.clone());
        }
    }
    p.rundown.cues.retain(|c| !cue_gone(&c.id, &c.name));
    for r in p.rundowns.values_mut() {
        r.cues.retain(|c| !cue_gone(&c.id, &c.name));
    }
    // clips: a renamed one stays, with its source and its own scene
    let kept_clips: BTreeSet<String> = p
        .media
        .iter()
        .filter(|m| is_sample(&m.id) && renamed(&m.id, &m.name))
        .map(|m| m.id.clone())
        .collect();
    p.media.retain(|m| {
        if !is_sample(&m.id) {
            return true;
        }
        if kept_clips.contains(&m.id) {
            out.kept.push(m.id.clone());
            return true;
        }
        out.removed.push(m.id.clone());
        false
    });
    // scenes
    let scene_stays = |s: &Scene| {
        !is_sample(&s.id)
            || renamed(&s.id, &s.name)
            || s.id
                .strip_prefix("c-")
                .is_some_and(|clip| kept_clips.contains(clip))
    };
    let mut gone_scenes = BTreeSet::new();
    for s in p.scenes.iter().filter(|s| is_sample(&s.id)) {
        if scene_stays(s) {
            out.kept.push(s.id.clone());
        } else {
            gone_scenes.insert(s.id.clone());
        }
    }
    p.scenes.retain(|s| !gone_scenes.contains(&s.id));
    // a removed stage takes its own titles with it
    p.overlays
        .retain(|o| o.scene.as_ref().is_none_or(|s| !gone_scenes.contains(s)));
    // sources: what a remaining scene shows stays, and so does a renamed one
    let shown: BTreeSet<String> = p
        .scenes
        .iter()
        .flat_map(|s| uses(s, p.scene_layouts.get(&s.id)))
        .cloned()
        .collect();
    let scene_ids: BTreeSet<String> = p.scenes.iter().map(|s| s.id.clone()).collect();
    p.sources.retain(|s| {
        if !is_sample(&s.id) {
            return true;
        }
        // a sample scene's own source carries the scene's name and goes with it
        let own_scene_gone = gone_scenes.contains(&s.id);
        let stays = shown.contains(&s.id)
            || kept_clips.contains(&s.id)
            || (!own_scene_gone && !scene_ids.contains(&s.id) && renamed(&s.id, &s.name));
        if stays {
            if !scene_ids.contains(&s.id) {
                out.kept.push(s.id.clone());
            }
            return true;
        }
        if !own_scene_gone {
            out.removed.push(s.id.clone());
        }
        false
    });
    out.removed.extend(gone_scenes);
    // the layouts the loader saved for the sample scenes, unless a remaining scene uses one
    let left: BTreeSet<String> = p.scenes.iter().map(|s| s.id.clone()).collect();
    p.scene_layouts.retain(|scene, _| left.contains(scene));
    let in_use: BTreeSet<String> = p.scene_layouts.values().map(|u| u.layout.clone()).collect();
    p.layouts.retain(|l| {
        let ours = sample_layout_name(&l.name) && !in_use.contains(&l.id);
        if ours {
            out.removed.push(l.id.clone());
        }
        !ours
    });
    mend(p);
    out.kept.sort();
    out.kept.dedup();
    out
}

/// The colour rig older builds started every set-up on, as they made it.
const STARTER_SOURCES: [(&str, &str, [u8; 4]); 3] = [
    ("cam1", "Camera 1", [59, 111, 214, 255]),
    ("cam2", "Camera 2", [43, 154, 138, 255]),
    ("standby", "Standby card", [74, 85, 104, 255]),
];
const STARTER_SCENES: [(&str, &str, &str); 3] = [
    ("wide", "Wide", "cam2"),
    ("closeup", "Close-up", "cam1"),
    ("standby", "Please stand by", "standby"),
];
const STARTER_CUES: [(&str, &str); 3] = [
    ("welcome", "Welcome"),
    ("message", "Message"),
    ("close", "Closing"),
];
const STARTER_CHANNELS: [(&str, &str); 2] = [("mic1", "Host mic"), ("mic2", "Room mic")];

/// Take out what is left of the colour rig older builds started with, where the person never
/// touched it: a flat colour "camera" still under its first name that only its own first scene
/// shows, that scene still one full picture of it, a cue that still only switches to such a scene,
/// and a microphone channel still under its first name, bound to no input, at unity gain, centred
/// and not muted.
pub fn strip_untouched_starter(p: &mut Project, mixer: &mut Vec<Value>) -> Stripped {
    let mut out = Stripped::default();
    mixer.retain(|c| {
        let untouched = STARTER_CHANNELS
            .iter()
            .any(|(id, name)| c["id"] == *id && c["name"] == *name)
            && c["input"].is_null()
            && c["demo"].is_null()
            // a fader, pan or mute the person set is theirs
            && c["gain"].as_f64().unwrap_or(0.0) == 0.0
            && c["pan"].as_f64().unwrap_or(0.0) == 0.0
            && !c["mute"].as_bool().unwrap_or(false);
        if untouched {
            out.removed
                .push(c["id"].as_str().unwrap_or_default().to_string());
        }
        !untouched
    });
    let first_source = |s: &Source| {
        STARTER_SOURCES.iter().any(|(id, name, rgba)| {
            s.id == *id && s.name == *name && s.kind == SourceKind::Color { rgba: *rgba }
        })
    };
    let first_scene = |s: &Scene| {
        STARTER_SCENES.iter().any(|(id, name, src)| {
            s.id == *id && s.name == *name && s.layers == vec![Layer::full(src)]
        })
    };
    let scenes: BTreeSet<String> = p
        .scenes
        .iter()
        .filter(|s| first_scene(s))
        .filter(|s| {
            p.sources
                .iter()
                .any(|x| x.id == s.layers[0].source && first_source(x))
        })
        .map(|s| s.id.clone())
        .collect();
    let shown_elsewhere: BTreeSet<String> = p
        .scenes
        .iter()
        .filter(|s| !scenes.contains(&s.id))
        .flat_map(|s| uses(s, p.scene_layouts.get(&s.id)))
        .cloned()
        .collect();
    let sources: BTreeSet<String> = p
        .sources
        .iter()
        .filter(|s| first_source(s) && !shown_elsewhere.contains(&s.id))
        .map(|s| s.id.clone())
        .collect();
    // a scene goes only with its source (a source another scene shows keeps its scene too)
    let scenes: BTreeSet<String> = p
        .scenes
        .iter()
        .filter(|s| scenes.contains(&s.id) && sources.contains(&s.layers[0].source))
        .map(|s| s.id.clone())
        .collect();
    let sources: BTreeSet<String> = sources
        .into_iter()
        .filter(|src| {
            !p.scenes
                .iter()
                .any(|s| !scenes.contains(&s.id) && s.layers.iter().any(|l| &l.source == src))
        })
        .collect();
    let dead_cue = |c: &crate::rundown::Cue| {
        STARTER_CUES
            .iter()
            .any(|(id, name)| c.id == *id && c.name == *name)
            && !c.actions.is_empty()
            && c.actions
                .iter()
                .all(|a| matches!(a, CueAction::Scene { scene, .. } if scenes.contains(scene)))
    };
    for c in p.rundown.cues.iter().filter(|c| dead_cue(c)) {
        out.removed.push(c.id.clone());
    }
    p.rundown.cues.retain(|c| !dead_cue(c));
    p.scenes.retain(|s| !scenes.contains(&s.id));
    p.overlays
        .retain(|o| o.scene.as_ref().is_none_or(|s| !scenes.contains(s)));
    p.sources.retain(|s| !sources.contains(&s.id));
    out.removed.extend(sources);
    out.removed.extend(scenes);
    mend(p);
    out
}

/// A set-up needs one scene the person can see: where the clean-up left none, an empty "Scene 1"
/// (the same one a blank studio starts with).
pub fn ensure_a_scene(p: &mut Project) {
    let visible =
        |s: &Scene| !BUILTIN_SCENES.contains(&s.id.as_str()) && !s.id.starts_with("builtin");
    if p.scenes.iter().any(visible) {
        return;
    }
    let mut id = "scene-1".to_string();
    let mut n = 2;
    while p.sources.iter().any(|s| s.id == id) {
        id = format!("scene-{n}");
        n += 1;
    }
    p.sources.push(Source {
        id: id.clone(),
        name: "Scene 1".into(),
        kind: SourceKind::Phone { peer: id.clone() },
    });
    p.scenes.insert(
        0,
        Scene {
            id: id.clone(),
            name: "Scene 1".into(),
            layers: vec![Layer::full(&id)],
        },
    );
}

/// A saved file (`{format, name, project, mixer, samples?}`) made ready to open: the samples go
/// unless the file says they were chosen (`"samples": "chosen"`, written by [`mark_chosen`]), and so
/// does the untouched colour rig unless this host starts on it (`keep_rig`). Where that leaves no
/// scene to stand on, an empty one is added. An unreadable project is left as it is.
pub fn clean_saved(file: &mut Value, keep_rig: bool) -> Stripped {
    let Ok(mut p) = Project::from_json(&file["project"].to_string()) else {
        return Stripped::default();
    };
    let mut mixer = file["mixer"].as_array().cloned().unwrap_or_default();
    let mut out = Stripped::default();
    if file["samples"] != "chosen" {
        out = strip_unchosen(&mut p, &mut mixer);
    }
    if !keep_rig {
        let rig = strip_untouched_starter(&mut p, &mut mixer);
        out.removed.extend(rig.removed);
    }
    if !out.changed() {
        return out;
    }
    ensure_a_scene(&mut p);
    if let Ok(v) = serde_json::to_value(&p) {
        file["project"] = v;
        file["mixer"] = Value::Array(mixer);
    }
    out
}

/// Write on a file being saved that its samples were asked for (only when it holds any).
pub fn mark_chosen(file: &mut Value) {
    let holds = Project::from_json(&file["project"].to_string())
        .is_ok_and(|p| holds_samples(&p, file["mixer"].as_array().map_or(&[][..], Vec::as_slice)));
    if holds {
        file["samples"] = Value::String("chosen".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rundown::Cue;
    use serde_json::json;

    fn phone(id: &str, name: &str) -> Source {
        Source {
            id: id.into(),
            name: name.into(),
            kind: SourceKind::Phone { peer: id.into() },
        }
    }
    fn scene(id: &str, name: &str, sources: &[&str]) -> Scene {
        Scene {
            id: id.into(),
            name: name.into(),
            layers: sources.iter().map(|s| Layer::full(s)).collect(),
        }
    }
    fn cue(id: &str, name: &str, scene: &str) -> Cue {
        Cue {
            id: id.into(),
            name: name.into(),
            actions: vec![CueAction::Scene {
                scene: scene.into(),
                transition: None,
            }],
            timer_us: None,
        }
    }

    /// A set-up as a build that loaded the samples by itself left it, with a person's own things
    /// beside them.
    fn leaked() -> (Project, Vec<Value>) {
        let mut p = Project::new("My show");
        p.add_builtin_scenes();
        for (id, name) in PACK_NAMES.iter().take(4) {
            p.sources.push(phone(id, name));
        }
        p.sources.push(phone("demo-title-card", "Title card"));
        p.sources.push(phone("demo-slide", "Slide"));
        for (id, name) in [
            ("demo-single", "Host"),
            ("demo-wide-s", "Wide"),
            ("demo-two-up", "Two-up"),
            ("demo-pip", "Picture in picture"),
        ] {
            p.sources.push(phone(id, name));
            p.scenes.push(scene(id, name, &[id]));
        }
        // the loader's layout for the two-up, and the scene using it
        let layout: crate::layout::Layout = serde_json::from_value(json!({
            "id": "custom-1", "name": "Sample demo-two-up",
            "tiles": crate::layout::presets::all()[0].tiles,
        }))
        .unwrap();
        let slot = layout.tiles[0].slot.clone();
        p.layouts.push(layout);
        p.scene_layouts.insert(
            "demo-two-up".into(),
            LayoutUse {
                layout: "custom-1".into(),
                slots: [(slot, "demo-host".to_string())].into_iter().collect(),
            },
        );
        for (i, name) in PACK_CUES.iter().enumerate() {
            p.rundown
                .cues
                .push(cue(&format!("demo-cue-{}", i + 1), name, "demo-single"));
        }
        // the person's own: four cameras with a scene each, a cue, and a title
        for n in 1..=4 {
            let id = format!("phone-cam-{n}");
            p.sources.push(Source {
                id: id.clone(),
                name: format!("Back camera {n}"),
                kind: SourceKind::Camera {
                    device: format!("device-{n}"),
                },
            });
            p.scenes
                .push(scene(&id, &format!("Back camera {n}"), &[&id]));
        }
        p.rundown.cues.push(Cue {
            id: "my-cue".into(),
            name: "Start".into(),
            actions: vec![
                CueAction::Scene {
                    scene: "phone-cam-1".into(),
                    transition: None,
                },
                CueAction::Scene {
                    scene: "demo-single".into(),
                    transition: None,
                },
            ],
            timer_us: None,
        });
        let mixer = vec![
            json!({"id": "demo-mic-host", "name": "Host mic", "input": null, "demo": "voice", "gain": -6.0, "pan": -15.0, "mute": false}),
            // the fader was moved: still a sample
            json!({"id": "demo-mic-guest", "name": "Guest mic", "input": null, "demo": "voice", "gain": 12.0, "pan": 15.0, "mute": false}),
            json!({"id": "demo-music", "name": "Music bed", "input": null, "demo": "music", "gain": -20.0, "pan": 0.0, "mute": false}),
            json!({"id": "demo-clip-sound", "name": "Clip sound", "input": null, "demo": null, "gain": -12.0, "pan": 0.0, "mute": false}),
            // the person's own channel, which happens to be called what a sample is called
            json!({"id": "host-mic", "name": "Host mic", "input": {"device": "builtin", "channels": [1]}, "demo": null, "gain": -3.0, "pan": 0.0, "mute": false}),
        ];
        (p, mixer)
    }

    fn ids<T>(list: &[T], id: impl Fn(&T) -> &str) -> Vec<String> {
        list.iter().map(|x| id(x).to_string()).collect()
    }

    #[test]
    fn the_pack_in_the_repository_still_has_the_names_this_file_knows() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../design/demo-studio/demo-studio.json");
        let pack: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut seen = 0;
        for key in ["cameras", "graphics", "media", "mixer", "scenes"] {
            for item in pack[key].as_array().unwrap() {
                let id = item["id"].as_str().unwrap();
                assert_eq!(
                    pack_name(id),
                    item["name"].as_str(),
                    "{id} in the pack and in PACK_NAMES"
                );
                seen += 1;
            }
        }
        assert_eq!(
            seen,
            PACK_NAMES.len(),
            "PACK_NAMES has nothing the pack lost"
        );
        let cues: Vec<&str> = pack["rundown"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(cues, PACK_CUES);
        let clips: Vec<&str> = pack["media"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap())
            .collect();
        assert_eq!(clips, PACK_CLIPS);
        for (id, fields) in PACK_FIELDS {
            let g = pack["graphics"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["id"] == id)
                .unwrap();
            for (k, v) in fields {
                assert_eq!(g["fields"][k], *v, "{id} {k}");
            }
        }
    }

    #[test]
    fn samples_nobody_chose_go_and_everything_of_the_persons_stays() {
        let (mut p, mut mixer) = leaked();
        assert!(holds_samples(&p, &mixer));
        let before = p.clone();
        let done = strip_unchosen(&mut p, &mut mixer);
        assert!(done.changed());
        assert!(done.kept.is_empty(), "{:?}", done.kept);
        assert!(
            !holds_samples(&p, &mixer),
            "{:?}",
            ids(&p.sources, |s| &s.id)
        );
        assert_eq!(p.problems(), Vec::<String>::new());
        // the person's cameras, their scenes, their cue (without the step to a sample) and channel
        for n in 1..=4 {
            let id = format!("phone-cam-{n}");
            assert!(p.sources.iter().any(|s| s.id == id), "{id}");
            assert_eq!(p.scene(&id), before.scene(&id), "{id} is exactly as it was");
        }
        assert_eq!(ids(&p.rundown.cues, |c| &c.id), ["my-cue"]);
        assert_eq!(p.rundown.cues[0].actions.len(), 1);
        assert_eq!(mixer.len(), 1);
        assert_eq!(mixer[0]["id"], "host-mic");
        assert_eq!(mixer[0]["name"], "Host mic");
        assert_eq!(mixer[0]["gain"], -3.0);
        assert!(
            p.layouts.is_empty(),
            "the loader's layout went with its scene"
        );
        assert!(p.scene_layouts.is_empty());
        // the engine's own holding scenes are not samples
        assert!(p.scene("pause-card").is_some() && p.scene("audio-only").is_some());
        // a second pass finds nothing
        assert!(!strip_unchosen(&mut p, &mut mixer).changed());
    }

    #[test]
    fn a_sample_the_person_made_their_own_is_kept() {
        let (mut p, mut mixer) = leaked();
        // renamed scene, a channel bound to a real microphone, a renamed channel, a renamed cue,
        // and an own scene that shows a sample picture
        p.scenes
            .iter_mut()
            .find(|s| s.id == "demo-wide-s")
            .unwrap()
            .name = "Whole room".into();
        mixer[0]["demo"] = Value::Null;
        mixer[0]["input"] = json!({"device": "usb", "channels": [1]});
        mixer[2]["name"] = json!("Walk-in music");
        p.rundown.cues[1].name = "Hello".into();
        p.scenes
            .push(scene("mine", "Mine", &["phone-cam-1", "demo-guest"]));
        let title = |id: &str, name: &str, words: [(&str, &str); 3]| {
            let mut o = crate::overlay::Overlay::from_preset("banner-top", id, name).unwrap();
            o.fields = words
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            o
        };
        // the person typed their own name into one title; the other only has a field more
        p.overlays.push(title(
            "demo-lower-third",
            "Lower third",
            [("name", "Robin"), ("role", "Host"), ("text", "")],
        ));
        p.overlays.push(title(
            "demo-name-strap",
            "Name strap",
            [("name", "Guest"), ("role", "Open Desk"), ("text", "x")],
        ));
        let done = strip_unchosen(&mut p, &mut mixer);
        assert_eq!(p.problems(), Vec::<String>::new());
        assert!(p.scene("demo-wide-s").is_some(), "the renamed scene");
        assert!(p.sources.iter().any(|s| s.id == "demo-wide-s"));
        assert!(
            p.sources.iter().any(|s| s.id == "demo-guest"),
            "shown by 'mine'"
        );
        assert!(p.scene("demo-single").is_none());
        assert!(!p.sources.iter().any(|s| s.id == "demo-host"));
        let left: Vec<&str> = mixer.iter().filter_map(|c| c["id"].as_str()).collect();
        assert_eq!(left, ["demo-mic-host", "demo-music", "host-mic"]);
        assert_eq!(
            ids(&p.rundown.cues, |c| &c.id),
            ["demo-cue-2", "my-cue"],
            "the renamed cue stays"
        );
        assert!(
            p.rundown.cues[0].actions.is_empty(),
            "without its step to a scene that went"
        );
        assert_eq!(ids(&p.overlays, |o| &o.id), ["demo-lower-third"]);
        for id in [
            "demo-wide-s",
            "demo-mic-host",
            "demo-music",
            "demo-cue-2",
            "demo-guest",
            "demo-lower-third",
        ] {
            assert!(done.kept.iter().any(|k| k == id), "{id} in {:?}", done.kept);
        }
    }

    /// Ids are made from what the person typed or the file they imported, so their own things can
    /// start with `demo-` too. Only the ids the pack gives are samples.
    #[test]
    fn a_persons_own_demo_named_things_are_never_samples() {
        let (mut p, mut mixer) = leaked();
        // their clip demo-reel.mp4, its own scene, and a cue that plays it
        p.media.push(
            serde_json::from_value(json!({"id": "demo-reel", "name": "demo-reel",
                "path": "/Movies/demo-reel.mp4", "duration_us": 5_000_000}))
            .unwrap(),
        );
        p.sources.push(Source {
            id: "demo-reel".into(),
            name: "demo-reel".into(),
            kind: serde_json::from_value(json!({"type": "media", "path": "/Movies/demo-reel.mp4"}))
                .unwrap(),
        });
        p.scenes
            .push(scene("c-demo-reel", "demo-reel", &["demo-reel"]));
        p.rundown.cues.push(Cue {
            id: "demo-day".into(),
            name: "Demo day".into(),
            actions: vec![
                CueAction::Scene {
                    scene: "c-demo-reel".into(),
                    transition: None,
                },
                CueAction::Media {
                    clip: "demo-reel".into(),
                    command: crate::media::MediaCommand::Play,
                },
            ],
            timer_us: None,
        });
        // their title "Demo night" and a channel they called "Demo mic" (bound to nothing yet)
        p.overlays.push(
            crate::overlay::Overlay::from_preset("banner-top", "demo-night", "Demo night").unwrap(),
        );
        mixer.push(
            json!({"id": "demo-mic", "name": "Demo mic", "input": null, "demo": null, "gain": 0.0}),
        );
        assert!(!is_sample("demo-reel") && !is_sample("c-demo-reel") && !is_sample("demo-night"));
        assert!(!is_sample("demo-mic") && !is_sample("demo-cue-8") && !is_sample("demo-cue-01"));
        assert!(is_sample("demo-cue-7") && is_sample("c-demo-clip") && is_sample("demo-mic-host"));
        let done = strip_unchosen(&mut p, &mut mixer);
        assert_eq!(p.problems(), Vec::<String>::new());
        for id in [
            "demo-reel",
            "c-demo-reel",
            "demo-night",
            "demo-mic",
            "demo-day",
        ] {
            assert!(!done.removed.iter().any(|r| r == id), "{id} removed");
        }
        assert!(p.media.iter().any(|m| m.id == "demo-reel"));
        assert!(p.sources.iter().any(|s| s.id == "demo-reel"));
        assert!(p.scene("c-demo-reel").is_some());
        assert!(p.overlays.iter().any(|o| o.id == "demo-night"));
        assert!(mixer.iter().any(|c| c["id"] == "demo-mic"));
        let cue = p.rundown.cues.iter().find(|c| c.id == "demo-day").unwrap();
        assert_eq!(cue.actions.len(), 2, "its steps to their own clip stay");
        // the samples still went
        assert!(p.scene("demo-single").is_none());
        assert!(!mixer.iter().any(|c| c["id"] == "demo-mic-host"));
        // and a set-up that holds only the person's demo-named things holds no samples
        let mut mine = Project::new("Mine");
        mine.media = p.media.clone();
        mine.overlays = p.overlays.clone();
        assert!(!holds_samples(
            &mine,
            &[json!({"id": "demo-mic", "name": "Demo mic"})]
        ));
    }

    #[test]
    fn the_untouched_colour_rig_goes_and_a_touched_part_of_it_stays() {
        let mut p = Project::new("My show");
        p.add_builtin_scenes();
        for (id, name, rgba) in STARTER_SOURCES {
            p.sources.push(Source {
                id: id.into(),
                name: name.into(),
                kind: SourceKind::Color { rgba },
            });
        }
        for (id, name, src) in STARTER_SCENES {
            p.scenes.push(scene(id, name, &[src]));
        }
        for ((id, name), sc) in STARTER_CUES.iter().zip(["wide", "closeup", "wide"]) {
            p.rundown.cues.push(cue(id, name, sc));
        }
        let rig = || {
            vec![
                json!({"id": "mic1", "name": "Host mic", "input": null, "demo": null, "gain": 0.0}),
                json!({"id": "mic2", "name": "Room mic", "input": null, "demo": null, "gain": 0.0}),
            ]
        };
        // untouched: all of it goes, and one empty scene is there to start in
        let (mut a, mut ma) = (p.clone(), rig());
        let done = strip_untouched_starter(&mut a, &mut ma);
        assert!(done.changed());
        ensure_a_scene(&mut a);
        assert_eq!(a.problems(), Vec::<String>::new());
        assert!(ma.is_empty());
        assert!(a.rundown.cues.is_empty());
        let visible: Vec<&str> = a
            .scenes
            .iter()
            .map(|s| s.id.as_str())
            .filter(|i| !BUILTIN_SCENES.contains(i))
            .collect();
        assert_eq!(visible, ["scene-1"]);
        // touched: a renamed scene keeps its colour source, a bound microphone stays, a cue with a
        // step of the person's own stays, a channel they named "Host mic" themselves stays
        let (mut b, mut mb) = (p.clone(), rig());
        b.scenes
            .iter_mut()
            .find(|s| s.id == "closeup")
            .unwrap()
            .name = "Desk".into();
        mb[0]["input"] = json!({"device": "builtin", "channels": [1]});
        mb.push(json!({"id": "host-mic", "name": "Host mic", "input": null, "demo": null}));
        // a fader, pan or mute the person changed keeps a channel too
        let mut touched = rig();
        touched[0]["gain"] = json!(-3.0);
        touched[1]["mute"] = json!(true);
        let mut t = p.clone();
        strip_untouched_starter(&mut t, &mut touched);
        assert_eq!(touched.len(), 2);
        let mut panned = rig();
        panned[0]["pan"] = json!(20.0);
        strip_untouched_starter(&mut t, &mut panned);
        assert_eq!(panned.len(), 1);
        b.rundown.cues[1].actions.push(CueAction::Standby);
        strip_untouched_starter(&mut b, &mut mb);
        assert_eq!(b.problems(), Vec::<String>::new());
        assert!(b.scene("closeup").is_some() && b.sources.iter().any(|s| s.id == "cam1"));
        assert!(b.scene("wide").is_none() && !b.sources.iter().any(|s| s.id == "cam2"));
        assert_eq!(ids(&b.rundown.cues, |c| &c.id), ["message"]);
        let left: Vec<&str> = mb.iter().filter_map(|c| c["id"].as_str()).collect();
        assert_eq!(left, ["mic1", "host-mic"]);
        // a set-up that still has a scene gets no extra one
        let scenes = b.scenes.len();
        ensure_a_scene(&mut b);
        assert_eq!(b.scenes.len(), scenes);
    }

    /// The file the host writes (see `studio-host`'s projects: `file()` and `snapshot()`).
    fn saved_file(p: &Project, mixer: &[Value]) -> Value {
        json!({"format": "snapeye-studio-project", "version": 1, "name": "Last session",
            "saved_at": 1_797_000_000u64,
            "project": serde_json::from_str::<Value>(&p.to_json()).unwrap(), "mixer": mixer})
    }

    #[test]
    fn a_saved_session_is_cleaned_once_unless_its_samples_were_chosen() {
        let (p, mixer) = leaked();
        // as an older build left it: no word about the samples
        let mut old = saved_file(&p, &mixer);
        let done = clean_saved(&mut old, false);
        assert!(done.changed());
        let after = Project::from_json(&old["project"].to_string()).unwrap();
        assert_eq!(after.problems(), Vec::<String>::new());
        let left = old["mixer"].as_array().unwrap().clone();
        assert!(!holds_samples(&after, &left));
        assert_eq!(left.len(), 1);
        assert_eq!(left[0]["id"], "host-mic");
        assert!(after.scene("phone-cam-3").is_some());
        assert_eq!(
            old["name"], "Last session",
            "the rest of the file is as it was"
        );
        assert!(!clean_saved(&mut old, false).changed(), "once");
        // saved after the person chose the samples: every one of them is still there
        let mut chosen = saved_file(&p, &mixer);
        mark_chosen(&mut chosen);
        assert_eq!(chosen["samples"], "chosen");
        let untouched = chosen.clone();
        assert!(!clean_saved(&mut chosen, false).changed());
        assert_eq!(chosen, untouched);
        // a file with no samples is never marked
        let mut plain = saved_file(&after, &left);
        mark_chosen(&mut plain);
        assert!(plain["samples"].is_null());
        // nothing of the person's at all: one empty scene to start in
        let mut only = Project::new("My show");
        only.add_builtin_scenes();
        only.sources.push(phone("demo-single", "Host"));
        only.scenes
            .push(scene("demo-single", "Host", &["demo-single"]));
        let mut f = saved_file(&only, &[]);
        assert!(clean_saved(&mut f, false).changed());
        let end = Project::from_json(&f["project"].to_string()).unwrap();
        assert!(end.scene("scene-1").is_some() && end.scene("demo-single").is_none());
        assert_eq!(end.problems(), Vec::<String>::new());
        // a host that starts on the colour rig keeps it
        let mut rig = Project::new("My show");
        for (id, name, rgba) in STARTER_SOURCES {
            rig.sources.push(Source {
                id: id.into(),
                name: name.into(),
                kind: SourceKind::Color { rgba },
            });
        }
        for (id, name, src) in STARTER_SCENES {
            rig.scenes.push(scene(id, name, &[src]));
        }
        let mut kept = saved_file(&rig, &[]);
        assert!(!clean_saved(&mut kept, true).changed());
        assert!(clean_saved(&mut kept, false).changed());
    }
}
