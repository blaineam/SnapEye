//! What the engine really sends the app, for the situation that blanked Studio on a phone: three cameras added and the program
//! at each size and rate. With `STUDIO_WIRE_DUMP=<dir>` the replies are written there as the Swift tests' fixtures.

use serde_json::{json, Value};
use std::sync::Arc;
use studio_host::{handle, HostConfig, StudioState};

#[test]
fn the_slim_state_and_its_catalogs_are_dumped_for_every_size_and_rate() {
    let dir = std::env::temp_dir().join(format!("snapeye-wire-{}", std::process::id()));
    let d2 = dir.clone();
    let s = StudioState::new(HostConfig {
        recordings: Arc::new(move || Ok(d2.clone())),
        ..HostConfig::default()
    });
    let out = std::env::var("STUDIO_WIRE_DUMP").ok();
    let mut n = 0;
    for (w, h, fps) in [
        (1920, 1080, 30),
        (3840, 2160, 30),
        (3840, 2160, 60),
        (1920, 1080, 60),
        (1280, 720, 30),
        (960, 540, 30),
    ] {
        studio_host::set_canvas_override(w, h);
        studio_host::set_program_fps(if fps == 60 { 60 } else { 0 });
        let first = handle(&s, &json!({"op": "state", "slim": true}));
        assert_eq!(first["ok"], true, "{first}");
        for (id, name) in [
            ("cam-front", "Front camera"),
            ("cam-back", "Back camera"),
            ("cam-tele", "Telephoto camera"),
        ] {
            let has = first["state"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["id"] == id);
            if !has {
                let r = handle(
                    &s,
                    &json!({"op": "press", "id": "source_add", "arg": {"id": id, "name": name, "kind": "external"}, "slim": true}),
                );
                assert_eq!(r["ok"], true, "adding {id}: {r}");
            }
        }
        let slim = handle(&s, &json!({"op": "state", "slim": true}));
        let mut files: Vec<(String, Value)> =
            vec![(format!("state-{w}x{h}-{fps}.json"), slim.clone())];
        for item in slim["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "catalog")
        {
            let name = item["name"].as_str().unwrap();
            let c = handle(&s, &json!({"op": "catalog", "name": name}));
            assert_eq!(c["ok"], true, "catalog {name}: {c}");
            files.push((format!("catalog-{name}-{w}x{h}-{fps}.json"), c));
        }
        if let Some(o) = &out {
            std::fs::create_dir_all(o).unwrap();
            for (f, v) in &files {
                std::fs::write(
                    std::path::Path::new(o).join(f),
                    serde_json::to_vec(v).unwrap(),
                )
                .unwrap();
            }
        }
        n += 1;
    }
    assert_eq!(n, 6);
}

/// The session a phone left behind (a copy of its `last-session.json`, path in `STUDIO_PHONE_SESSION`) opened by the engine.
#[test]
fn a_session_saved_on_a_phone_opens_and_its_state_reads() {
    let saved = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/phone-last-session.json"
    )
    .to_string();
    let dir = std::env::temp_dir().join(format!("snapeye-phone-session-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Studio projects")).unwrap();
    std::fs::copy(
        &saved,
        dir.join("Studio projects").join("last-session.json"),
    )
    .unwrap();
    let s = StudioState::new(HostConfig {
        keys_file: Some(dir.join("studio-keys.json")),
        starter_rig: false,
        ..HostConfig::default()
    });
    let st = handle(&s, &json!({"op": "state", "slim": true}));
    assert_eq!(st["ok"], true, "{st}");
    let out = std::env::var("STUDIO_WIRE_DUMP")
        .ok()
        .map(|o| format!("{o}-phone"));
    if let Some(o) = &out {
        std::fs::create_dir_all(o).unwrap();
        std::fs::write(
            format!("{o}/state-phone.json"),
            serde_json::to_vec(&st).unwrap(),
        )
        .unwrap();
        for item in st["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "catalog")
        {
            let name = item["name"].as_str().unwrap();
            let c = handle(&s, &json!({"op": "catalog", "name": name}));
            std::fs::write(
                format!("{o}/catalog-{name}-phone.json"),
                serde_json::to_vec(&c).unwrap(),
            )
            .unwrap();
        }
    }
    let scenes: Vec<&Value> = st["state"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "scene")
        .collect();
    eprintln!("scenes: {}", scenes.len());
    // A camera switched on in that session gets its scene, and the state still reads.
    let r = handle(
        &s,
        &json!({"op": "press", "id": "source_add", "arg": {"id": "cam-ultrawide", "name": "Ultra-wide camera", "kind": "external"}, "slim": true}),
    );
    assert_eq!(r["ok"], true, "{r}");
    let after = r["state"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "scene")
        .count();
    eprintln!("scenes after adding a camera: {after}");
    assert!(after > scenes.len(), "a camera brings its scene");
}

/// The phone's saved session held three cameras as sources with no scene showing any of them. Switching a camera on gives it its
/// scene (before, the engine refused it as a duplicate and the camera ran with nothing to put on air); a camera that has its scene
/// is still refused as a duplicate.
#[test]
fn switching_on_a_camera_whose_scene_is_gone_gives_it_a_scene_again() {
    let saved = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/phone-last-session.json"
    )
    .to_string();
    let dir = std::env::temp_dir().join(format!("snapeye-phone-scene-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Studio projects")).unwrap();
    std::fs::copy(
        &saved,
        dir.join("Studio projects").join("last-session.json"),
    )
    .unwrap();
    let s = StudioState::new(HostConfig {
        keys_file: Some(dir.join("studio-keys.json")),
        starter_rig: false,
        ..HostConfig::default()
    });
    let add = |id: &str| {
        handle(
            &s,
            &json!({"op": "press", "id": "source_add", "arg": {"id": id, "name": id, "kind": "external"}, "slim": true}),
        )
    };
    let has_scene = |r: &Value, id: &str| {
        r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "scene" && i["id"] == id)
    };
    let back = add("cam-back");
    assert_eq!(back["ok"], true, "{back}");
    assert!(has_scene(&back, "cam-back"), "its scene came back");
    let again = add("cam-back");
    assert_eq!(
        again["ok"], false,
        "a camera with its scene is a duplicate: {again}"
    );
}
