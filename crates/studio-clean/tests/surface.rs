//! The clean-up control surface: state shape, every press, refusals.
#![cfg(feature = "surface")]
#![allow(clippy::field_reassign_with_default)]
use serde_json::json;
use studio_audio::plugin::PluginInstance;
use studio_clean::plugin::CleanPlugin;
use studio_clean::surface::CleanRig;
use studio_clean::*;
use studio_core::ui::{PressError, Surface};

fn rig() -> (CleanRig, Vec<CleanPlugin>) {
    let mut r = CleanRig::new();
    let mut plugins = vec![];
    for (id, role) in [("mic1", Role::Feed), ("master", Role::Master)] {
        let (p, c) = CleanPlugin::new(48000, role, Settings::default());
        r.add(id, c);
        plugins.push(p);
    }
    (r, plugins)
}

/// Run the audio thread a little so control changes are picked up.
fn tick(p: &mut [CleanPlugin]) {
    for p in p.iter_mut() {
        // 0.6 s of silence: long enough for the feed to count as silent (source unknown)
        for _ in 0..225 {
            p.process(&mut [0.0f32; 128]).unwrap();
        }
    }
}

#[test]
fn state_has_a_cleanup_item_per_feed_with_the_agreed_shape() {
    let (r, mut p) = rig();
    tick(&mut p);
    let st = r.state();
    assert_eq!(st.items.len(), 2);
    let mic = &st.items[0];
    assert_eq!(mic["kind"], "cleanup");
    assert_eq!(mic["channel"], "mic1");
    assert_eq!(mic["source"], "unknown");
    assert_eq!(mic["learn"], "idle");
    assert_eq!(mic["bypass"], false);
    for f in [
        "tone", "level", "noise", "hum", "gate", "deess", "room", "feedback", "ducking", "masking",
    ] {
        assert_eq!(mic["features"][f]["on"], false, "{f}");
        assert_eq!(mic["features"][f]["working"], 0.0, "{f}");
    }
    assert!(mic.get("loudness").is_none());
    let m = &st.items[1];
    assert_eq!(m["loudness"]["preset"], "broadcast");
    assert_eq!(m["loudness"]["lufs"], -23.0);
    assert!(m["features"].get("limiter").is_some() && m["features"].get("loudness").is_some());
    assert!(m["features"].get("masking").is_none());
}

#[test]
fn presses_change_settings_and_the_audio_thread_picks_them_up() {
    let (mut r, mut p) = rig();
    r.press(
        0,
        "cleanup_feature",
        Some(&json!({"id": "mic1", "feature": "noise", "on": true})),
    )
    .unwrap();
    r.press(
        0,
        "cleanup_strength",
        Some(&json!({"id": "mic1", "feature": "noise", "value": 0.8})),
    )
    .unwrap();
    r.press(
        0,
        "cleanup_feature",
        Some(&json!({"id": "mic1", "feature": "hum"})),
    )
    .unwrap(); // toggles on
    r.press(
        0,
        "cleanup_bypass",
        Some(&json!({"id": "mic1", "on": true})),
    )
    .unwrap();
    r.press(
        0,
        "cleanup_loudness",
        Some(&json!({"id": "master", "preset": "web"})),
    )
    .unwrap();
    r.press(
        0,
        "cleanup_loudness",
        Some(&json!({"id": "master", "preset": "webloud"})),
    )
    .unwrap();
    r.press(
        0,
        "cleanup_loudness",
        Some(&json!({"id": "master", "preset": "web"})),
    )
    .unwrap();
    tick(&mut p);
    let st = r.state();
    let mic = &st.items[0];
    assert_eq!(mic["features"]["noise"]["on"], true);
    assert!((mic["features"]["noise"]["strength"].as_f64().unwrap() - 0.8).abs() < 1e-6);
    assert_eq!(mic["features"]["hum"]["on"], true);
    assert_eq!(mic["bypass"], true);
    assert_eq!(st.items[1]["loudness"]["preset"], "web");
    assert_eq!(st.items[1]["loudness"]["lufs"], -16.0);
    assert!(
        matches!(
            r.press(0, "cleanup_freeze", Some(&json!({"id": "mic1"}))),
            Err(PressError::Refused(_))
        ),
        "freeze needs a learn first"
    );
    for (feed, feature) in [
        ("mic1", "ducking"),
        ("mic1", "loudness"),
        ("master", "noise"),
    ] {
        assert!(
            matches!(
                r.press(
                    0,
                    "cleanup_feature",
                    Some(&json!({"id": feed, "feature": feature}))
                ),
                Err(PressError::Refused(_))
            ),
            "{feed} has no {feature}"
        );
    }
    r.press(0, "cleanup_learn", Some(&json!({"id": "mic1"})))
        .unwrap();
    tick(&mut p);
    assert_eq!(r.state().items[0]["learn"], "learning");
    r.press(
        0,
        "cleanup_freeze",
        Some(&json!({"id": "mic1", "on": true})),
    )
    .unwrap();
    tick(&mut p);
    let st = r.state();
    assert_eq!(st.items[0]["frozen"], true);
    assert_eq!(st.items[0]["learn"], "learned");
}

#[test]
fn refusals_are_plain_and_unknown_ids_are_unknown() {
    let (mut r, _p) = rig();
    for id in [
        "cleanup_feature",
        "cleanup_strength",
        "cleanup_bypass",
        "cleanup_learn",
        "cleanup_freeze",
        "cleanup_loudness",
    ] {
        assert!(
            matches!(r.press(0, id, None), Err(PressError::Refused(_))),
            "{id} without an arg"
        );
        assert!(
            matches!(
                r.press(0, id, Some(&json!({"id": "nobody"}))),
                Err(PressError::Refused(_))
            ),
            "{id} unknown feed"
        );
    }
    assert!(matches!(
        r.press(
            0,
            "cleanup_feature",
            Some(&json!({"id": "mic1", "feature": "bogus"}))
        ),
        Err(PressError::Refused(_))
    ));
    assert!(matches!(
        r.press(
            0,
            "cleanup_strength",
            Some(&json!({"id": "mic1", "feature": "tone"}))
        ),
        Err(PressError::Refused(_))
    ));
    assert!(matches!(
        r.press(
            0,
            "cleanup_loudness",
            Some(&json!({"id": "master", "preset": "loud"}))
        ),
        Err(PressError::Refused(_))
    ));
    assert!(matches!(
        r.press(0, "nope", None),
        Err(PressError::Unknown(_))
    ));
    assert!(matches!(
        r.set_option(0, "x", &json!(1)),
        Err(PressError::Unknown(_))
    ));
}
