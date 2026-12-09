//! The state a client polls every half second stays small: the galleries come once, by revision
//! (see `studio_core::catalog` and design/STUDIO-PROTOCOL.md).
use serde_json::{json, Value};
use studio_core::catalog::SLIM_STATE_MAX_BYTES;
use studio_host::{handle, StudioState};

fn bytes(v: &Value) -> usize {
    v.to_string().len()
}

/// What takes the room in a state, biggest first, so a failure says what to move.
fn largest(state: &Value) -> String {
    let mut parts = std::collections::BTreeMap::<String, (usize, usize)>::new();
    for (name, v) in state.as_object().into_iter().flatten() {
        if name == "items" {
            for it in v.as_array().into_iter().flatten() {
                let e = parts
                    .entry(format!(
                        "items of kind {}",
                        it["kind"].as_str().unwrap_or("?")
                    ))
                    .or_default();
                *e = (e.0 + bytes(it), e.1 + 1);
            }
        } else {
            let count = v.as_array().map_or(1, Vec::len);
            parts.insert(name.clone(), (bytes(v), count));
        }
    }
    let mut parts: Vec<_> = parts.into_iter().collect();
    parts.sort_by_key(|p| std::cmp::Reverse(p.1 .0));
    parts
        .iter()
        .take(8)
        .map(|(name, (size, count))| format!("{name} {size} bytes (x{count})"))
        .collect::<Vec<_>>()
        .join(", ")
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
    // Headroom as well as the limit: other platforms' polls are bigger than the one measured here.
    assert!(
        bytes(&slim["state"]) <= SLIM_STATE_MAX_BYTES - 3 * 1024,
        "a slim poll is {} bytes; the limit is {SLIM_STATE_MAX_BYTES} and 3 KB of it is kept spare. \
         Put what rarely changes behind the `static` catalog (studio_core::catalog), not in the poll. \
         The largest parts: {}",
        bytes(&slim["state"]),
        largest(&slim["state"])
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
    // The whole state, not just the galleries: every field left out must come back as it was.
    // Items are compared as a set, because the catalogs' items are added at the end; meters and
    // clocks that move between two reads are not compared.
    let full = handle(&s, &json!({"op": "state"}));
    let mut state = handle(&s, &json!({"op": "state", "slim": true}))["state"].clone();
    studio_core::catalog::expand(&mut state, &cats);
    fn still(v: &mut Value) {
        match v {
            Value::Object(o) => {
                // A clean-up item's `source` is what the detector hears right now (unknown while
                // the demo audio is still silent, then music), so two reads can differ. Nothing
                // is left out of it by the slim path.
                if o.get("kind") == Some(&json!("cleanup")) {
                    o.remove("source");
                }
                for moving in [
                    "peak_db",
                    "hold_db",
                    "working",
                    "elapsed_us",
                    "pictureAgeMs",
                ] {
                    o.remove(moving);
                }
                o.values_mut().for_each(still);
            }
            Value::Array(a) => a.iter_mut().for_each(still),
            _ => {}
        }
    }
    let shape = |v: &Value| {
        let mut v = v.clone();
        still(&mut v);
        let mut items: Vec<String> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(Value::to_string)
            .collect();
        items.sort();
        v["items"] = json!(items);
        v
    };
    let (got, want) = (shape(&state), shape(&full["state"]));
    for (i, w) in want["items"].as_array().unwrap().iter().enumerate() {
        assert_eq!(&got["items"][i], w);
    }
    assert_eq!(got, want);
    assert_eq!(
        handle(&s, &json!({"op": "catalog", "name": "nope"}))["ok"],
        false
    );
}
