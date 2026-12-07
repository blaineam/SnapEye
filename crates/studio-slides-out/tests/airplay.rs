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
    for word in ["Chromecast", "NDI", "Miracast", "HDMI", "Apple TV"] {
        assert!(ALTERNATIVES.contains(word), "{word}");
    }
    assert!(
        !ALTERNATIVES.contains("browser output"),
        "browser slides stay on this computer: they are no way to reach a TV"
    );
    let doc = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../design/STUDIO-AIRPLAY.md"
    ))
    .unwrap();
    assert!(doc.contains("FairPlay") && doc.contains("for the computer that runs Studio only"));
}
