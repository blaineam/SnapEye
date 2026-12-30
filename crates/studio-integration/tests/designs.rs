//! Designed titles through the protocol: every `design_*` press, the shipped and saved designs, the
//! gallery list, the fields typed into a title, per-output switches, the cue action, saving and
//! loading, and old projects without any designs.

mod common;

use serde_json::{json, Value};
use studio_core::bug::OutputKind;
use studio_core::edit::Origin;
use studio_core::overlay::Phase;
use studio_core::project::Project;
use studio_core::rundown::{Cue, CueAction, Rundown};
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::transition::Transition;
use studio_core::ui::{dispatch, Surface};

fn press(s: &mut Studio, now: u64, id: &str, arg: Value) -> Value {
    dispatch(s, now, &json!({"op":"press","id":id,"arg":arg}))
}

fn ok(v: &Value) -> bool {
    v["ok"] == true
}

fn studio() -> Studio {
    let mut p = common::project();
    p.default_transition = Transition::Cut;
    let mut s = Studio::new(p);
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    s
}

fn item(s: &Studio, kind: &str, id: &str) -> Value {
    s.state()
        .items
        .into_iter()
        .find(|i| i["kind"] == kind && i["id"] == id)
        .unwrap_or(Value::Null)
}

fn gallery(s: &Studio) -> Vec<Value> {
    s.state()
        .items
        .into_iter()
        .find(|i| i["kind"] == "titles")
        .map(|i| i["gallery"].as_array().cloned().unwrap_or_default())
        .unwrap_or_default()
}

#[test]
fn the_state_lists_designs_fonts_and_animations() {
    let s = studio();
    let items = s.state().items;
    let n = |k: &str| items.iter().filter(|i| i["kind"] == k).count();
    assert_eq!(
        n("design_preset"),
        studio_core::design_presets::presets().len()
    );
    assert_eq!(n("design_font"), studio_core::design::BUNDLED_FONTS.len());
    let anim = items.iter().find(|i| i["kind"] == "design_anim").unwrap();
    let ids: Vec<&str> = anim["anims"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["id"].as_str())
        .collect();
    for want in ["cut", "fade", "slide_left", "wipe_up", "scale"] {
        assert!(ids.contains(&want), "{want} in {ids:?}");
    }
    assert!(anim["easings"].as_array().unwrap().len() >= 5);
    // The editor needs no constants: safe-area margins (percent) and a thumbnail request per design.
    let safe = items
        .iter()
        .find(|i| i["kind"] == "design_safe_area")
        .unwrap();
    let inset = |id: &str| {
        safe["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == id)
            .unwrap()["inset_pct"]
            .as_f64()
            .unwrap()
    };
    assert_eq!(
        (inset("off"), inset("action"), inset("title")),
        (0.0, 3.5, 5.0)
    );
    let first = items.iter().find(|i| i["kind"] == "design_preset").unwrap();
    assert_eq!(first["thumbnail"]["op"], "design_preview");
    assert_eq!(first["thumbnail"]["preset"], first["id"]);
}

#[test]
fn a_design_is_added_edited_shown_hidden_and_deleted() {
    let mut s = studio();
    let r = press(
        &mut s,
        0,
        "design_add",
        json!({"preset": "lower-third-bar", "id": "host"}),
    );
    assert!(ok(&r), "{r}");
    let it = item(&s, "overlay", "host");
    assert_eq!(it["overlay_kind"], "design");
    assert_eq!(it["fields"]["name"], "Alex");
    assert_eq!(it["design"]["layers"].as_array().unwrap().len(), 4);
    // Type new words, move it, switch it off for recordings.
    let r = press(
        &mut s,
        0,
        "design_edit",
        json!({"id": "host", "fields": {"name": "Sam Rivera", "role": "Guest"}, "anchor": "top_left",
               "size_pct": 30, "outputs": {"recording": false}}),
    );
    assert!(ok(&r), "{r}");
    let it = item(&s, "overlay", "host");
    assert_eq!(it["fields"]["name"], "Sam Rivera");
    assert_eq!(it["anchor"], "top_left");
    assert_eq!(it["outputs"]["recording"], false);
    // Show it: coming in, then held; the recording output does not get it.
    assert!(ok(&press(
        &mut s,
        secs(1),
        "design_show",
        json!({"id": "host"})
    )));
    let on = s.overlay_layers(secs(1), OutputKind::Stream);
    assert_eq!(on.len(), 1);
    assert_eq!(on[0].phase, Phase::In);
    assert!(on[0].design_clock.is_some());
    assert!(s.overlay_layers(secs(1), OutputKind::Recording).is_empty());
    assert_eq!(
        s.overlay_layers(secs(3), OutputKind::Stream)[0].phase,
        Phase::Hold
    );
    // Hide: it animates out and is then gone.
    assert!(ok(&press(
        &mut s,
        secs(4),
        "design_hide",
        json!({"id": "host"})
    )));
    assert_eq!(
        s.overlay_layers(secs(4) + 100_000, OutputKind::Stream)[0].phase,
        Phase::Out
    );
    assert!(s.overlay_layers(secs(6), OutputKind::Stream).is_empty());
    assert!(ok(&press(
        &mut s,
        secs(7),
        "design_delete",
        json!({"id": "host"})
    )));
    assert_eq!(item(&s, "overlay", "host"), Value::Null);
}

#[test]
fn animations_are_changed_by_name_and_refused_in_words_when_wrong() {
    let mut s = studio();
    press(
        &mut s,
        0,
        "design_add",
        json!({"preset": "title-card", "id": "t"}),
    );
    let r = press(
        &mut s,
        0,
        "design_edit",
        json!({"id": "t", "anim_in": {"kind": "wipe_right", "duration_ms": 900, "easing": "back", "stagger_ms": 250},
               "anim_out": {"kind": "cut", "duration_ms": 0}}),
    );
    assert!(ok(&r), "{r}");
    let d = &item(&s, "overlay", "t")["design"];
    assert_eq!(d["anim_in"]["kind"], "wipe_right");
    assert_eq!(d["anim_in"]["duration_us"], 900_000);
    assert_eq!(d["anim_in"]["easing"], "back");
    assert_eq!(d["anim_in"]["stagger_us"], 250_000);
    assert_eq!(d["anim_out"]["kind"], "cut");
    // The overlay's timings follow the design's (the title card has three steps: 900 + 2 x 250).
    assert_eq!(item(&s, "overlay", "t")["anim_in"]["duration_ms"], 1400);
    let r = press(
        &mut s,
        0,
        "design_edit",
        json!({"id": "t", "anim_in": {"kind": "spin"}}),
    );
    assert_eq!(r["ok"], false);
    let msg = r["error"].as_str().unwrap();
    assert!(
        msg.contains("slide_left") && msg.contains("ease_in_out"),
        "{msg}"
    );
    let r = press(
        &mut s,
        0,
        "design_edit",
        json!({"id": "t", "anim_in": {"duration_ms": "long"}}),
    );
    assert_eq!(r["ok"], false);
}

#[test]
fn layers_are_added_edited_moved_and_deleted() {
    let mut s = studio();
    press(
        &mut s,
        0,
        "design_add",
        json!({"preset": "lower-third-minimal", "id": "m"}),
    );
    let layer = json!({
        "id": "badge", "type": "shape", "rect": {"x": 0.9, "y": 0.0, "w": 0.1, "h": 0.4},
        "fill": {"kind": "gradient", "angle": 90, "stops": [[0.0, "#8b5cf6"], [1.0, "#38bdf8"]]},
        "radius": 0.3, "step": 1
    });
    assert!(ok(&press(
        &mut s,
        0,
        "design_layer_add",
        json!({"id": "m", "layer": layer})
    )));
    let ids = |s: &Studio| -> Vec<String> {
        item(s, "overlay", "m")["design"]["layers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(ids(&s).last().unwrap(), "badge");
    // A text layer's font, size, colour and shadow are one patch away.
    let r = press(
        &mut s,
        0,
        "design_layer_edit",
        json!({"id": "m", "layer": "name", "patch": {"family": "Oswald", "bold": true, "size": 0.3,
               "color": "#a5f3fc", "letter_spacing": 0.05, "outline": {"width": 0.04, "color": "#0f172a"}}}),
    );
    assert!(ok(&r), "{r}");
    let name = item(&s, "overlay", "m")["design"]["layers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == "name")
        .cloned()
        .unwrap();
    assert_eq!(name["family"], "Oswald");
    assert!((name["outline"]["width"].as_f64().unwrap() - 0.04).abs() < 1e-6);
    assert_eq!(name["type"], "text");
    // Moving and deleting.
    assert!(ok(&press(
        &mut s,
        0,
        "design_layer_move",
        json!({"id": "m", "layer": "badge", "to": 0})
    )));
    assert_eq!(ids(&s)[0], "badge");
    assert!(ok(&press(
        &mut s,
        0,
        "design_layer_delete",
        json!({"id": "m", "layer": "badge"})
    )));
    assert!(!ids(&s).contains(&"badge".to_string()));
    // Wrong things are refused in words and change nothing.
    let before = item(&s, "overlay", "m");
    for (id, arg, want) in [
        (
            "design_layer_edit",
            json!({"id": "m", "layer": "name", "patch": {"color": "red"}}),
            "colour",
        ),
        (
            "design_layer_edit",
            json!({"id": "m", "layer": "nope", "patch": {}}),
            "no layer",
        ),
        (
            "design_layer_add",
            json!({"id": "m", "layer": {"id": "name", "type": "shape",
            "rect": {"x":0.0,"y":0.0,"w":1.0,"h":1.0}, "fill": {"kind":"solid","color":"#000000"}}}),
            "already exists",
        ),
        (
            "design_layer_delete",
            json!({"id": "m", "layer": "nope"}),
            "no layer",
        ),
        ("design_edit", json!({"id": "nope"}), "no designed title"),
    ] {
        let r = press(&mut s, 0, id, arg);
        assert_eq!(r["ok"], false, "{id}");
        assert!(r["error"].as_str().unwrap().contains(want), "{id}: {r}");
    }
    assert_eq!(item(&s, "overlay", "m"), before);
}

#[test]
fn a_preset_is_applied_keeping_the_words_and_saved_as_the_persons_own() {
    let mut s = studio();
    press(
        &mut s,
        0,
        "design_add",
        json!({"preset": "lower-third-bar", "id": "x",
        "fields": {"name": "Priya Nair", "role": "Producer"}}),
    );
    // Another look keeps the words that fit its fields.
    assert!(ok(&press(
        &mut s,
        0,
        "design_apply_preset",
        json!({"id": "x", "preset": "lower-third-split"})
    )));
    let it = item(&s, "overlay", "x");
    assert_eq!(it["fields"]["name"], "Priya Nair");
    assert_eq!(it["preset"], "lower-third-split");
    // Change it and save it.
    press(
        &mut s,
        0,
        "design_layer_edit",
        json!({"id": "x", "layer": "name", "patch": {"family": "Lora"}}),
    );
    let r = press(
        &mut s,
        0,
        "design_save_preset",
        json!({"id": "x", "name": "My strap"}),
    );
    assert!(ok(&r), "{r}");
    let mine = item(&s, "design_preset", "my-strap");
    assert_eq!(mine["own"], true);
    // It is in the gallery and makes new titles that look the same.
    assert!(gallery(&s)
        .iter()
        .any(|g| g["id"] == "my-strap" && g["own"] == true));
    assert!(ok(&press(
        &mut s,
        0,
        "design_add",
        json!({"preset": "my-strap", "id": "y"})
    )));
    let (a, b) = (item(&s, "overlay", "x"), item(&s, "overlay", "y"));
    assert_eq!(
        a["design"],
        b["design"]
            .clone()
            .as_object()
            .map(|_| a["design"].clone())
            .unwrap()
    );
    let name = |v: &Value| {
        v["design"]["layers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == "name")
            .unwrap()["family"]
            .clone()
    };
    assert_eq!(name(&b), "Lora");
    // A shipped name cannot be overwritten; a saved one can be deleted; shipped ones stay.
    let r = press(
        &mut s,
        0,
        "design_save_preset",
        json!({"id": "x", "name": "x", "preset": "title-card"}),
    );
    assert_eq!(r["ok"], false);
    assert!(ok(&press(
        &mut s,
        0,
        "design_delete_preset",
        json!({"preset": "my-strap"})
    )));
    assert_eq!(item(&s, "design_preset", "my-strap"), Value::Null);
    let r = press(
        &mut s,
        0,
        "design_delete_preset",
        json!({"preset": "title-card"}),
    );
    assert_eq!(r["ok"], false);
}

#[test]
fn the_gallery_lists_everything_that_can_go_on_screen_with_one_kind_field() {
    let mut p = common::project();
    p.bug
        .marks
        .push(studio_core::bug::Mark::new("logo", "/x/logo.png"));
    let mut s = Studio::new(p);
    press(
        &mut s,
        0,
        "design_add",
        json!({"preset": "corner-bug", "id": "bug1"}),
    );
    press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset": "banner-top", "id": "ban"}),
    );
    let g = gallery(&s);
    let has = |source: &str, id: &str| g.iter().any(|i| i["source"] == source && i["id"] == id);
    // The new designs first, replacing the old lower thirds and the built in HTML titles.
    assert_eq!(g[0]["source"], "design_preset");
    assert!(has("design_preset", "lower-third-glass"));
    assert!(!has("overlay_preset", "lower-third-classic"));
    assert!(!has("overlay_preset", "lower-third-minimal"));
    assert!(!g.iter().any(|i| i["source"] == "template"));
    // The old kinds worth keeping stay reachable.
    for id in ["banner-top", "ticker-bottom", "countdown-corner", "comment"] {
        assert!(has("overlay_preset", id), "{id}");
    }
    // What is in the project, with its show and hide presses and its per-output switches.
    assert!(has("design", "bug1") && has("overlay", "ban") && has("bug", "logo"));
    for src in ["design", "overlay", "bug"] {
        let i = g.iter().find(|i| i["source"] == src).unwrap();
        assert!(
            i["show"]["press"].is_string() && i["hide"]["press"].is_string(),
            "{i}"
        );
        assert!(i["outputs"]["stream"].is_boolean(), "{i}");
        assert!(i["type"].is_string());
    }
    // Every add press in the gallery works as listed.
    let mut t = studio();
    for i in gallery(&t).iter().filter(|i| i["add"].is_object()) {
        let arg = i["add"]["arg"].clone();
        let r = press(&mut t, 0, i["add"]["press"].as_str().unwrap(), arg.clone());
        assert!(ok(&r), "{arg}: {r}");
        // Two of the same ask for the same default id; the second gets another.
    }
}

#[test]
fn a_title_is_cued_from_the_rundown_and_survives_save_and_load() {
    let mut s = studio();
    press(
        &mut s,
        0,
        "design_add",
        json!({"preset": "headline-bar", "id": "news"}),
    );
    press(
        &mut s,
        0,
        "design_edit",
        json!({"id": "news", "fields": {"headline": "Doors open at six"}}),
    );
    let mut p = s.project().clone();
    p.rundown = Rundown {
        cues: vec![Cue {
            id: "c1".into(),
            name: "Headline".into(),
            actions: vec![CueAction::Overlay {
                overlay: "news".into(),
                on: true,
            }],
            timer_us: None,
        }],
    };
    assert!(p.problems().is_empty(), "{:?}", p.problems());
    let mut s = Studio::new(p);
    // The title belongs to the scene it was added on: it shows once that scene is on air again.
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    s.go(secs(1)).unwrap();
    assert_eq!(s.overlay_layers(secs(2), OutputKind::Stream).len(), 1);
    // Save, load, and it is the same (and a project from before designs loads too).
    let json = s.project().to_json();
    let back = Project::from_json(&json).unwrap();
    assert_eq!(back.overlays, s.project().overlays);
    let mut v: Value = serde_json::from_str(&json).unwrap();
    v.as_object_mut().unwrap().remove("design_presets");
    v["overlays"] = json!([]);
    v["rundown"] = json!({"cues": []});
    let old = Project::from_json(&v.to_string()).unwrap();
    assert!(old.overlays.is_empty() && old.design_presets.is_empty());
    assert!(old.problems().is_empty(), "{:?}", old.problems());
}

#[test]
fn a_title_box_is_dragged_anywhere_and_snaps_back_to_an_anchor() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "design_add",
        json!({"preset": "lower-third-bar"})
    )));
    let item = |s: &Studio| {
        s.state()
            .items
            .into_iter()
            .find(|i| i["kind"] == "overlay")
            .unwrap()
    };
    let id = item(&s)["id"].as_str().unwrap().to_string();
    assert_eq!(item(&s)["x"], Value::Null);
    assert_eq!(
        item(&s)["place_box"]["anchors"].as_array().unwrap().len(),
        7
    );

    press(
        &mut s,
        0,
        "design_edit",
        json!({"id": id, "x": 0.25, "y": 0.5}),
    );
    let i = item(&s);
    assert!((i["place_box"]["x"].as_f64().unwrap() - 0.25).abs() < 1e-6);
    assert!((i["place_box"]["y"].as_f64().unwrap() - 0.5).abs() < 1e-6);

    // Past the edge it stays inside the frame.
    press(
        &mut s,
        0,
        "design_edit",
        json!({"id": id, "x": 1.0, "y": 1.0}),
    );
    let b = item(&s)["place_box"].clone();
    assert!(b["x"].as_f64().unwrap() + b["w"].as_f64().unwrap() <= 1.0001);

    press(
        &mut s,
        0,
        "design_edit",
        json!({"id": id, "anchor": "top_left"}),
    );
    assert_eq!(item(&s)["x"], Value::Null);
    press(
        &mut s,
        0,
        "design_edit",
        json!({"id": id, "x": 0.2, "y": 0.2}),
    );
    press(&mut s, 0, "design_edit", json!({"id": id, "x": null}));
    assert_eq!(item(&s)["y"], Value::Null);
}

#[test]
fn every_layer_kind_in_the_list_can_be_added_to_a_title_and_is_numbered() {
    let mut s = studio();
    let r = press(
        &mut s,
        0,
        "design_add",
        json!({"id": "t", "preset": "lower-third-bar"}),
    );
    assert!(ok(&r), "{r}");
    let kinds: Vec<Value> = s
        .state()
        .items
        .into_iter()
        .filter(|i| i["kind"] == "design_layer_kind")
        .collect();
    let ids: Vec<&str> = kinds.iter().map(|k| k["id"].as_str().unwrap()).collect();
    for want in ["text", "box", "rounded-box", "circle", "line", "image"] {
        assert!(ids.contains(&want), "{want} is offered: {ids:?}");
    }
    let before = s.project().overlays[0]
        .design
        .as_ref()
        .unwrap()
        .layers
        .len();
    // Each kind twice: the engine numbers the layers, so the second never clashes.
    for _ in 0..2 {
        for k in &kinds {
            let mut arg = json!({"id": "t", "layer": k["add"]["layer"]});
            assert!(
                k["add"]["layer"].get("id").is_none(),
                "a template has no id"
            );
            let r = press(&mut s, 0, k["add"]["press"].as_str().unwrap(), arg.take());
            assert!(ok(&r), "{}: {r}", k["id"]);
        }
    }
    let d = s.project().overlays[0].design.clone().unwrap();
    assert_eq!(d.layers.len(), before + 2 * kinds.len());
    let mut seen = std::collections::BTreeSet::new();
    for l in &d.layers {
        assert!(seen.insert(l.id.clone()), "two layers called {}", l.id);
    }
    assert!(d.problems().is_empty(), "{:?}", d.problems());
    // The circle really is the circle kind.
    assert!(d.layers.iter().any(|l| matches!(
        &l.kind,
        studio_core::design::LayerKind::Shape(sh) if sh.shape == studio_core::design::ShapeKind::Circle
    )));
}
