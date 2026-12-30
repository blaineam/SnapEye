//! Titles and overlays belong to the stage (scene) that was on air when they were added, unless
//! they are shown on every stage: assignment, switching, a transition between stages, copying and
//! deleting a stage, saved projects and recorded edit lists from before stages owned titles.

mod common;

use serde_json::{json, Value};
use studio_core::bug::OutputKind;
use studio_core::edit::Origin;
use studio_core::overlay::{Overlay, StageView};
use studio_core::project::Project;
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::transition::Transition;
use studio_core::ui::{dispatch, Surface};

fn press(s: &mut Studio, now: u64, id: &str, arg: Value) -> Value {
    dispatch(s, now, &json!({"op":"press","id":id,"arg":arg}))
}

fn studio() -> Studio {
    let mut p = common::project();
    p.default_transition = Transition::Cut;
    let mut s = Studio::new(p);
    s.switch(0, "cam1", None, Origin::Manual).unwrap();
    s
}

fn add(s: &mut Studio, id: &str, extra: Value) {
    let mut arg = json!({"preset": "banner-top", "id": id});
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        arg[k] = v;
    }
    let r = press(s, 0, "overlay_add", arg);
    assert_eq!(r["ok"], true, "{r}");
}

fn owner(s: &Studio, id: &str) -> Option<String> {
    s.project()
        .overlays
        .iter()
        .find(|o| o.id == id)
        .unwrap()
        .scene
        .clone()
}

/// The ids drawn on the stream at `t`.
fn drawn(s: &Studio, t: u64) -> Vec<String> {
    let mut v: Vec<String> = s
        .overlay_layers(t, OutputKind::Stream)
        .into_iter()
        .map(|d| d.overlay.id)
        .collect();
    v.sort();
    v
}

fn all_on(s: &mut Studio, ids: &[&str]) {
    for i in ids {
        assert_eq!(press(s, 0, "overlay_show", json!({"id": i}))["ok"], true);
    }
}

#[test]
fn a_new_title_belongs_to_the_stage_on_air_and_the_global_flag_frees_it() {
    let mut s = studio();
    add(&mut s, "on-a", json!({}));
    s.switch(1, "cam2", None, Origin::Manual).unwrap();
    add(&mut s, "on-b", json!({}));
    add(&mut s, "everywhere", json!({"global": true}));
    assert_eq!(owner(&s, "on-a").as_deref(), Some("cam1"));
    assert_eq!(owner(&s, "on-b").as_deref(), Some("cam2"));
    assert_eq!(owner(&s, "everywhere"), None);
    // The state says so, for every client.
    let st = s.state();
    let it = |id: &str| {
        st.items
            .iter()
            .find(|i| i["kind"] == "overlay" && i["id"] == id)
            .cloned()
            .unwrap()
    };
    assert_eq!(it("on-a")["scene"], "cam1");
    assert_eq!(it("on-a")["global"], false);
    assert_eq!(it("on-a")["on_stage"], false);
    assert_eq!(it("on-b")["on_stage"], true);
    assert_eq!(it("everywhere")["global"], true);
    assert!(it("everywhere")["scene"].is_null());
    // The toggle: global off keeps the stage it has, or gives it the one on air; on frees it.
    assert_eq!(
        press(
            &mut s,
            2,
            "overlay_edit",
            json!({"id":"everywhere","global":false})
        )["ok"],
        true
    );
    assert_eq!(owner(&s, "everywhere").as_deref(), Some("cam2"));
    assert_eq!(
        press(
            &mut s,
            2,
            "overlay_edit",
            json!({"id":"on-a","global":false})
        )["ok"],
        true
    );
    assert_eq!(owner(&s, "on-a").as_deref(), Some("cam1"));
    assert_eq!(
        press(
            &mut s,
            2,
            "overlay_edit",
            json!({"id":"on-a","global":true})
        )["ok"],
        true
    );
    assert_eq!(owner(&s, "on-a"), None);
    // A named stage must exist.
    assert_eq!(
        press(
            &mut s,
            2,
            "overlay_edit",
            json!({"id":"on-a","scene":"nope"})
        )["ok"],
        false
    );
    assert_eq!(
        press(
            &mut s,
            2,
            "overlay_edit",
            json!({"id":"on-a","scene":"wide"})
        )["ok"],
        true
    );
    assert_eq!(owner(&s, "on-a").as_deref(), Some("wide"));
}

#[test]
fn a_designed_title_is_assigned_the_same_way() {
    let mut s = studio();
    let r = press(
        &mut s,
        0,
        "design_add",
        json!({"preset": "title-card", "id": "t1"}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(owner(&s, "t1").as_deref(), Some("cam1"));
    s.switch(1, "cam2", None, Origin::Manual).unwrap();
    let r = press(
        &mut s,
        1,
        "design_add",
        json!({"preset": "title-card", "id": "t2", "global": true}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(owner(&s, "t2"), None);
    let r = press(
        &mut s,
        1,
        "design_edit",
        json!({"id": "t1", "global": true}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(owner(&s, "t1"), None);
}

#[test]
fn switching_stages_shows_only_that_stage_and_the_global_ones() {
    let mut s = studio();
    add(&mut s, "a1", json!({}));
    add(&mut s, "g", json!({"global": true}));
    s.switch(1, "cam2", None, Origin::Manual).unwrap();
    add(&mut s, "b1", json!({}));
    all_on(&mut s, &["a1", "b1", "g"]);
    assert_eq!(drawn(&s, secs(2)), ["b1", "g"]);
    s.switch(secs(3), "cam1", None, Origin::Manual).unwrap();
    assert_eq!(drawn(&s, secs(4)), ["a1", "g"]);
    s.switch(secs(5), "wide", None, Origin::Manual).unwrap();
    assert_eq!(drawn(&s, secs(6)), ["g"]);
    // Every output follows the same rule (stream, recording and preview alike).
    for out in [OutputKind::Recording, OutputKind::Preview] {
        s.switch(secs(7), "cam1", None, Origin::Manual).unwrap();
        let ids: Vec<String> = s
            .overlay_layers(secs(8), out)
            .into_iter()
            .map(|d| d.overlay.id)
            .collect();
        assert!(
            ids.contains(&"a1".into()) && !ids.contains(&"b1".into()),
            "{out:?}"
        );
    }
    // On air stays on air while its stage is away: it is back with the stage.
    assert!(s.overlay_on("b1"));
}

#[test]
fn across_a_transition_each_title_fades_with_its_stage_and_global_ones_stay() {
    let mut s = studio();
    add(&mut s, "a1", json!({}));
    add(&mut s, "g", json!({"global": true}));
    s.switch(1, "cam2", None, Origin::Manual).unwrap();
    add(&mut s, "b1", json!({}));
    all_on(&mut s, &["a1", "b1", "g"]);
    s.switch(secs(10), "cam1", None, Origin::Manual).unwrap();
    // Cut: instant.
    assert_eq!(drawn(&s, secs(11)), ["a1", "g"]);
    s.switch(
        secs(20),
        "cam2",
        Some(Transition::Fade {
            duration_us: secs(2),
        }),
        Origin::Manual,
    )
    .unwrap();
    let alpha = |t: u64| -> std::collections::BTreeMap<String, f32> {
        s.overlay_layers(t, OutputKind::Stream)
            .into_iter()
            .map(|d| (d.overlay.id.clone(), d.alpha))
            .collect()
    };
    let start = alpha(secs(20));
    assert!(
        !start.contains_key("b1"),
        "the incoming one starts at nothing"
    );
    assert!((start["a1"] - 1.0).abs() < 1e-3);
    let mid = alpha(secs(21));
    assert!((mid["a1"] - 0.5).abs() < 0.02, "{mid:?}");
    assert!((mid["b1"] - 0.5).abs() < 0.02, "{mid:?}");
    assert!((mid["g"] - 1.0).abs() < 1e-3, "{mid:?}");
    let end = alpha(secs(22) + 1);
    assert!(!end.contains_key("a1"));
    assert!((end["b1"] - 1.0).abs() < 1e-3);
}

#[test]
fn the_stage_rule_in_one_place() {
    let v = StageView {
        from: Some("a"),
        to: Some("b"),
        progress: 0.25,
    };
    assert_eq!(v.weight(None), 1.0);
    assert!((v.weight(Some("a")) - 0.75).abs() < 1e-6);
    assert!((v.weight(Some("b")) - 0.25).abs() < 1e-6);
    assert_eq!(v.weight(Some("c")), 0.0);
    let v = StageView::settled(Some("b"));
    assert_eq!(v.weight(Some("b")), 1.0);
    assert_eq!(v.weight(Some("a")), 0.0);
    assert_eq!(StageView::settled(None).weight(Some("a")), 0.0);
    assert_eq!(StageView::settled(None).weight(None), 1.0);
}

#[test]
fn a_copy_of_a_stage_gets_copies_of_its_titles_and_global_ones_are_not_copied() {
    let mut s = studio();
    add(&mut s, "a1", json!({"fields": {"text": "Hello"}}));
    add(&mut s, "g", json!({"global": true}));
    s.switch(1, "cam2", None, Origin::Manual).unwrap();
    let r = press(
        &mut s,
        2,
        "scene_duplicate",
        json!({"id": "cam1", "name": "Cam one again"}),
    );
    assert_eq!(r["ok"], true, "{r}");
    let copy = s.project().scene("cam1-copy").expect("the copy is there");
    assert_eq!(copy.name, "Cam one again");
    assert_eq!(copy.layers, s.project().scene("cam1").unwrap().layers);
    let mine: Vec<&Overlay> = s
        .project()
        .overlays
        .iter()
        .filter(|o| o.scene.as_deref() == Some("cam1-copy"))
        .collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].fields["text"], "Hello");
    assert_ne!(mine[0].id, "a1", "its own copy, not the same title");
    // Changing the copy's words leaves the first stage's alone.
    let id = mine[0].id.clone();
    press(
        &mut s,
        3,
        "overlay_edit",
        json!({"id": id, "fields": {"text": "Changed"}}),
    );
    assert_eq!(
        s.project()
            .overlays
            .iter()
            .find(|o| o.id == "a1")
            .unwrap()
            .fields["text"],
        "Hello"
    );
    assert_eq!(
        s.project().overlays.iter().filter(|o| o.id == "g").count(),
        1
    );
    assert_eq!(s.project().overlays.len(), 3);
}

#[test]
fn deleting_a_stage_deletes_its_titles_and_keeps_the_global_ones() {
    let mut s = studio();
    add(&mut s, "a1", json!({}));
    add(&mut s, "g", json!({"global": true}));
    s.switch(1, "cam2", None, Origin::Manual).unwrap();
    add(&mut s, "b1", json!({}));
    all_on(&mut s, &["a1", "g"]);
    // The stage on air cannot go.
    assert_eq!(
        press(&mut s, 2, "scene_delete", json!({"id": "cam2"}))["ok"],
        false
    );
    let r = press(&mut s, 2, "scene_delete", json!({"id": "cam1"}));
    assert_eq!(r["ok"], true, "{r}");
    assert!(s.project().scene("cam1").is_none());
    let ids: Vec<&str> = s.project().overlays.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["g", "b1"]);
    assert!(!s.overlay_on("a1"), "its on-air state went with it");
    assert!(s.overlay_on("g"));
    assert!(
        s.project().problems().is_empty(),
        "{:?}",
        s.project().problems()
    );
}

#[test]
fn removing_a_source_that_removes_its_scene_removes_the_scene_titles_too() {
    let mut s = studio();
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    add(&mut s, "c1t", json!({"scene": "cam1"}));
    add(&mut s, "w", json!({}));
    s.remove_source("c1").unwrap();
    let ids: Vec<&str> = s.project().overlays.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["w"]);
}

#[test]
fn projects_saved_before_stages_owned_titles_keep_every_title_on_every_stage() {
    // A project written by an earlier build: overlays with no `scene`.
    let mut p = common::project();
    let mut o = Overlay::from_preset("banner-top", "old", "Old").unwrap();
    o.scene = Some("cam1".into());
    p.overlays.push(o);
    let mut j: Value = serde_json::to_value(&p).unwrap();
    // With the field there, it round trips.
    let back: Project = serde_json::from_value(j.clone()).unwrap();
    assert_eq!(back.overlays[0].scene.as_deref(), Some("cam1"));
    // Without it (an older file), the title is global and nothing disappears.
    j["overlays"][0].as_object_mut().unwrap().remove("scene");
    let old: Project = serde_json::from_value(j).unwrap();
    assert_eq!(old.overlays[0].scene, None);
    assert!(old.overlays[0].is_global());
    let mut s = Studio::new(old);
    s.switch(0, "cam2", None, Origin::Manual).unwrap();
    s.overlay_show(0, "old").unwrap();
    assert_eq!(drawn(&s, secs(1)), ["old"]);
    s.switch(secs(2), "wide", None, Origin::Manual).unwrap();
    assert_eq!(drawn(&s, secs(3)), ["old"]);
    // A global title is saved without a stage (an older build reads the file as it always did).
    assert!(serde_json::to_value(&s.project().overlays[0])
        .unwrap()
        .get("scene")
        .is_none());
}

#[test]
fn a_recording_re_renders_with_the_stage_of_each_moment() {
    let mut s = studio();
    add(&mut s, "a1", json!({}));
    add(&mut s, "g", json!({"global": true}));
    s.switch(1, "cam2", None, Origin::Manual).unwrap();
    add(&mut s, "b1", json!({}));
    s.switch(secs(1), "cam1", None, Origin::Manual).unwrap();
    s.start_recording(secs(1)).unwrap();
    all_on(&mut s, &["a1", "b1", "g"]);
    s.switch(secs(11), "cam2", None, Origin::Manual).unwrap();
    let (edit, _len) = s.stop_recording(secs(20)).unwrap();
    let ids = |t: u64| -> Vec<String> {
        let mut v: Vec<String> = edit
            .overlay_draws_at(t, studio_core::bug::SafeArea::Off)
            .into_iter()
            .map(|d| d.overlay.id)
            .collect();
        v.sort();
        v
    };
    assert_eq!(ids(secs(5)), ["a1", "g"]);
    assert_eq!(ids(secs(15)), ["b1", "g"]);
}

/// A person's change to a layout on a scene is saved as that scene's own copy, named `<kind> (set up) · <scene id>`. A copy of the
/// scene gets a copy of the layout of its own (changing one never moves the other), and deleting a scene deletes its copy, so none is
/// left behind in the project.
#[test]
fn a_scenes_own_layout_copy_is_copied_with_it_and_deleted_with_it() {
    let mut s = studio();
    let tiles = json!([{"slot": "content", "rect": {"x":0.0,"y":0.0,"w":1.0,"h":1.0}, "z": 0, "style": {}}]);
    let r = press(
        &mut s,
        1,
        "layout_save",
        json!({"name": "Picture in picture (set up) \u{b7} cam1", "tiles": tiles}),
    );
    assert_eq!(r["ok"], true, "{r}");
    // another scene's copy, and one the person named themselves, are never touched
    press(
        &mut s,
        1,
        "layout_save",
        json!({"name": "Picture in picture (set up) \u{b7} cam2", "tiles": tiles}),
    );
    press(
        &mut s,
        1,
        "layout_save",
        json!({"name": "My own", "tiles": tiles}),
    );
    let r = press(&mut s, 1, "layout:custom-1", json!({"scene": "cam1"}));
    assert_eq!(r["ok"], true, "{r}");
    let r = press(&mut s, 2, "scene_duplicate", json!({"id": "cam1"}));
    assert_eq!(r["ok"], true, "{r}");
    let names: Vec<String> = s.project().layouts.iter().map(|l| l.name.clone()).collect();
    assert!(
        names.contains(&"Picture in picture (set up) \u{b7} cam1-copy".to_string()),
        "{names:?}"
    );
    let own = s.project().scene_layouts["cam1-copy"].layout.clone();
    assert_ne!(own, "custom-1", "the copy points at a layout of its own");
    assert_eq!(
        s.project().layout(&own).unwrap().name,
        "Picture in picture (set up) \u{b7} cam1-copy"
    );
    assert_eq!(s.project().scene_layouts["cam1"].layout, "custom-1");
    // deleting the scene takes its copy and nothing else
    s.switch(3, "cam2", None, Origin::Manual).unwrap();
    let r = press(&mut s, 4, "scene_delete", json!({"id": "cam1"}));
    assert_eq!(r["ok"], true, "{r}");
    let names: Vec<String> = s.project().layouts.iter().map(|l| l.name.clone()).collect();
    assert!(
        !names.iter().any(|n| n.ends_with("\u{b7} cam1")),
        "{names:?}"
    );
    assert!(names.contains(&"Picture in picture (set up) \u{b7} cam2".to_string()));
    assert!(names.contains(&"My own".to_string()));
    assert!(
        names.contains(&"Picture in picture (set up) \u{b7} cam1-copy".to_string()),
        "the copy's own survives"
    );
}

/// The apps delete a scene by removing its source (`source_remove`); its own layout copy goes the same way.
#[test]
fn removing_a_scenes_source_removes_its_own_layout_copy_too() {
    let mut s = studio();
    let tiles = json!([{"slot": "content", "rect": {"x":0.0,"y":0.0,"w":1.0,"h":1.0}, "z": 0, "style": {}}]);
    press(
        &mut s,
        1,
        "layout_save",
        json!({"name": "Side by side (set up) \u{b7} cam2", "tiles": tiles}),
    );
    press(
        &mut s,
        1,
        "layout_save",
        json!({"name": "My own", "tiles": tiles}),
    );
    let r = press(&mut s, 1, "layout:custom-1", json!({"scene": "cam2"}));
    assert_eq!(r["ok"], true, "{r}");
    let r = press(&mut s, 2, "source_remove", json!({"id": "c2"}));
    assert_eq!(r["ok"], true, "{r}");
    let names: Vec<&str> = s
        .project()
        .layouts
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["My own"]);
}
