//! The chroma key presses the Studio page sends, driving a real engine and compositor.

use serde_json::json;
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, Fps};
use studio_video::engine::Engine;
use studio_video::gpu_for_tests;
use studio_video::program::Program;
use studio_video::sources::ColorSource;

const W: u32 = 64;
const H: u32 = 36;
const RED: [u8; 4] = [200, 20, 20, 255];
const SCREEN: [u8; 4] = [20, 210, 40, 255];

fn engine() -> Option<Engine> {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    for id in ["bg", "cam"] {
        p.sources.push(Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
    }
    // Two scenes with the same layer layout, to check presses are per scene.
    for s in ["a", "b"] {
        p.scenes.push(Scene {
            id: s.into(),
            name: s.into(),
            layers: vec![Layer::full("bg"), Layer::full("cam")],
        });
    }
    let mut e = Engine::new(Studio::new(p), Program::new(gpu_for_tests()?, W, H));
    e.add_source("bg", Box::new(ColorSource::new(W, H, RED)));
    e.add_source("cam", Box::new(ColorSource::new(W, H, SCREEN)));
    e.studio.switch(0, "a", None, Origin::Manual).unwrap();
    Some(e)
}

fn centre(e: &mut Engine, t: u64) -> [u8; 4] {
    e.tick(t).unwrap().live.pixel(32, 18)
}

#[test]
fn the_state_the_page_reads_has_every_field_with_its_default() {
    let Some(e) = engine() else { return };
    let s = e.chroma_state("a", 1);
    assert_eq!(s["on"], false);
    assert_eq!(s["keyer"], "builtin");
    assert_eq!(s["color"], json!([0, 255, 0]));
    for k in [
        "similarity",
        "smoothness",
        "despill",
        "erode",
        "feather",
        "garbage",
        "holdout",
        "lightWrap",
        "wrapRadius",
    ] {
        assert!(s.get(k).is_some(), "missing {k}");
    }
    assert_eq!(s["holdout"], json!([-1.0, -1.0, -1.0, -1.0]));
    let k = e.keyers_state();
    assert_eq!(k["builtin"]["available"], true);
    assert_eq!(k["neural"]["available"], false);
    assert!(k["neural"]["why"].is_string());
    assert_eq!(k["external"]["available"], false);
}

#[test]
fn pick_then_on_keys_the_screen_out_of_the_program() {
    let Some(mut e) = engine() else { return };
    assert_eq!(
        centre(&mut e, 0),
        SCREEN,
        "unkeyed the screen covers the background"
    );
    // The screen is not pure green, so the preset would leave it; pick its colour from the layer.
    e.chroma_press(
        "chroma_pick",
        &json!({"scene": "a", "index": 1, "x": 0.5, "y": 0.5}),
    )
    .unwrap();
    assert_eq!(e.chroma_state("a", 1)["color"], json!([20, 210, 40]));
    e.chroma_press(
        "chroma_set",
        &json!({"scene": "a", "index": 1, "patch": {"similarity": 0.1, "smoothness": 0.2}}),
    )
    .unwrap();
    e.chroma_press("chroma_on", &json!({"scene": "a", "index": 1, "on": true}))
        .unwrap();
    assert_eq!(centre(&mut e, ms(40)), RED, "the background shows through");
    e.chroma_press("chroma_on", &json!({"scene": "a", "index": 1, "on": false}))
        .unwrap();
    assert_eq!(centre(&mut e, ms(80)), SCREEN);
}

#[test]
fn presses_are_per_scene_and_parameters_are_clamped() {
    let Some(mut e) = engine() else { return };
    e.chroma_press("chroma_set", &json!({"scene": "a", "index": 1, "patch": {"similarity": 9, "erode": 99, "lightWrap": -3, "wrapRadius": 0, "garbage": [0.2, 0.2, 0.8, 0.8], "color": [10, 20, 300]}})).unwrap();
    let s = e.chroma_state("a", 1);
    assert!((s["similarity"].as_f64().unwrap() - 0.6).abs() < 1e-6);
    assert_eq!(s["erode"], 6);
    assert_eq!(s["lightWrap"], 0.0);
    assert_eq!(s["wrapRadius"], 1);
    assert_eq!(s["color"], json!([10, 20, 255]));
    assert_eq!(e.chroma_state("b", 1)["erode"], 0, "scene b is untouched");
    e.chroma_press(
        "chroma_preset",
        &json!({"scene": "b", "index": 1, "preset": "blue"}),
    )
    .unwrap();
    let b = e.chroma_state("b", 1);
    assert_eq!(b["color"], json!([0, 0, 255]));
    assert_eq!(b["on"], true, "choosing a preset turns the key on");
}

#[test]
fn bad_presses_are_refused_with_a_reason() {
    let Some(mut e) = engine() else { return };
    assert!(e
        .chroma_press(
            "chroma_preset",
            &json!({"scene": "a", "index": 1, "preset": "pink"})
        )
        .is_err());
    assert!(e.chroma_press("chroma_on", &json!({"index": 1})).is_err());
    assert!(e
        .chroma_press(
            "chroma_keyer",
            &json!({"scene": "a", "index": 1, "keyer": "neural"})
        )
        .is_err());
    assert!(
        e.chroma_press(
            "chroma_keyer",
            &json!({"scene": "a", "index": 1, "keyer": "external"})
        )
        .is_err(),
        "no program set yet"
    );
    assert!(e
        .chroma_press(
            "chroma_pick",
            &json!({"scene": "a", "index": 7, "x": 0.1, "y": 0.1})
        )
        .is_err());
    assert!(e
        .chroma_press("chroma_nonsense", &json!({"scene": "a", "index": 1}))
        .is_err());
    assert!(e
        .chroma_press(
            "chroma_external",
            &json!({"program": "definitely-not-a-program-snapeye"})
        )
        .is_err());
    assert_eq!(e.keyers_state()["external"]["available"], false);
}

#[test]
fn an_external_keyer_chosen_by_press_keys_the_layers_source() {
    let Some(mut e) = engine() else { return };
    let prog = env!("CARGO_BIN_EXE_studio-test-keyer");
    e.chroma_press("chroma_external", &json!({"program": prog}))
        .unwrap();
    assert_eq!(e.keyers_state()["external"]["command"], prog);
    e.chroma_press("chroma_on", &json!({"scene": "a", "index": 1}))
        .unwrap();
    e.chroma_press(
        "chroma_keyer",
        &json!({"scene": "a", "index": 1, "keyer": "external"}),
    )
    .unwrap();
    // The reference keyer removes pixels where green dominates, which is our screen colour.
    assert_eq!(centre(&mut e, 0), RED);
    assert_eq!(e.chroma_state("a", 1)["keyer"], "external");
}

#[test]
fn the_surface_helpers_emit_items_and_route_presses() {
    let Some(mut e) = engine() else { return };
    let items = e.chroma_items();
    // Two scenes with two layers, plus the keyers entry.
    assert_eq!(items.len(), 5);
    assert_eq!(items[0]["kind"], "layer");
    assert_eq!(items[3]["scene"], "b");
    assert_eq!(items[3]["index"], 1);
    assert_eq!(items[4]["kind"], "keyers");
    assert!(
        e.chroma_surface_press("take", None).is_none(),
        "not a chroma press"
    );
    e.chroma_surface_press("chroma_on", Some(&json!({"scene": "a", "index": 1})))
        .unwrap()
        .unwrap();
    assert_eq!(e.chroma_items()[1]["chroma"]["on"], true);
    assert!(e.chroma_surface_press("chroma_on", None).unwrap().is_err());
}
