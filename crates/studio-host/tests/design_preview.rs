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

// ---- any overlay kind, and the state item sent as it is (design/STUDIO-POLISH.md 2.4) ----

fn press(s: &StudioState, id: &str, arg: serde_json::Value) {
    let r = handle(s, &json!({"op": "press", "id": id, "arg": arg}));
    assert_eq!(r["ok"], true, "{id}: {}", r["error"]);
}

/// The overlay's state item, exactly as the engine reports it.
fn state_item(s: &StudioState, id: &str) -> serde_json::Value {
    let st = handle(s, &json!({"op": "state"}));
    st["state"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "overlay" && i["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no overlay item '{id}'"))
}

fn alphas(f: &studio_video::frame::Frame) -> (usize, usize) {
    let px = f.rgba.as_chunks::<4>().0;
    (
        px.iter().filter(|p| p[3] >= 200).count(),
        px.iter().filter(|p| p[3] == 0).count(),
    )
}

#[test]
fn every_overlay_kind_is_drawn_from_its_state_item_unchanged() {
    let s = StudioState::default();
    for preset in [
        "lower-third-classic",
        "banner-top",
        "ticker-bottom",
        "countdown-corner",
        "social-handle",
        "comment",
    ] {
        let id = format!("o-{preset}");
        press(&s, "overlay_add", json!({"preset": preset, "id": id}));
        if preset == "ticker-bottom" {
            press(
                &s,
                "overlay_edit",
                json!({"id": id, "ticker": {"items": ["Doors open at six", "Welcome"], "speed_pct": 12, "direction": "left"}}),
            );
        }
        let item = state_item(&s, &id);
        // It is the state item: its own kind is "overlay", and its times are in milliseconds.
        assert_eq!(item["kind"], "overlay", "{item}");
        assert!(item["overlay_kind"].is_string(), "{item}");
        assert!(item["anim_in"]["duration_ms"].is_number(), "{item}");
        let f = design_preview(&json!({"overlay": item, "width": 640, "bg": "none"}))
            .unwrap_or_else(|e| panic!("{preset}: {e}"));
        assert_eq!((f.width, f.height), (640, 360), "{preset}");
        let (solid, clear) = alphas(&f);
        assert!(
            solid > 0 && clear > 0,
            "{preset}: {solid} solid, {clear} clear"
        );
        // The wire op answers the same request with a PNG.
        let r = handle(
            &s,
            &json!({"op": "design_preview", "overlay": item, "width": 320, "bg": "none", "moment": "in", "at_ms": 100}),
        );
        assert_eq!(r["ok"], true, "{preset}: {r}");
        assert_eq!(
            (r["width"].as_u64(), r["height"].as_u64()),
            (Some(320), Some(180))
        );
    }
}

#[test]
fn the_stored_form_draws_the_same_picture_as_the_state_item() {
    let s = StudioState::default();
    press(
        &s,
        "overlay_add",
        json!({"preset": "banner-top", "id": "b"}),
    );
    let item = state_item(&s, "b");
    let stored = studio_core::overlay::Overlay::from_preset("banner-top", "b", "Banner").unwrap();
    let stored = serde_json::to_value(&stored).unwrap();
    assert!(stored["anim_in"]["duration_us"].is_number() && stored.get("overlay_kind").is_none());
    for moment in ["in", "hold", "out"] {
        let a = design_preview(
            &json!({"overlay": item, "width": 480, "bg": "none", "moment": moment, "at_ms": 150}),
        )
        .unwrap();
        let b = design_preview(
            &json!({"overlay": stored, "width": 480, "bg": "none", "moment": moment, "at_ms": 150}),
        )
        .unwrap();
        assert!(a.rgba == b.rgba, "{moment}: the two forms differ");
    }
    // Over a colour the picture is opaque, as for a design.
    let on = design_preview(&json!({"overlay": item, "width": 480, "bg": "#2b2f3a"})).unwrap();
    assert!(on.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    assert_eq!(&on.rgba[..3], &[43, 47, 58]);
}

#[test]
fn a_local_edit_changes_the_picture_and_nothing_in_the_engine() {
    let s = StudioState::default();
    press(
        &s,
        "overlay_add",
        json!({"preset": "banner-top", "id": "b"}),
    );
    let before = state_item(&s, "b");
    let was = design_preview(&json!({"overlay": before, "width": 640, "bg": "none"})).unwrap();
    let mut draft = before.clone();
    draft["fields"]["text"] = json!("Back in five minutes, everyone");
    let now = design_preview(&json!({"overlay": draft, "width": 640, "bg": "none"})).unwrap();
    assert!(was.rgba != now.rgba, "new words did not change the picture");
    // A look and a time on air edited locally are read from the state item's own names.
    draft["bg_color"] = json!("#aa2244");
    draft["hold_ms"] = json!(0);
    draft["anim_in"] = json!({"kind": "none", "duration_ms": 0});
    let look = design_preview(&json!({"overlay": draft, "width": 640, "bg": "none"})).unwrap();
    assert!(
        look.rgba != now.rgba,
        "a new background colour did not change the picture"
    );
    let after = state_item(&s, "b");
    assert_eq!(after, before, "a preview changed the engine's state");
    assert_eq!(after["on"], false);
    assert_eq!(after["fields"]["text"], before["fields"]["text"]);
}

#[test]
fn the_hold_moment_moves_a_ticker_and_runs_a_countdown() {
    let s = StudioState::default();
    press(
        &s,
        "overlay_add",
        json!({"preset": "ticker-bottom", "id": "t"}),
    );
    press(
        &s,
        "overlay_edit",
        json!({"id": "t", "ticker": {"items": ["Doors open at six", "Welcome to the show"], "speed_pct": 12, "direction": "left"}}),
    );
    let item = state_item(&s, "t");
    let at = |ms: u64| {
        design_preview(
            &json!({"overlay": item, "width": 640, "bg": "none", "moment": "hold", "at_ms": ms}),
        )
        .unwrap()
    };
    assert!(at(0).rgba != at(2000).rgba, "the ticker did not move");
    press(
        &s,
        "overlay_add",
        json!({"preset": "countdown-corner", "id": "c"}),
    );
    let item = state_item(&s, "c");
    let at = |ms: u64| {
        design_preview(
            &json!({"overlay": item, "width": 640, "bg": "none", "moment": "hold", "at_ms": ms}),
        )
        .unwrap()
    };
    assert!(at(0).rgba != at(30_000).rgba, "the countdown did not run");
}

#[test]
fn a_picture_overlay_with_no_file_is_refused_in_words() {
    let s = StudioState::default();
    press(
        &s,
        "overlay_add",
        json!({"preset": "image-corner", "id": "p"}),
    );
    // It is added before its picture is chosen (the editor has the "Choose a picture" button).
    let item = state_item(&s, "p");
    assert!(item["image"].is_null(), "{item}");
    let r = handle(
        &s,
        &json!({"op": "design_preview", "overlay": item, "bg": "none"}),
    );
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(r["error"], "choose a picture first");
    // Until it has one it cannot go on air, and says why.
    let r = handle(
        &s,
        &json!({"op": "press", "id": "overlay_show", "arg": {"id": "p"}}),
    );
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(r["error"], "choose a picture first");
    assert_eq!(state_item(&s, "p")["on"], false);
    // With a picture chosen it is shown like any other overlay.
    press(
        &s,
        "overlay_edit",
        json!({"id": "p", "image": "/pictures/logo.png"}),
    );
    press(&s, "overlay_show", json!({"id": "p"}));
    assert_eq!(state_item(&s, "p")["on"], true);
    // A draft that breaks a rule answers with that rule.
    press(
        &s,
        "overlay_add",
        json!({"preset": "banner-top", "id": "b"}),
    );
    let mut item = state_item(&s, "b");
    item["size_pct"] = json!(400);
    let r = handle(&s, &json!({"op": "design_preview", "overlay": item}));
    assert_eq!(r["ok"], false, "{r}");
    assert!(
        r["error"].as_str().unwrap().contains("size is 1 to 100"),
        "{r}"
    );
}

#[test]
fn a_designed_titles_draft_previews_with_every_movement_its_design_can_have() {
    // The editor writes a pending "Comes in" / "Goes out" choice into the design only: the design has
    // more movements than the plain overlay field at the top level takes.
    let s = StudioState::default();
    press(
        &s,
        "design_add",
        json!({"preset": "lower-third-bar", "id": "t"}),
    );
    let item = state_item(&s, "t");
    for (kind, label) in studio_core::design::ANIM_KINDS {
        for key in ["anim_in", "anim_out"] {
            let mut draft = item.clone();
            draft["design"][key]["kind"] = serde_json::to_value(kind).unwrap();
            let moment = if key == "anim_in" { "in" } else { "out" };
            let r = handle(
                &s,
                &json!({"op": "design_preview", "overlay": draft, "width": 320, "bg": "none", "moment": moment, "at_ms": 100}),
            );
            assert_eq!(r["ok"], true, "{label} as {key}: {r}");
        }
    }
    // The same kind in the top-level field is not one the stored overlay knows: it is refused in
    // words, which is why the editor leaves that field as the engine gave it.
    let mut draft = item.clone();
    draft["anim_in"] = json!({"kind": "wipe_left", "duration_ms": 400});
    let r = handle(
        &s,
        &json!({"op": "design_preview", "overlay": draft, "width": 320}),
    );
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("the overlay"), "{r}");
}
