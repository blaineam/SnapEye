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
