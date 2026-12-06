//! The state a client polls every half second stays small: the galleries come once, by revision
//! (see `studio_core::catalog` and design/STUDIO-PROTOCOL.md).
use serde_json::{json, Value};
use studio_core::catalog::SLIM_STATE_MAX_BYTES;
use studio_host::{handle, StudioState};

fn bytes(v: &Value) -> usize {
    v.to_string().len()
}

#[test]
fn a_slim_poll_is_small_and_the_catalogs_rebuild_the_full_state() {
    let s = StudioState::default();
    let full = handle(&s, &json!({"op": "state"}));
    let slim = handle(&s, &json!({"op": "state", "slim": true}));
    println!(
        "state bytes: full {}, slim {}",
        bytes(&full["state"]),
        bytes(&slim["state"])
    );
    assert!(
        bytes(&slim["state"]) <= SLIM_STATE_MAX_BYTES,
        "a slim poll is {} bytes; the limit is {SLIM_STATE_MAX_BYTES}. Put new galleries behind a catalog, not in the poll",
        bytes(&slim["state"])
    );
    // The revisions hold still while nothing changes, or clients would fetch on every poll.
    let revs = |v: &Value| -> Vec<Value> {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "catalog")
            .cloned()
            .collect()
    };
    for _ in 0..20 {
        let again = handle(&s, &json!({"op": "state", "slim": true}));
        assert_eq!(revs(&again["state"]), revs(&slim["state"]));
    }
    // A press reply is the same slim state.
    let pressed = handle(&s, &json!({"op": "press", "id": "take", "slim": true}));
    if pressed["ok"] == true {
        assert!(bytes(&pressed["state"]) <= SLIM_STATE_MAX_BYTES);
    }
    // Every catalog the state names is fetchable, and putting them back gives the full state.
    let mut cats = std::collections::HashMap::new();
    for it in slim["state"]["items"].as_array().unwrap() {
        if it["kind"] == "catalog" {
            let name = it["name"].as_str().unwrap();
            let r = handle(&s, &json!({"op": "catalog", "name": name}));
            assert_eq!(r["ok"], true, "{r}");
            assert_eq!(
                r["rev"], it["rev"],
                "the poll and the catalog agree on the revision"
            );
            cats.insert(name.to_string(), r["catalog"].clone());
        }
    }
    assert_eq!(cats.len(), 3);
    let mut state = slim["state"].clone();
    studio_core::catalog::expand(&mut state, &cats);
    let kinds = |v: &Value, k: &str| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == k)
            .count()
    };
    for k in [
        "layout",
        "design_preset",
        "design_font",
        "design_anim",
        "overlay_preset",
    ] {
        assert_eq!(kinds(&state, k), kinds(&full["state"], k), "{k}");
    }
    let g = |v: &Value| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "titles")
            .unwrap()["gallery"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(g(&state), g(&full["state"]));
    assert!(state["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "layout")
        .all(|l| l.get("tiles").is_some()));
    assert_eq!(
        handle(&s, &json!({"op": "catalog", "name": "nope"}))["ok"],
        false
    );
}
