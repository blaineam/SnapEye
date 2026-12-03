//! Keyboard cue input drives the real studio through the protocol.

mod common;

use studio_core::keys::KeyMap;
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::ui::Surface;

#[test]
fn the_default_keys_point_at_controls_the_studio_offers() {
    let project = common::project();
    let ids: Vec<String> = project.scenes.iter().map(|s| s.id.clone()).collect();
    let studio = Studio::new(project);
    let keys = KeyMap::defaults(&ids);
    // `record` and `go` may be absent from a minimal studio, but nothing may be misspelt: every
    // binding is either offered now or one of the documented, conditionally shown controls.
    let conditional = ["hide_titles", "go", "back", "record"];
    let missing: Vec<String> = keys
        .unknown_in(&studio)
        .into_iter()
        .filter(|p| !conditional.contains(&p.as_str()))
        .collect();
    assert!(missing.is_empty(), "bound to nothing: {missing:?}");
}

#[test]
fn keys_preview_and_take_a_scene() {
    let project = common::project();
    let ids: Vec<String> = project.scenes.iter().map(|s| s.id.clone()).collect();
    let mut studio = Studio::new(project);
    let keys = KeyMap::defaults(&ids);
    assert!(keys.handle(&mut studio, secs(1), "2").unwrap());
    assert!(keys.handle(&mut studio, secs(1), " ").unwrap());
    assert_eq!(studio.program().map(String::as_str), Some(ids[1].as_str()));
    assert!(!keys.handle(&mut studio, secs(2), "Ctrl+Q").unwrap());
    // a bound press the studio refuses is an error, not silence
    let bad = KeyMap::from_json(r#"{"bindings":[{"chord":"F9","press":"nonsense"}]}"#).unwrap();
    assert!(bad.handle(&mut studio, secs(3), "F9").is_err());
}
