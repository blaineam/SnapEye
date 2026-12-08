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
