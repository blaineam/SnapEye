//! The live preview of a designed title: an editor sends its draft and gets a picture back, without
//! the engine running.

use serde_json::json;
use studio_host::{design_preview, handle, HostConfig, StudioState};

fn changed(f: &studio_video::frame::Frame, bg: [u8; 3]) -> usize {
    f.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3] != bg)
        .count()
}

#[test]
fn a_preset_is_drawn_in_each_moment_and_the_words_follow_the_fields() {
    let bg = [43, 47, 58];
    let draw = |v: serde_json::Value| design_preview(&v).unwrap();
    let held = draw(json!({"preset": "lower-third-bar", "width": 640}));
    assert_eq!((held.width, held.height), (640, 360));
    assert!(changed(&held, bg) > 2_000);
    let start =
        draw(json!({"preset": "lower-third-bar", "width": 640, "moment": "in", "at_ms": 0}));
    let part =
        draw(json!({"preset": "lower-third-bar", "width": 640, "moment": "in", "at_ms": 200}));
    let gone =
        draw(json!({"preset": "lower-third-bar", "width": 640, "moment": "out", "at_ms": 10_000}));
    assert!(changed(&start, bg) < changed(&held, bg) / 4);
    assert!(part.rgba != start.rgba && part.rgba != held.rgba);
    assert!(changed(&gone, bg) < changed(&held, bg) / 4);
    // New words change the picture.
    let other =
        draw(json!({"preset": "lower-third-bar", "width": 640, "fields": {"name": "Priya Nair"}}));
    assert_ne!(other.rgba, held.rgba);
    // The background colour is the editor's to choose.
    let white = draw(json!({"preset": "corner-bug", "width": 320, "bg": "#ffffff"}));
    assert_eq!(&white.rgba[..3], &[255, 255, 255]);
}

#[test]
fn an_unsaved_draft_is_drawn_and_mistakes_are_said_in_words() {
    let o = studio_core::overlay::Overlay::from_design_preset("title-card", "d", "d").unwrap();
    let s = StudioState::new(HostConfig::default());
    let r = handle(
        &s,
        &json!({"op": "design_preview", "overlay": o, "width": 480}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert!(r["png"]
        .as_str()
        .unwrap()
        .starts_with("data:image/png;base64,"));
    for (req, want) in [
        (json!({"op": "design_preview"}), "overlay"),
        (
            json!({"op": "design_preview", "preset": "nope"}),
            "no design called",
        ),
        (
            json!({"op": "design_preview", "preset": "title-card", "moment": "later"}),
            "in, hold or out",
        ),
        (
            json!({"op": "design_preview", "preset": "title-card", "bg": "grey"}),
            "colour",
        ),
    ] {
        let r = handle(&s, &req);
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains(want), "{r}");
    }
}
