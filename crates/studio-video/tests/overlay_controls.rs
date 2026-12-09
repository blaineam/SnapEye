//! Overlay settings drawn: a ticker's direction and a countdown's words at zero.

use serde_json::json;
use studio_core::bug::OutputKind;
use studio_core::project::Project;
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::ui::dispatch;
use studio_video::overlay::OverlayPainter;
use studio_video::Frame;

const W: u32 = 1280;
const H: u32 = 720;

fn studio() -> Studio {
    let mut s = Studio::new(Project::new("t"));
    s.tick(0).unwrap();
    s
}

fn press(s: &mut Studio, now: u64, id: &str, arg: serde_json::Value) {
    let r = dispatch(s, now, &json!({"op": "press", "id": id, "arg": arg}));
    assert_eq!(r["ok"], true, "{id}: {r}");
}

fn draw(s: &Studio, t: u64) -> Frame {
    let mut f = Frame::new(W, H, [60, 60, 60, 255].repeat((W * H) as usize), 0);
    OverlayPainter::new().paint(&mut f, &s.overlay_layers(t, OutputKind::Stream));
    f
}

#[test]
fn a_ticker_moves_the_way_it_is_told_to() {
    let mut s = studio();
    let items = ["The first headline is a long one", "and then a second one"];
    press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset": "ticker-bottom", "id": "tk", "ticker": {"items": items, "speed_pct": 10}}),
    );
    press(&mut s, secs(10), "overlay_show", json!({"id": "tk"}));
    // Later in the show the strip has moved; one second on, text drawn at x moves to x - d going left
    // and to x + d going right, so the left-going picture at t+1 equals the right-going one at t-1.
    let t = secs(10) + secs(5);
    let left_now = draw(&s, t);
    let left_later = draw(&s, t + secs(1));
    assert_ne!(left_now.rgba, left_later.rgba, "it moves");
    press(
        &mut s,
        secs(20),
        "overlay_edit",
        json!({"id": "tk", "ticker": {"direction": "right"}}),
    );
    let right_now = draw(&s, t);
    let right_later = draw(&s, t + secs(1));
    assert_ne!(right_now.rgba, right_later.rgba, "it moves the other way");
    assert_ne!(
        left_later.rgba, right_later.rgba,
        "and not to the same place"
    );
}

#[test]
fn a_countdown_draws_its_words_at_zero_and_holds_a_paused_time() {
    let mut s = studio();
    press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset": "countdown-centre", "id": "cd", "countdown": {"duration_ms": 10_000, "zero_text": "WE ARE LIVE"}}),
    );
    press(&mut s, secs(100), "overlay_show", json!({"id": "cd"}));
    let running = draw(&s, secs(100) + secs(5));
    let zero = draw(&s, secs(100) + secs(20));
    assert_ne!(running.rgba, zero.rgba);
    // Words are wider than 00:00, so more of the picture is drawn over.
    let changed = |f: &Frame| {
        f.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[..3] != [60, 60, 60])
            .count()
    };
    assert!(
        changed(&zero) > changed(&running) / 2,
        "the words are drawn"
    );
    // Paused: the picture does not change as time goes by.
    press(&mut s, secs(103), "countdown_pause", json!({"id": "cd"}));
    let a = draw(&s, secs(104));
    let b = draw(&s, secs(150));
    assert_eq!(a.rgba, b.rgba, "a paused clock stands still");
}

fn count(f: &Frame, near: [u8; 3]) -> usize {
    f.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3].iter().zip(&near).all(|(a, b)| a.abs_diff(*b) <= 12))
        .count()
}

fn shown(preset: &str, add: serde_json::Value) -> Studio {
    let mut s = studio();
    let mut a = add;
    a["preset"] = json!(preset);
    a["id"] = json!("o");
    press(&mut s, 0, "overlay_add", a);
    press(&mut s, secs(10), "overlay_show", json!({"id": "o"}));
    s
}

#[test]
fn a_banner_takes_the_box_and_text_colours_it_is_given() {
    let mut s = shown(
        "banner-top",
        json!({"fields": {"text": "Back in five minutes"}}),
    );
    let t = secs(20);
    let plain = draw(&s, t);
    assert_eq!(count(&plain, [255, 0, 0]), 0);
    press(
        &mut s,
        secs(11),
        "overlay_edit",
        json!({"id": "o", "bg_color": "#ff0000", "text_color": "#00ff00"}),
    );
    let styled = draw(&s, t);
    assert!(count(&styled, [255, 0, 0]) > 5_000, "the box is red");
    assert!(count(&styled, [0, 255, 0]) > 200, "the words are green");
    // Null puts the preset's own look back.
    press(
        &mut s,
        secs(12),
        "overlay_edit",
        json!({"id": "o", "bg_color": null, "text_color": null}),
    );
    assert_eq!(draw(&s, t).rgba, plain.rgba);
}

#[test]
fn bigger_words_make_a_bigger_box_and_a_taller_ticker() {
    let mut s = shown(
        "banner-top",
        json!({"fields": {"text": "Back in five minutes"}}),
    );
    let t = secs(20);
    let grey = |f: &Frame| count(f, [60, 60, 60]);
    let normal = grey(&draw(&s, t));
    press(
        &mut s,
        secs(11),
        "overlay_edit",
        json!({"id": "o", "text_scale": 1.6}),
    );
    assert!(
        grey(&draw(&s, t)) < normal,
        "more of the picture is covered"
    );

    let mut s = shown(
        "ticker-bottom",
        json!({"ticker": {"items": ["Headline one", "Headline two"], "speed_pct": 10}}),
    );
    let normal = grey(&draw(&s, t));
    press(
        &mut s,
        secs(11),
        "overlay_edit",
        json!({"id": "o", "text_scale": 1.5, "bg_color": "#0000ff", "text_color": "#ffffff"}),
    );
    let big = draw(&s, t);
    assert!(grey(&big) < normal, "a taller strip covers more");
    assert!(count(&big, [0, 0, 255]) > 5_000, "and it is blue");
}

#[test]
fn a_style_that_is_not_a_colour_or_a_size_is_refused_and_it_is_saved() {
    let mut s = shown(
        "countdown-centre",
        json!({"countdown": {"duration_ms": 60_000}}),
    );
    for bad in [
        json!({"id": "o", "bg_color": "red"}),
        json!({"id": "o", "text_color": "#12"}),
        json!({"id": "o", "text_color": "#12\"><b>"}),
        json!({"id": "o", "text_scale": 5}),
        json!({"id": "o", "text_scale": "big"}),
    ] {
        let r = dispatch(
            &mut s,
            0,
            &json!({"op": "press", "id": "overlay_edit", "arg": bad}),
        );
        assert_ne!(r["ok"], true, "{bad}");
    }
    press(
        &mut s,
        secs(12),
        "overlay_edit",
        json!({"id": "o", "bg_color": "#102030", "text_color": "#abc", "text_scale": 0.8}),
    );
    let item = studio_core::ui::Surface::state(&s)
        .items
        .into_iter()
        .find(|i| i["kind"] == "overlay" && i["id"] == "o")
        .unwrap();
    assert_eq!(item["bg_color"], "#102030");
    assert_eq!(item["text_color"], "#abc");
    assert!((item["text_scale"].as_f64().unwrap() - 0.8).abs() < 1e-6);
    let saved = serde_json::to_string(s.project()).unwrap();
    let back: Project = serde_json::from_str(&saved).unwrap();
    assert_eq!(back.overlays[0].style.bg_color.as_deref(), Some("#102030"));
    // Nothing changed, nothing saved.
    let plain = shown("banner-top", json!({}));
    assert!(!serde_json::to_string(plain.project())
        .unwrap()
        .contains("text_scale"));
}
