//! Running and editing the rundown through the protocol: choosing the next cue without firing it,
//! adding several cues as one edit, undo for every kind of cue edit, and what undo and a changed
//! timer must not do to a show that is running (design/STUDIO-RUNDOWN.md, section 9).

use serde_json::{json, Value};
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::ui::dispatch;

fn press(s: &mut Studio, now: u64, id: &str, arg: Value) -> Value {
    dispatch(s, now, &json!({"op":"press","id":id,"arg":arg}))
}

fn ok(v: &Value) -> bool {
    v["ok"] == true
}

fn studio() -> Studio {
    let mut p = Project::new("Rundown");
    p.default_transition = studio_core::transition::Transition::Cut;
    for (src, scene) in [("c1", "cam1"), ("c2", "cam2"), ("cw", "wide")] {
        p.sources.push(Source {
            id: src.into(),
            name: src.into(),
            kind: SourceKind::Camera { device: src.into() },
        });
        p.scenes.push(Scene {
            id: scene.into(),
            name: scene.into(),
            layers: vec![Layer::full(src)],
        });
    }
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
    let mut s = Studio::new(p);
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    s
}

/// Four cues a, b, c, d that take cam1, cam2, cam1, cam2.
fn with_cues() -> Studio {
    let mut s = studio();
    for (id, scene) in [("a", "cam1"), ("b", "cam2"), ("c", "cam1"), ("d", "cam2")] {
        let r = press(
            &mut s,
            0,
            "cue_add",
            json!({"name": id, "id": id, "actions": [{"type":"scene","scene":scene}]}),
        );
        assert!(ok(&r), "{r}");
    }
    s
}

fn state(s: &mut Studio, now: u64) -> Value {
    dispatch(s, now, &json!({"op":"state"}))["state"].clone()
}

fn cue_with(st: &Value, flag: &str) -> Option<String> {
    st["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "cue" && i[flag] == true)
        .map(|i| i["id"].as_str().unwrap().to_string())
}

fn run_item(st: &Value) -> Value {
    st["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "rundown_run")
        .cloned()
        .expect("the state says what the runner can do")
}

fn control(st: &Value, id: &str) -> Value {
    st["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .cloned()
        .unwrap()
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
fn choosing_the_next_cue_changes_nothing_on_air_until_go() {
    let mut s = with_cues();
    assert!(ok(&press(&mut s, 1, "go", json!(null))));
    let st = state(&mut s, 1);
    assert_eq!(st["preview"]["program"], "cam1");
    assert_eq!(run_item(&st)["arm"], true);
    assert_eq!(run_item(&st)["add_many"], true);
    assert_eq!(run_item(&st)["armed"], Value::Null);
    assert_eq!(cue_with(&st, "next").as_deref(), Some("b"));

    let r = press(&mut s, 2, "cue_arm", json!({"id": "d"}));
    assert!(ok(&r), "{r}");
    let st = state(&mut s, 2);
    assert_eq!(st["preview"]["program"], "cam1", "nothing went on air");
    assert_eq!(
        cue_with(&st, "current").as_deref(),
        Some("a"),
        "Now did not move"
    );
    assert_eq!(cue_with(&st, "next").as_deref(), Some("d"));
    assert_eq!(run_item(&st)["armed"], "d");
    // choosing is not an edit: nothing to undo but the four adds
    assert_eq!(s.project().rundown.cues.len(), 4);

    assert!(ok(&press(&mut s, 3, "go", json!(null))));
    let st = state(&mut s, 3);
    assert_eq!(st["preview"]["program"], "cam2");
    assert_eq!(cue_with(&st, "current").as_deref(), Some("d"));
    assert_eq!(run_item(&st)["armed"], Value::Null);
    assert_eq!(control(&st, "go")["disabled"], true, "the end");

    // back to the start: the first cue is next again and go works, still nothing on air
    assert!(ok(&press(&mut s, 4, "cue_arm", json!({"index": 0}))));
    let st = state(&mut s, 4);
    assert_eq!(st["preview"]["program"], "cam2");
    assert_ne!(control(&st, "go")["disabled"], true);
    assert_eq!(cue_with(&st, "next").as_deref(), Some("a"));
    // and null puts the plain order back
    assert!(ok(&press(&mut s, 5, "cue_arm", json!(null))));
    assert_eq!(cue_with(&state(&mut s, 5), "next"), None);
    assert!(!ok(&press(&mut s, 5, "cue_arm", json!({"id": "nope"}))));
    assert_eq!(control(&state(&mut s, 5), "go")["label"], "Next step");
    assert_eq!(control(&state(&mut s, 5), "back")["label"], "Previous step");
}

#[test]
fn previous_while_a_cue_is_chosen_fires_the_cue_before_now_and_forgets_the_choice() {
    let mut s = with_cues();
    press(&mut s, 1, "go", json!(null));
    press(&mut s, 1, "go", json!(null));
    press(&mut s, 2, "cue_arm", json!({"id": "d"}));
    assert!(ok(&press(&mut s, 3, "back", json!(null))));
    let st = state(&mut s, 3);
    assert_eq!(cue_with(&st, "current").as_deref(), Some("a"));
    assert_eq!(cue_with(&st, "next").as_deref(), Some("b"));
    assert_eq!(run_item(&st)["armed"], Value::Null);
}

#[test]
fn several_cues_are_added_as_one_edit_and_one_undo_takes_them_away() {
    let mut s = with_cues();
    let r = press(
        &mut s,
        0,
        "cue_add_many",
        json!({"cues": [{"name": "Opening"}, {"name": "Welcome", "actions": [{"type":"scene","scene":"wide"}]}, {"name": "Goodbye", "timer_us": secs(3)}]}),
    );
    assert!(ok(&r), "{r}");
    assert_eq!(
        names(&s),
        ["a", "b", "c", "d", "Opening", "Welcome", "Goodbye"]
    );
    let ids: Vec<_> = s
        .project()
        .rundown
        .cues
        .iter()
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(&ids[4..], ["cue-1", "cue-2", "cue-3"], "each its own id");
    assert!(ok(&press(&mut s, 0, "rundown_undo", json!(null))));
    assert_eq!(
        names(&s),
        ["a", "b", "c", "d"],
        "one undo for the whole example"
    );
    // after a cue, in order
    assert!(ok(&press(
        &mut s,
        0,
        "cue_add_many",
        json!({"cues": [{"name": "x"}, {"name": "y"}], "after": "a"})
    )));
    assert_eq!(names(&s), ["a", "x", "y", "b", "c", "d"]);
    // all or none: one bad cue adds nothing and leaves nothing to undo
    let before = names(&s);
    for bad in [
        json!({"cues": [{"name": "ok"}, {"name": ""}]}),
        json!({"cues": [{"name": "ok"}, {"name": "bad", "actions": [{"type":"scene","scene":"nope"}]}]}),
        json!({"cues": [{"name": "one", "id": "same"}, {"name": "two", "id": "same"}]}),
        json!({"cues": []}),
        json!({}),
    ] {
        assert!(!ok(&press(&mut s, 0, "cue_add_many", bad.clone())), "{bad}");
        assert_eq!(names(&s), before);
    }
}

#[test]
fn a_layout_a_clip_and_a_brand_mark_change_can_each_be_undone() {
    let mut s = with_cues();
    let actions = |s: &Studio| serde_json::to_value(&s.project().rundown.cues[0].actions).unwrap();
    let plain = actions(&s);
    for (id, arg, kind) in [
        (
            "cue_layout",
            json!({"index": 0, "layout": "pip-br"}),
            "layout",
        ),
        (
            "cue_media",
            json!({"index": 0, "op": "play", "clip": "bumper"}),
            "media",
        ),
        ("cue_bug", json!({"index": 0, "on": true}), "bug"),
    ] {
        let r = press(&mut s, 0, id, arg);
        assert!(ok(&r), "{id}: {r}");
        let now = actions(&s);
        assert!(
            now.as_array().unwrap().iter().any(|a| a["type"] == kind),
            "{id} added a {kind} action: {now}"
        );
        assert_ne!(
            control(&state(&mut s, 0), "rundown_undo")["disabled"],
            true,
            "{id} can be undone"
        );
        assert!(ok(&press(&mut s, 0, "rundown_undo", json!(null))), "{id}");
        assert_eq!(
            actions(&s),
            plain,
            "undo took the {kind} action away and nothing else"
        );
        assert!(ok(&press(&mut s, 0, "rundown_redo", json!(null))), "{id}");
        assert_eq!(actions(&s), now, "redo put it back");
        assert!(ok(&press(&mut s, 0, "rundown_undo", json!(null))));
    }
    // a refused one adds nothing to undo: only the four adds are left to take back
    assert!(!ok(&press(
        &mut s,
        0,
        "cue_layout",
        json!({"index": 0, "layout": "nope"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "cue_media",
        json!({"index": 9, "op": "play", "clip": "bumper"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "cue_bug",
        json!({"index": 9, "on": true})
    )));
    let mut undone = 0;
    while ok(&press(&mut s, 0, "rundown_undo", json!(null))) {
        undone += 1;
    }
    assert_eq!(undone, 4);
}

#[test]
fn undo_keeps_the_place_in_the_show_and_the_chosen_cue() {
    let mut s = with_cues();
    press(&mut s, 1, "go", json!(null));
    press(&mut s, 1, "go", json!(null)); // now on b (the second cue)
    assert!(ok(&press(
        &mut s,
        2,
        "cue_rename",
        json!({"id": "c", "name": "See"})
    )));
    press(&mut s, 3, "go", json!(null));
    press(&mut s, 3, "go", json!(null)); // now on d (the fourth cue)
    assert!(ok(&press(&mut s, 4, "cue_arm", json!({"id": "b"}))));
    assert!(ok(&press(&mut s, 5, "rundown_undo", json!(null))));
    let st = state(&mut s, 5);
    assert_eq!(names(&s), ["a", "b", "c", "d"], "the rename is undone");
    assert_eq!(
        cue_with(&st, "current").as_deref(),
        Some("d"),
        "Now stays on the cue that fired last"
    );
    assert_eq!(
        cue_with(&st, "next").as_deref(),
        Some("b"),
        "the chosen cue stays chosen"
    );
    assert_eq!(st["preview"]["program"], "cam2", "nothing changed on air");
    assert!(ok(&press(&mut s, 6, "rundown_redo", json!(null))));
    let st = state(&mut s, 6);
    assert_eq!(cue_with(&st, "current").as_deref(), Some("d"));
    assert_eq!(cue_with(&st, "next").as_deref(), Some("b"));
    // removing the cue that is Now, then undoing: Now goes to the cue before it and comes back
    assert!(ok(&press(&mut s, 7, "cue_arm", json!(null))));
    assert!(ok(&press(&mut s, 7, "cue_remove", json!({"id": "d"}))));
    let st = state(&mut s, 7);
    assert_eq!(
        cue_with(&st, "current").as_deref(),
        Some("c"),
        "Now moved to the cue before"
    );
    assert_eq!(st["preview"]["program"], "cam2", "nothing changed on air");
}

#[test]
fn a_time_set_on_the_cue_that_is_now_counts_from_when_it_is_set() {
    let mut s = with_cues();
    press(&mut s, secs(1), "go", json!(null)); // a fired at 1 s
    s.tick(secs(300)).unwrap(); // minutes later
    let acts = serde_json::to_value(&s.project().rundown.cues[0].actions).unwrap();
    let r = press(
        &mut s,
        secs(300),
        "cue_set_actions",
        json!({"id": "a", "actions": acts, "timer_us": secs(10)}),
    );
    assert!(ok(&r), "{r}");
    s.tick(secs(301)).unwrap();
    let st = state(&mut s, secs(301));
    assert_eq!(
        cue_with(&st, "current").as_deref(),
        Some("a"),
        "the show did not move on at once"
    );
    assert_eq!(
        run_item(&st)["next_in_us"],
        secs(9),
        "the countdown is in the state"
    );
    s.tick(secs(310)).unwrap();
    let st = state(&mut s, secs(310));
    assert_eq!(
        cue_with(&st, "current").as_deref(),
        Some("b"),
        "ten seconds after it was set"
    );
    assert_eq!(run_item(&st)["next_in_us"], Value::Null, "b has no time");
    // a time on a cue that is not Now does not disturb the clock of the one that is
    press(
        &mut s,
        secs(311),
        "cue_set_actions",
        json!({"id": "b", "actions": [], "timer_us": secs(5)}),
    );
    press(
        &mut s,
        secs(313),
        "cue_set_actions",
        json!({"id": "d", "actions": [], "timer_us": secs(1)}),
    );
    s.tick(secs(315)).unwrap();
    assert_eq!(
        cue_with(&state(&mut s, secs(315)), "current").as_deref(),
        Some("b")
    );
    s.tick(secs(316)).unwrap();
    assert_eq!(
        cue_with(&state(&mut s, secs(316)), "current").as_deref(),
        Some("c")
    );
}
