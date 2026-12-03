use studio_slides_out::airplay::*;

#[test]
fn airplay_is_honest_per_platform_and_matches_the_design_note() {
    assert!(matches!(
        availability_for("macos"),
        Availability::Available { .. }
    ));
    assert!(matches!(
        availability_for("ios"),
        Availability::Available { .. }
    ));
    for os in ["windows", "linux", "android"] {
        let Availability::Unavailable { reason } = availability_for(os) else {
            panic!("{os} must be unavailable")
        };
        assert!(!reason.is_empty());
    }
    // the alternatives text names every route that does work, so the UI cannot lose one
    for word in [
        "browser output",
        "Chromecast",
        "NDI",
        "Miracast",
        "HDMI",
        "Apple TV has no web browser",
    ] {
        assert!(ALTERNATIVES.contains(word), "{word}");
    }
    let doc = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../design/STUDIO-AIRPLAY.md"
    ))
    .unwrap();
    assert!(doc.contains("FairPlay") && doc.contains("Apple TV has **no web browser**"));
}
