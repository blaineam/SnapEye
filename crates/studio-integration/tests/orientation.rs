//! Turning, mirroring and cropping a source's picture through the protocol.

mod common;

use serde_json::{json, Value};
use studio_core::project::Project;
use studio_core::studio::Studio;
use studio_core::ui::{dispatch, Surface};

fn press(s: &mut Studio, id: &str, arg: Value) -> Value {
    dispatch(s, 0, &json!({"op":"press","id":id,"arg":arg}))
}

fn item(s: &Studio, source: &str) -> Value {
    s.state()
        .items
        .into_iter()
        .find(|i| i["kind"] == "source_orient" && i["id"] == source)
        .expect("every source has an orientation item")
}

#[test]
fn a_source_is_turned_mirrored_and_cropped_and_it_is_saved_with_the_project() {
    let p: Project = common::project();
    let cam = p.sources[0].id.clone();
    let mut s = Studio::new(p);
    assert_eq!(item(&s, &cam)["turn_deg"], 0.0);

    assert_eq!(
        press(
            &mut s,
            "source_orient",
            json!({"source": cam, "turn_by": 90})
        )["ok"],
        true
    );
    assert_eq!(
        press(
            &mut s,
            "source_orient",
            json!({"source": cam, "turn_by": 90})
        )["ok"],
        true
    );
    assert_eq!(item(&s, &cam)["turn_deg"], 180.0);
    press(
        &mut s,
        "source_orient",
        json!({"source": cam, "turn_by": -270}),
    );
    assert_eq!(
        item(&s, &cam)["turn_deg"],
        270.0,
        "turns wrap into 0 to 360"
    );
    press(
        &mut s,
        "source_orient",
        json!({"source": cam, "turn_deg": 12.5, "mirror": "toggle"}),
    );
    let i = item(&s, &cam);
    assert_eq!(
        (i["turn_deg"].as_f64(), i["mirror"].as_bool()),
        (Some(12.5), Some(true))
    );
    press(
        &mut s,
        "source_orient",
        json!({"source": cam, "crop": {"left": 0.1, "bottom": 0.2}}),
    );
    let i = item(&s, &cam);
    assert!((i["crop"]["left"].as_f64().unwrap() - 0.1).abs() < 1e-6);
    assert!((i["crop"]["bottom"].as_f64().unwrap() - 0.2).abs() < 1e-6);
    assert_eq!(i["crop"]["top"], 0.0);

    let saved = serde_json::to_string(&s.project()).unwrap();
    let back: Project = serde_json::from_str(&saved).unwrap();
    assert_eq!(back.orientations[&cam].turn_deg, 12.5);
    assert!(back.orientations[&cam].mirror);

    // Put right again: the project is as it was and carries nothing.
    press(
        &mut s,
        "source_orient",
        json!({"source": cam, "reset": true}),
    );
    assert!(s.project().orientations.is_empty());
    let saved = serde_json::to_string(&s.project()).unwrap();
    assert!(!saved.contains("orientations"));
}

#[test]
fn a_crop_that_leaves_nothing_and_an_unknown_source_are_refused() {
    let p = common::project();
    let cam = p.sources[0].id.clone();
    let mut s = Studio::new(p);
    let r = press(
        &mut s,
        "source_orient",
        json!({"source": cam, "crop": {"left": 0.6, "right": 0.6}}),
    );
    assert_ne!(r["ok"], true);
    assert!(s.project().orientations.is_empty());
    let r = press(
        &mut s,
        "source_orient",
        json!({"source": "nope", "turn_by": 90}),
    );
    assert_ne!(r["ok"], true);
}

fn items(s: &Studio) -> Vec<Value> {
    s.state()
        .items
        .into_iter()
        .filter(|i| i["kind"] == "source_orient")
        .collect()
}

#[test]
fn the_item_says_what_the_source_is_where_it_is_used_and_whether_it_can_be_framed() {
    let mut p = common::project();
    // What `source_add {scene: true}` leaves behind for a multi-tile scene: a source with the scene's id that no scene shows.
    p.sources.push(studio_core::scene::Source {
        id: "two-up".into(),
        name: "Two-up".into(),
        kind: studio_core::scene::SourceKind::Phone {
            peer: String::new(),
        },
    });
    p.scenes.push(studio_core::scene::Scene {
        id: "two-up".into(),
        name: "Two-up".into(),
        layers: vec![
            studio_core::scene::Layer::full("c1"),
            studio_core::scene::Layer::full("c2"),
        ],
    });
    // A camera made with `scene: true`: its own scene shows it.
    p.sources.push(studio_core::scene::Source {
        id: "desk".into(),
        name: "Desk".into(),
        kind: studio_core::scene::SourceKind::Camera {
            device: "desk".into(),
        },
    });
    p.scenes.push(studio_core::scene::Scene {
        id: "desk".into(),
        name: "Desk".into(),
        layers: vec![studio_core::scene::Layer::full("desk")],
    });
    p.sources.push(studio_core::scene::Source {
        id: "words".into(),
        name: "Words".into(),
        kind: studio_core::scene::SourceKind::Text { text: "Hi".into() },
    });
    p.add_builtin_scenes();
    let mut s = Studio::new(p);
    dispatch(&mut s, 0, &json!({"op": "press", "id": "preview:cam1"}));

    let c1 = item(&s, "c1");
    assert_eq!(c1["source_kind"], "camera");
    assert_eq!(c1["adjustable"], true);
    let used: Vec<&str> = c1["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        used,
        ["cam1", "two-up"],
        "every scene that shows it, project order"
    );
    assert_eq!(c1["next"], true);
    // False and empty are left out of every poll; a client reads a missing one as such.
    assert!(item(&s, "c2").get("next").is_none());
    assert!(c1.get("on_air").is_none_or(|v| v.is_boolean()));

    let placeholder = item(&s, "two-up");
    // A source that cannot be framed says only that (the slim poll's byte budget).
    assert!(placeholder.get("source_kind").is_none() && placeholder.get("scenes").is_none());
    assert_eq!(
        placeholder["adjustable"], false,
        "a scene's leftover placeholder is not offered"
    );
    assert_eq!(
        item(&s, "desk")["adjustable"],
        true,
        "a camera in its own scene is"
    );
    assert_eq!(
        item(&s, "words")["adjustable"],
        false,
        "text is not a picture to frame"
    );
    for id in ["pause_card", "visualizer"] {
        let i = items(&s)
            .into_iter()
            .find(|i| i["id"] == id)
            .expect("a built-in source");
        assert_eq!(i["adjustable"], false, "{id} is drawn by the engine");
    }
}
