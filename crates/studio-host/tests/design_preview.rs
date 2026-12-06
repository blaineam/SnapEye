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
    // Words no font here can draw are reported; with a font, or in Latin, nothing is.
    assert_eq!(r["no_cjk_font"], false, "{}", r["no_cjk_font"]);
    let r = handle(
        &s,
        &json!({"op": "design_preview", "overlay": o, "width": 480, "fields": {"title": "欢迎"}}),
    );
    assert_eq!(
        r["no_cjk_font"],
        studio_video::fonts::lacks_cjk("欢迎"),
        "{}",
        r["no_cjk_font"]
    );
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

#[test]
fn a_transparent_preview_has_the_titles_own_alpha_and_safe_area_moves_it() {
    let draw = |v: serde_json::Value| design_preview(&v).unwrap();
    let t = draw(json!({"preset": "lower-third-bar", "width": 640, "bg": "none"}));
    let px = t.rgba.as_chunks::<4>().0;
    let opaque = px.iter().filter(|p| p[3] == 255).count();
    let clear = px.iter().filter(|p| p[3] == 0).count();
    assert!(
        opaque > 2_000 && clear > px.len() / 2,
        "{opaque} opaque, {clear} clear"
    );
    // Over a colour it is the same picture the title makes there: blend the alpha one back.
    let on = draw(json!({"preset": "lower-third-bar", "width": 640, "bg": "#2b2f3a"}));
    for (a, b) in px.iter().zip(on.rgba.as_chunks::<4>().0) {
        let al = f32::from(a[3]) / 255.0;
        for k in 0..3 {
            let want = f32::from(a[k]) * al + [43.0, 47.0, 58.0][k] * (1.0 - al);
            assert!((want - f32::from(b[k])).abs() <= 6.0, "{want} vs {}", b[k]);
        }
    }
    assert_eq!(
        draw(json!({"preset": "corner-bug", "width": 320, "bg": "#00000000"})).rgba[3],
        0
    );
    // The project's safe area pulls the title in from the edge, as it is on air.
    let first_col = |f: &studio_video::frame::Frame| {
        (0..f.width)
            .find(|&x| (0..f.height).any(|y| f.rgba[((y * f.width + x) * 4 + 3) as usize] > 0))
            .unwrap()
    };
    let off =
        draw(json!({"preset": "lower-third-bar", "width": 640, "bg": "none", "safe_area": "off"}));
    let title = draw(
        json!({"preset": "lower-third-bar", "width": 640, "bg": "none", "safe_area": "title"}),
    );
    assert!(
        first_col(&title) > first_col(&off),
        "{} vs {}",
        first_col(&title),
        first_col(&off)
    );
    let r = design_preview(&json!({"preset": "title-card", "safe_area": "wide"}));
    assert!(r.unwrap_err().contains("off, action or title"));
}
