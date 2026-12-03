//! `design/STUDIO-PROTOCOL.md` is a promise to the clients. Every control and option id it lists
//! must be understood by the parts that are supposed to handle it, so the document cannot drift.

mod common;

use std::collections::BTreeSet;

use serde_json::json;
use studio_audio::mixer::{Bus, Channel, Mixer};
use studio_auto::{AutoStudio, Grammar};
use studio_camera::surface::CameraRig;
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::ui::{PressError, Surface};
use studio_io::surface::CompositeSurface;

/// Words in the document's control-id section that are values or argument names, not ids.
const NOT_IDS: &[&str] = &[
    "fade",
    "dip",
    "slide",
    "wipe",
    "cut",
    "arg",
    "linear",
    "ease_in_out",
    "ease_out",
    "camera",
    "dir",
    "extensions",
    "id",
    "match",
    "content",
    "layouts",
    "scene_layouts",
    "layout_events",
    "marker",
    "active",
    "name",
    "progress",
    "motion",
    "scene",
    "layout",
];

fn documented_ids() -> BTreeSet<String> {
    let doc = include_str!("../../../design/STUDIO-PROTOCOL.md");
    let section = doc
        .split("## Control ids")
        .nth(1)
        .and_then(|s| s.split("\n## ").next())
        .expect("the document has a Control ids section");
    let mut out = BTreeSet::new();
    for tok in section.split('`').skip(1).step_by(2) {
        if tok.contains("::") {
            continue; // a Rust path, not an id
        }
        let base = tok.split(':').next().unwrap_or(tok);
        let ok = !base.is_empty() && base.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        if ok && (!NOT_IDS.contains(&tok) || tok == "cut") {
            out.insert(tok.to_string());
        }
    }
    out
}

fn real_ids(doc_id: &str) -> String {
    match doc_id.split_once(':') {
        Some((verb, "<scene>")) => format!("{verb}:cam1"),
        Some((verb, "<channel>")) => format!("{verb}:mic1"),
        Some((verb, "<bus>")) => format!("{verb}:program"),
        Some((verb, "<template>")) => format!("{verb}:lower-third"),
        Some((verb, "<id>")) => format!("{verb}:wide"),
        _ => doc_id.to_string(),
    }
}

#[test]
fn every_documented_id_is_understood_by_the_merged_surface() {
    let ids = documented_ids();
    assert!(ids.len() > 15, "the parser found too little: {ids:?}");
    let mixer = Mixer::new(
        48_000,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
    );
    let mut s = CompositeSurface::new()
        .with(AutoStudio::new(
            Studio::new(common::project()),
            common::director(),
            Grammar::default(),
            secs(8),
        ))
        .with(mixer)
        .with(CameraRig::new());
    let mut unknown = vec![];
    for doc_id in &ids {
        let id = real_ids(doc_id);
        // A control, or failing that an option (give it a value of every type it might want).
        let pressed = s.press(0, &id, None);
        let known = !matches!(pressed, Err(PressError::Unknown(_)))
            || [json!(10), json!("fade")]
                .iter()
                .any(|v| !matches!(s.set_option(0, &id, v), Err(PressError::Unknown(_))));
        if !known {
            unknown.push(doc_id.clone());
        }
    }
    assert!(
        unknown.is_empty(),
        "documented but not understood: {unknown:?}"
    );
}

#[test]
fn the_merged_state_has_the_documented_shape() {
    let mixer = Mixer::new(
        48_000,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
    );
    let s = CompositeSurface::new()
        .with(AutoStudio::new(
            Studio::new(common::project()),
            common::director(),
            Grammar::default(),
            secs(8),
        ))
        .with(mixer);
    let v = serde_json::to_value(s.state()).unwrap();
    for key in [
        "title", "status", "live", "controls", "options", "items", "preview",
    ] {
        assert!(v.get(key).is_some(), "state is missing '{key}'");
    }
    let kinds: BTreeSet<&str> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["kind"].as_str())
        .collect();
    for k in ["scene", "channel", "bus"] {
        assert!(kinds.contains(k), "no '{k}' items: {kinds:?}");
    }
    let ids: BTreeSet<&str> = v["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["id"].as_str())
        .collect();
    assert_eq!(
        ids.len(),
        v["controls"].as_array().unwrap().len(),
        "control ids must be unique across the merged parts"
    );
}

#[test]
fn every_control_and_option_the_parts_offer_is_documented() {
    let doc: BTreeSet<String> = documented_ids()
        .into_iter()
        .map(|d| d.split(':').next().unwrap().to_string())
        .collect();
    let mixer = Mixer::new(
        48_000,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
    );
    let s = CompositeSurface::new()
        .with(AutoStudio::new(
            Studio::new(common::project()),
            common::director(),
            Grammar::default(),
            secs(8),
        ))
        .with(mixer)
        .with(CameraRig::new());
    let st = s.state();
    let offered = st
        .controls
        .iter()
        .map(|c| c.id.clone())
        .chain(st.options.iter().map(|o| o.id.clone()));
    let missing: Vec<String> = offered
        .filter(|id| !doc.contains(id.split(':').next().unwrap()))
        .collect();
    assert!(
        missing.is_empty(),
        "offered but not in design/STUDIO-PROTOCOL.md: {missing:?}"
    );
}

#[test]
fn scene_changes_reach_the_camera_rig() {
    let mut studio = Studio::new(common::project());
    studio
        .switch(0, "cam1", None, studio_core::Origin::Manual)
        .unwrap();
    studio
        .switch(secs(5), "cam2", None, studio_core::Origin::Auto)
        .unwrap();
    let mut rig = CameraRig::new();
    let mut seen = vec![];
    for c in studio.take_scene_changes() {
        if c.target == studio_core::SceneTarget::Program {
            rig.recall_scene(&c.scene);
            seen.push(c.scene);
        }
    }
    assert_eq!(seen, ["cam1", "cam2"]);
}
