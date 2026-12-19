//! Authoring the rundown through the protocol: add, edit, move, remove and rename cues, set what
//! a cue does (scenes, titles, clips, the bug, layouts, commands for the host), run through them,
//! undo, save and load named rundowns, and the project file round trip.

mod common;

use serde_json::{json, Value};
use studio_core::bug::Mark;
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::ui::{dispatch, Surface};

fn press(s: &mut Studio, now: u64, id: &str, arg: Value) -> Value {
    dispatch(s, now, &json!({"op":"press","id":id,"arg":arg}))
}

fn ok(v: &Value) -> bool {
    v["ok"] == true
}

fn project() -> Project {
    let mut p = common::project();
    p.default_transition = studio_core::transition::Transition::Cut;
    p.sources.push(Source {
        id: "bumper".into(),
        name: "Bumper".into(),
        kind: SourceKind::Media {
            path: "/m/b.mp4".into(),
            looped: false,
            start_at_us: 0,
            end_at_us: Some(secs(5)),
            volume: 1.0,
            audio: true,
            on_end: Default::default(),
            play_on_take: true,
        },
    });
    p.scenes.push(Scene {
        id: "bumper".into(),
        name: "Bumper".into(),
        layers: vec![Layer::full("bumper")],
    });
    let mut m = Mark::new("bug", "/b/logo.png");
    m.fade_in_us = 0;
    p.bug.marks.push(m);
    p
}

fn studio() -> Studio {
    let mut s = Studio::new(project());
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    s
}

fn cues(s: &Studio) -> Vec<String> {
    s.project()
        .rundown
        .cues
        .iter()
        .map(|c| c.id.clone())
        .collect()
}

fn names(s: &Studio) -> Vec<String> {
    s.project()
        .rundown
        .cues
        .iter()
        .map(|c| c.name.clone())
        .collect()
}

#[test]
fn cues_are_added_in_place_with_every_kind_of_action_and_run_in_order() {
    let mut s = studio();
    let r = press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Welcome","actions":[
            {"type":"scene","scene":"cam1"},
            {"type":"title","template":"lower-third","values":{"name":"Ann"}},
            {"type":"bug","on":true}
        ]}),
    );
    assert!(ok(&r), "{r}");
    assert!(ok(&press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Clip","actions":[
        {"type":"scene","scene":"bumper"},
        {"type":"media","clip":"bumper","command":{"type":"seek","position_us":1000000}}
    ],"timer_us":secs(5)})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Camera and mix","id":"mix","actions":[
            {"type":"host","target":"camera","action":{"type":"preset","camera":"c1","preset":2}},
            {"type":"host","target":"audio","action":{"type":"snapshot","name":"talk"}},
            {"type":"host","target":"stream","action":{"type":"start"}},
            {"type":"hide_title"},
                {"type":"note","text":"smile"}
        ]})
    )));
    // after an index and after an id
    assert!(ok(&press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Between","after":0})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Last","after":"mix"})
    )));
    assert_eq!(
        names(&s),
        ["Welcome", "Between", "Clip", "Camera and mix", "Last"]
    );
    assert_eq!(cues(&s)[3], "mix");
    // the state lists them with their index and actions
    let items: Vec<Value> = s
        .state()
        .items
        .into_iter()
        .filter(|i| i["kind"] == "cue")
        .collect();
    assert_eq!(items.len(), 5);
    assert_eq!(items[0]["index"], 0);
    assert_eq!(items[0]["actions"][0]["scene"], "cam1");
    assert_eq!(items[2]["timer_us"], secs(5));

    // run through them
    assert!(ok(&press(&mut s, secs(1), "go", json!(null))));
    assert_eq!(s.program().map(String::as_str), Some("cam1"));
    assert!(!s.title_looks(secs(3)).is_empty());
    assert!(s.project().bug.marks[0].enabled);
    assert!(ok(&press(&mut s, secs(2), "go", json!(null)))); // Between: nothing
    assert!(ok(&press(&mut s, secs(3), "go", json!(null))));
    assert_eq!(s.program().map(String::as_str), Some("bumper"));
    assert_eq!(s.clip_view("bumper", secs(3)).unwrap().position_us, secs(1));
    // its timer carries the show on 5 s later
    s.tick(secs(9)).unwrap();
    assert_eq!(
        s.state()
            .items
            .iter()
            .find(|i| i["kind"] == "cue" && i["current"] == true)
            .unwrap()["id"],
        "mix"
    );
    let host = s.take_host_cues();
    assert_eq!(
        host.iter().map(|h| h.target.as_str()).collect::<Vec<_>>(),
        ["camera", "audio", "stream"]
    );
    assert_eq!(host[0].payload["preset"], 2);
    assert!(s.title_looks(secs(10)).is_empty(), "the titles came down");
    assert!(ok(&press(&mut s, secs(10), "go", json!(null))));
    assert!(
        s.state()
            .controls
            .iter()
            .any(|c| c.id == "go" && c.disabled),
        "that was the last cue"
    );
}

#[test]
fn cues_are_renamed_moved_changed_and_removed_and_the_place_in_the_show_follows() {
    let mut s = studio();
    for n in ["A", "B", "C", "D"] {
        assert!(ok(&press(
            &mut s,
            0,
            "cue_add",
            json!({"name":n,"actions":[{"type":"scene","scene":"cam1"}]})
        )));
    }
    assert_eq!(cues(&s), ["cue-1", "cue-2", "cue-3", "cue-4"]);
    s.go(secs(1)).unwrap();
    s.go(secs(2)).unwrap(); // at B
                            // move D to the front: B is now at index 2 and still the current cue
    assert!(ok(&press(
        &mut s,
        0,
        "cue_move",
        json!({"id":"cue-4","to":0})
    )));
    assert_eq!(names(&s), ["D", "A", "B", "C"]);
    assert_eq!(s.runner().current(), Some(2));
    // rename by index, change actions and its timer, then clear the timer, then keep it
    assert!(ok(&press(
        &mut s,
        0,
        "cue_rename",
        json!({"index":3,"name":"Closing"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "cue_set_actions",
        json!({"index":3,"actions":[{"type":"scene","scene":"wide"}],"timer_us":secs(2)})
    )));
    assert_eq!(s.project().rundown.cues[3].timer_us, Some(secs(2)));
    assert!(ok(&press(
        &mut s,
        0,
        "cue_set_actions",
        json!({"index":3,"actions":[]})
    )));
    assert_eq!(
        s.project().rundown.cues[3].timer_us,
        Some(secs(2)),
        "no timer given keeps it"
    );
    assert!(ok(&press(
        &mut s,
        0,
        "cue_set_actions",
        json!({"index":3,"actions":[],"timer_us":null})
    )));
    assert_eq!(s.project().rundown.cues[3].timer_us, None);
    // remove a cue before the current one: still on B
    assert!(ok(&press(&mut s, 0, "cue_remove", json!({"index":0}))));
    assert_eq!(names(&s), ["A", "B", "Closing"]);
    assert_eq!(s.runner().current(), Some(1));
    // remove the current cue: the place steps back one
    assert!(ok(&press(&mut s, 0, "cue_remove", json!({"id":"cue-2"}))));
    assert_eq!(s.runner().current(), Some(0));
    // and the project file has the edited rundown
    assert_eq!(s.project().rundown.cues.len(), 2);
}

#[test]
fn what_cannot_be_authored_is_refused_and_changes_nothing() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"One","id":"one"})
    )));
    let before = s.project().rundown.clone();
    let undo_before = s
        .state()
        .controls
        .iter()
        .find(|c| c.id == "rundown_undo")
        .unwrap()
        .disabled;
    for (id, arg) in [
        ("cue_add", json!({"name":""})),
        ("cue_add", json!({"name":"  "})),
        ("cue_add", json!({"name":"X","id":"one"})),
        ("cue_add", json!({"name":"X","id":""})),
        ("cue_add", json!({"name":"X","after":9})),
        ("cue_add", json!({"name":"X","after":"ghost"})),
        ("cue_add", json!({"name":"X","after":true})),
        ("cue_add", json!({"name":"X","actions":"scene"})),
        (
            "cue_add",
            json!({"name":"X","actions":[{"type":"explode"}]}),
        ),
        (
            "cue_add",
            json!({"name":"X","actions":[{"type":"scene","scene":"ghost"}]}),
        ),
        (
            "cue_add",
            json!({"name":"X","actions":[{"type":"title","template":"ghost"}]}),
        ),
        (
            "cue_add",
            json!({"name":"X","actions":[{"type":"layout","layout":"ghost"}]}),
        ),
        (
            "cue_add",
            json!({"name":"X","actions":[{"type":"media","clip":"ghost","command":{"type":"play"}}]}),
        ),
        (
            "cue_add",
            json!({"name":"X","actions":[{"type":"bug","mark":"ghost","on":true}]}),
        ),
        (
            "cue_add",
            json!({"name":"X","actions":[{"type":"host","target":"","action":{}}]}),
        ),
        ("cue_add", json!({"name":"X","timer_us":"soon"})),
        ("cue_remove", json!({"index":4})),
        ("cue_remove", json!({"id":"ghost"})),
        ("cue_remove", json!({})),
        ("cue_move", json!({"index":0,"to":5})),
        ("cue_move", json!({"index":0})),
        ("cue_move", json!({"index":7,"to":0})),
        ("cue_rename", json!({"index":0,"name":""})),
        ("cue_rename", json!({"index":3,"name":"Y"})),
        ("cue_set_actions", json!({"index":0})),
        (
            "cue_set_actions",
            json!({"index":0,"actions":[{"type":"scene","scene":"ghost"}]}),
        ),
        (
            "cue_set_actions",
            json!({"index":0,"actions":[],"timer_us":-1}),
        ),
    ] {
        let r = press(&mut s, 0, id, arg.clone());
        assert!(!ok(&r), "{id} {arg}: {r}");
        assert_eq!(s.project().rundown, before, "{id} {arg}");
    }
    let undo_after = s
        .state()
        .controls
        .iter()
        .find(|c| c.id == "rundown_undo")
        .unwrap()
        .disabled;
    assert_eq!(undo_before, undo_after, "a refusal leaves nothing to undo");
}

#[test]
fn undo_and_redo_walk_back_through_the_edits() {
    let mut s = studio();
    assert!(!ok(&press(&mut s, 0, "rundown_undo", json!(null))));
    assert!(!ok(&press(&mut s, 0, "rundown_redo", json!(null))));
    assert!(ok(&press(&mut s, 0, "cue_add", json!({"name":"A"}))));
    assert!(ok(&press(&mut s, 0, "cue_add", json!({"name":"B"}))));
    assert!(ok(&press(
        &mut s,
        0,
        "cue_rename",
        json!({"index":0,"name":"Alpha"})
    )));
    assert!(ok(&press(&mut s, 0, "cue_remove", json!({"index":1}))));
    assert_eq!(names(&s), ["Alpha"]);
    assert!(ok(&press(&mut s, 0, "rundown_undo", json!(null))));
    assert_eq!(names(&s), ["Alpha", "B"]);
    assert!(ok(&press(&mut s, 0, "rundown_undo", json!(null))));
    assert_eq!(names(&s), ["A", "B"]);
    assert!(ok(&press(&mut s, 0, "rundown_redo", json!(null))));
    assert_eq!(names(&s), ["Alpha", "B"]);
    // a new edit drops what could be redone
    assert!(ok(&press(&mut s, 0, "cue_add", json!({"name":"C"}))));
    assert!(!ok(&press(&mut s, 0, "rundown_redo", json!(null))));
    while ok(&press(&mut s, 0, "rundown_undo", json!(null))) {}
    assert!(s.project().rundown.cues.is_empty());
    assert!(s
        .state()
        .controls
        .iter()
        .any(|c| c.id == "rundown_undo" && c.disabled));
}

#[test]
fn named_rundowns_are_saved_loaded_and_survive_the_project_file() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Sunday 1","actions":[{"type":"scene","scene":"cam1"}]})
    )));
    assert!(ok(&press(&mut s, 0, "cue_add", json!({"name":"Sunday 2"}))));
    assert!(!ok(&press(&mut s, 0, "rundown_save", json!({"name":" "}))));
    assert!(ok(&press(
        &mut s,
        0,
        "rundown_save",
        json!({"name":"Sunday"})
    )));
    // a new empty one, then a different set
    assert!(ok(&press(
        &mut s,
        0,
        "rundown_new",
        json!({"name":"Wednesday"})
    )));
    assert!(s.project().rundown.cues.is_empty());
    assert_eq!(s.project().rundown_name.as_deref(), Some("Wednesday"));
    assert!(ok(&press(&mut s, 0, "cue_add", json!({"name":"Midweek"}))));
    assert!(ok(&press(
        &mut s,
        0,
        "rundown_save",
        json!({"name":"Wednesday"})
    )));
    let items: Vec<Value> = s
        .state()
        .items
        .into_iter()
        .filter(|i| i["kind"] == "rundown")
        .collect();
    assert_eq!(items.len(), 2);
    assert!(items
        .iter()
        .any(|i| i["name"] == "Wednesday" && i["active"] == true && i["cues"] == 1));
    // load Sunday back; the show starts from its top
    s.go(secs(1)).unwrap();
    assert!(ok(&press(
        &mut s,
        0,
        "rundown_load",
        json!({"name":"Sunday"})
    )));
    assert_eq!(names(&s), ["Sunday 1", "Sunday 2"]);
    assert_eq!(s.runner().current(), None);
    assert!(!ok(&press(
        &mut s,
        0,
        "rundown_load",
        json!({"name":"Friday"})
    )));
    // the whole thing, with saved rundowns, survives the project file
    let back = Project::from_json(&s.project().to_json()).unwrap();
    assert_eq!(&back, s.project());
    assert_eq!(back.rundowns.len(), 2);
    assert_eq!(back.rundown_name.as_deref(), Some("Sunday"));
    // a project without any does not mention them
    assert!(!common::project().to_json().contains("rundowns"));
    // loading undoes with the rest of the edits
    assert!(ok(&press(&mut s, 0, "rundown_undo", json!(null))));
    assert_eq!(names(&s), ["Midweek"]);
    // delete a saved one
    assert!(ok(&press(
        &mut s,
        0,
        "rundown_delete",
        json!({"name":"Wednesday"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "rundown_delete",
        json!({"name":"Wednesday"})
    )));
    assert_eq!(s.project().rundowns.len(), 1);
}

#[test]
fn a_saved_rundown_that_no_longer_fits_the_project_is_not_loaded() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Clip","actions":[{"type":"scene","scene":"bumper"}]})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "rundown_save",
        json!({"name":"WithClip"})
    )));
    assert!(ok(&press(&mut s, 0, "rundown_new", json!(null))));
    // the clip goes away (its cue action goes with it in the live rundown, not in the saved one)
    assert!(ok(&press(
        &mut s,
        0,
        "source_remove",
        json!({"id":"bumper"})
    )));
    let r = press(&mut s, 0, "rundown_load", json!({"name":"WithClip"}));
    assert!(!ok(&r), "{r}");
    assert!(
        r["error"].as_str().unwrap().contains("no longer fits"),
        "{r}"
    );
    assert!(s.project().rundown.cues.is_empty());
}

#[test]
fn a_layout_action_is_accepted_when_the_layout_exists() {
    let mut s = studio();
    let r = press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Layout","actions":[{"type":"layout","layout":"side-by-side"}]}),
    );
    assert!(ok(&r), "{r}");
}

#[test]
fn a_cue_chosen_to_be_next_is_shown_in_the_state_and_goes_on_air_only_with_go() {
    let mut s = studio();
    for (name, scene) in [("One", "cam1"), ("Two", "cam2"), ("Three", "bumper")] {
        assert!(ok(&press(
            &mut s,
            0,
            "cue_add",
            json!({"name": name, "actions": [{"type":"scene","scene":scene}]})
        )));
    }
    let next = |s: &mut Studio| {
        let st = dispatch(s, 1, &json!({"op":"state"}));
        let items = st["state"]["items"].as_array().unwrap().clone();
        let name = items
            .iter()
            .find(|i| i["kind"] == "cue" && i["next"] == true)
            .map(|i| i["name"].as_str().unwrap().to_string());
        (name, st["state"]["preview"]["program"].clone())
    };
    assert_eq!(next(&mut s), (Some("One".into()), json!("wide")));
    assert!(ok(&press(&mut s, 1, "cue_arm", json!({"index": 2}))));
    assert_eq!(
        next(&mut s),
        (Some("Three".into()), json!("wide")),
        "chosen, and nothing went on air"
    );
    assert!(ok(&press(&mut s, 2, "go", json!(null))));
    assert_eq!(next(&mut s), (None, json!("bumper")));
}
