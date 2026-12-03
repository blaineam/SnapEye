//! Sources pushed into a running show (a phone's camera) through the protocol: added while live,
//! put in a scene, taken, removed again; refusals change nothing; the recording stays valid.

mod common;

use std::collections::BTreeMap;

use serde_json::{json, Value};
use studio_core::edit::Origin;
use studio_core::edl::{to_cmx3600, EdlOptions};
use studio_core::fcpxml::{to_fcpxml, FcpxmlOptions};
use studio_core::rundown::{Cue, CueAction, Rundown};
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::ui::{dispatch, Surface};

fn press(s: &mut Studio, now: u64, id: &str, arg: Value) -> Value {
    dispatch(s, now, &json!({"op":"press","id":id,"arg":arg}))
}

fn scenes(s: &Studio) -> Vec<String> {
    s.state()
        .items
        .iter()
        .filter(|i| i["kind"] == "scene")
        .filter_map(|i| i["id"].as_str().map(String::from))
        .collect()
}

#[test]
fn a_phone_is_added_taken_and_removed_while_the_show_runs() {
    let mut project = common::project();
    project.rundown = Rundown {
        cues: vec![Cue {
            id: "c1".into(),
            name: "Phone".into(),
            actions: vec![
                CueAction::Scene {
                    scene: "phone1".into(),
                    transition: None,
                },
                CueAction::HideTitle,
            ],
            timer_us: None,
        }],
    };
    let mut s = Studio::new(project);
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    s.start_recording(secs(1)).unwrap();

    // refusals change nothing
    let before = scenes(&s);
    for arg in [
        json!(null),
        json!({}),
        json!({"id":"x","kind":{"type":"nonsense"}}),
    ] {
        assert_eq!(press(&mut s, secs(2), "source_add", arg)["ok"], false);
    }
    assert_eq!(
        press(&mut s, secs(2), "source_remove", json!({"id":"ghost"}))["ok"],
        false
    );
    assert_eq!(scenes(&s), before);

    // add: a phone by default, with a scene over it
    let r = press(
        &mut s,
        secs(2),
        "source_add",
        json!({"id":"phone1","name":"Ann's phone"}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert!(scenes(&s).contains(&"phone1".to_string()));
    assert_eq!(
        press(&mut s, secs(2), "source_add", json!({"id":"phone1"}))["ok"],
        false,
        "duplicate"
    );

    // preview it, take it, it is on air and cannot be removed
    assert_eq!(
        press(&mut s, secs(3), "preview:phone1", json!(null))["ok"],
        true
    );
    assert_eq!(press(&mut s, secs(3), "take", json!(null))["ok"], true);
    s.tick(secs(5)).unwrap();
    assert_eq!(s.program().map(String::as_str), Some("phone1"));
    let before = (scenes(&s), s.project().sources.len());
    assert_eq!(
        press(&mut s, secs(5), "source_remove", json!({"id":"phone1"}))["ok"],
        false
    );
    assert_eq!((scenes(&s), s.project().sources.len()), before);

    // go back to the wide shot; now it can go, and the cue loses only its dead action
    s.switch(secs(6), "wide", None, Origin::Manual).unwrap();
    s.tick(secs(9)).unwrap();
    assert_eq!(
        press(&mut s, secs(9), "source_remove", json!({"id":"phone1"}))["ok"],
        true
    );
    assert!(!scenes(&s).contains(&"phone1".to_string()));
    assert_eq!(
        s.runner().rundown().cues[0].actions,
        vec![CueAction::HideTitle]
    );

    // the recording that included the phone is still a valid program and exports fine
    let (edit, end) = s.stop_recording(secs(12)).unwrap();
    assert!(edit.events.iter().any(|e| e.scene == "phone1"));
    let edl = to_cmx3600(&edit, end, &EdlOptions::default());
    assert!(edl.lines().count() > 3, "{edl}");
    let xml = to_fcpxml(
        &edit,
        end,
        &FcpxmlOptions {
            name: "T".into(),
            width: 160,
            height: 90,
            media: BTreeMap::new(),
        },
    );
    roxmltree::Document::parse_with_options(
        &xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .expect("well formed");
}

#[test]
fn a_source_without_a_scene_and_a_source_in_use_elsewhere() {
    let mut s = Studio::new(common::project());
    let r = press(
        &mut s,
        0,
        "source_add",
        json!({"id":"win","kind":{"type":"window","title":"Notes"},"scene":false}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert!(!scenes(&s).contains(&"win".to_string()));
    assert!(s.project().sources.iter().any(|x| x.id == "win"));
    // a bare source goes by id; a camera goes with the scene that shows only it
    assert_eq!(press(&mut s, 0, "source_remove", json!("win"))["ok"], true);
    assert_eq!(
        press(&mut s, 0, "source_remove", json!({"id":"c1"}))["ok"],
        true,
        "cam1's own scene goes with it"
    );
    assert!(!scenes(&s).contains(&"cam1".to_string()));
}

#[test]
fn a_source_filling_another_scenes_layout_slot_is_not_removed() {
    use studio_core::layout::LayoutUse;
    let mut project = common::project();
    project.scene_layouts.insert(
        "wide".into(),
        LayoutUse {
            layout: "pip-br".into(),
            slots: BTreeMap::from([("cam1".to_string(), "c2".to_string())]),
        },
    );
    let mut s = Studio::new(project);
    let before = scenes(&s);
    assert_eq!(
        press(&mut s, 0, "source_remove", json!({"id":"c2"}))["ok"],
        false
    );
    assert_eq!(scenes(&s), before);
}
