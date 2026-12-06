//! A stream key is kept in the credential store and nowhere else: not in the state the screens read, not in the
//! destinations file, and it is still there after a relaunch (a new engine over the same file and store).
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use studio_core::ui::Surface;
use studio_host::stream::StreamSurface;
use studio_io::broadcast::Broadcaster;

const KEY: &str = "sk_live_TOPSECRET_4711";

fn surface(file: &std::path::Path) -> StreamSurface {
    let store: Arc<dyn studio_io::secrets::SecretStore> =
        Arc::from(studio_io::secrets::default_store());
    StreamSurface::new(
        Arc::new(Mutex::new(Broadcaster::new(store, None))),
        Some(file.to_path_buf()),
    )
}

fn stream_item(s: &StreamSurface) -> Value {
    s.state()
        .items
        .into_iter()
        .find(|i| i["kind"] == "stream")
        .unwrap()
}

#[test]
fn a_saved_key_is_never_in_state_or_files_and_survives_a_relaunch() {
    studio_io::secrets::use_memory_store_for_tests();
    let dir = std::env::temp_dir().join(format!("se-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("destinations.json");
    let mut s = surface(&file);
    s.press(
        0,
        "stream_dest_save",
        Some(&json!({"name": "Mine", "kind": "rtmp", "url": "rtmps://live.example.test/app", "key": KEY})),
    )
    .unwrap();
    let state = serde_json::to_string(&stream_item(&s)).unwrap();
    assert!(
        !state.contains(KEY) && !state.contains("TOPSECRET"),
        "the key is not in the state"
    );
    assert_eq!(stream_item(&s)["destinations"][0]["keySet"], true);
    assert_eq!(
        stream_item(&s)["keyStorage"],
        "system",
        "the in-memory test store reads as persistent"
    );
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(
        !saved.contains("TOPSECRET") && saved.contains("live.example.test"),
        "the file has the address, not the key"
    );

    // a pasted full address that contains the key goes to the store too, not into the file or the state
    s.press(
        0,
        "stream_dest_save",
        Some(&json!({"name": "Pasted", "kind": "rtmp", "url": "rtmps://live.example.test:443/app/pasted_TOPSECRET_9"})),
    )
    .unwrap();
    let all =
        serde_json::to_string(&stream_item(&s)).unwrap() + &std::fs::read_to_string(&file).unwrap();
    assert!(
        !all.contains("pasted_TOPSECRET_9"),
        "a key pasted inside the address is not kept anywhere visible"
    );

    // relaunch: a new engine over the same file and store still knows both keys are set
    drop(s);
    let s2 = surface(&file);
    let it = stream_item(&s2);
    assert_eq!(it["destinations"].as_array().unwrap().len(), 2);
    assert!(
        it["destinations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["keySet"] == true),
        "{it}"
    );
    assert!(!serde_json::to_string(&it).unwrap().contains("TOPSECRET"));
    let _ = std::fs::remove_dir_all(&dir);
}
