//! The host surface: load -> frame -> stage info -> report, for every kind of input.
use studio_slides::host::*;
use studio_slides::Frame;

fn synth() -> SlidesHost {
    SlidesHost::load(
        br#"{"titles":["Welcome","Worship","Message"],"notes":["say hi","","wrap up"]}"#,
    )
    .unwrap()
}

#[test]
fn synthetic_deck_round_trips_frame_and_stage_info() {
    let h = synth();
    assert_eq!(h.count(), 3);
    let png = h.render_png(1, 320, 180).unwrap();
    let f = Frame::from_png(&png).unwrap();
    assert_eq!(
        (f.width, f.height),
        (320, 180),
        "the PNG is the requested size"
    );
    assert_eq!(f.px(3, 3), [21, 94, 117, 255], "slide 2's own colour");
    let st: serde_json::Value = serde_json::from_str(&h.stage_json(0).unwrap()).unwrap();
    assert_eq!(st["index"], 0);
    assert_eq!(st["count"], 3);
    assert_eq!(st["title"], "Welcome");
    assert_eq!(st["next"], "Worship");
    assert_eq!(st["notes"], "say hi");
    let last: serde_json::Value = serde_json::from_str(&h.stage_json(2).unwrap()).unwrap();
    assert!(last["next"].is_null());
    assert!(h.stage_json(3).is_none() && h.render_png(3, 10, 10).is_none());
    assert!(h.render_png(0, 0, 10).is_none() && h.render_png(0, 100_000, 100_000).is_none());
    let rep: serde_json::Value = serde_json::from_str(&h.report_json()).unwrap();
    assert_eq!(rep["origin"], "Synthetic deck");
}

#[test]
fn pptx_and_saved_deck_json_load_and_bad_input_is_an_error() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/decks");
    let p = SlidesHost::load(&std::fs::read(dir.join("basic.pptx")).unwrap()).unwrap();
    assert!(p.count() >= 1);
    let st: serde_json::Value = serde_json::from_str(&p.stage_json(0).unwrap()).unwrap();
    assert!(!st["title"].as_str().unwrap().is_empty());
    assert!(p.render_png(0, 160, 90).is_some());
    let rep: serde_json::Value = serde_json::from_str(&p.report_json()).unwrap();
    assert!(rep["report"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["status"] == "preserved"));
    // a saved deck comes back the same
    let json = serde_json::to_string(p.deck()).unwrap();
    assert_eq!(
        SlidesHost::load(json.as_bytes()).unwrap().count(),
        p.count()
    );
    let pdf = SlidesHost::load(&std::fs::read(dir.join("text.pdf")).unwrap()).unwrap();
    assert!(pdf.count() >= 1 && pdf.render_png(0, 160, 90).is_some());
    for bad in [
        &b""[..],
        b"hello",
        b"{}",
        b"{\"x\":1}",
        b"PK garbage",
        b"%PDF-broken",
    ] {
        assert!(
            SlidesHost::load(bad).is_err(),
            "{:?}",
            String::from_utf8_lossy(bad)
        );
    }
}
