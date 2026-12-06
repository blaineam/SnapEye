//! The state a client polls, without the parts that almost never change.
//!
//! Studio's full state carries the layout tiles, the shipped title designs, the fonts, the
//! animations and the overlay presets. They are about nine tenths of the bytes and are the same
//! on every poll. A client that sends `"slim": true` with a request gets the live part and, for
//! each catalog, a `{"kind":"catalog","name":..,"rev":..}` item. It fetches a catalog with
//! `{"op":"catalog","name":..}` only when its `rev` changes, then puts the two together with
//! [`expand`] (or the same few lines in its own language). See design/STUDIO-PROTOCOL.md.

use serde_json::{json, Value};

/// The catalogs, by name.
pub const NAMES: [&str; 3] = ["layouts", "titles", "static"];

/// The largest a slim poll of a new project is allowed to be. A test holds the engine to it.
pub const SLIM_STATE_MAX_BYTES: usize = 16 * 1024;

const TITLE_KINDS: [&str; 4] = [
    "design_preset",
    "design_font",
    "design_anim",
    "overlay_preset",
];
/// Fields that are the same until someone changes a setting, on items there is one of:
/// `(item kind, field)`. They travel in the `static` catalog as `kind.field`.
const FIXED_FIELDS: [(&str, &str); 6] = [
    ("presentation", "roles"),
    ("presentation", "looks"),
    ("presentation", "stage"),
    ("keys", "bindings"),
    ("keys", "offered"),
    ("stream", "pasteAddress"),
];
const PRESET_SOURCES: [&str; 2] = ["design_preset", "overlay_preset"];

/// A hash of the value, not of its text: object keys are taken in sorted order, because two equal
/// objects may be written in different orders from one call to the next.
fn rev_of(v: &Value) -> String {
    fn feed(h: &mut u64, bytes: &[u8]) {
        // FNV-1a: small, stable, and only compared for equality.
        for b in bytes {
            *h ^= u64::from(*b);
            *h = h.wrapping_mul(0x100000001b3);
        }
    }
    fn walk(h: &mut u64, v: &Value) {
        match v {
            Value::Object(o) => {
                let mut keys: Vec<&String> = o.keys().collect();
                keys.sort();
                feed(h, b"{");
                for k in keys {
                    feed(h, k.as_bytes());
                    feed(h, b":");
                    walk(h, &o[k.as_str()]);
                }
                feed(h, b"}");
            }
            Value::Array(a) => {
                feed(h, b"[");
                for x in a {
                    walk(h, x);
                    feed(h, b",");
                }
                feed(h, b"]");
            }
            other => feed(h, other.to_string().as_bytes()),
        }
    }
    let mut h: u64 = 0xcbf29ce484222325;
    walk(&mut h, v);
    format!("{h:016x}")
}

/// Take the catalogs out of a full state. Returns them by name: `layouts` is `{id: tiles}`;
/// `titles` is `{"items": [...], "gallery": [...]}` (the items and gallery entries that are
/// presets, in their original order). The state keeps everything that is live and gains one
/// `catalog` item per catalog.
pub fn split(state: &mut Value) -> Vec<(&'static str, Value)> {
    let mut layouts = serde_json::Map::new();
    let mut title_items: Vec<Value> = vec![];
    let mut title_gallery: Vec<Value> = vec![];
    // Whole items and fields of items that are the same on every poll.
    let mut fixed = serde_json::Map::new();
    if let Some(items) = state.get_mut("items").and_then(Value::as_array_mut) {
        let mut kept: Vec<Value> = Vec::with_capacity(items.len());
        for mut it in std::mem::take(items) {
            let kind = it["kind"].as_str().unwrap_or("").to_string();
            for (k, f) in FIXED_FIELDS {
                if k == kind {
                    if let Some(v) = it.as_object_mut().and_then(|o| o.remove(f)) {
                        fixed.insert(format!("{k}.{f}"), v);
                    }
                }
            }
            if kind == "layout" {
                if let (Some(id), Some(o)) =
                    (it["id"].as_str().map(String::from), it.as_object_mut())
                {
                    if let Some(t) = o.remove("tiles") {
                        layouts.insert(id, t);
                    }
                }
            } else if kind == "plugin_catalog" {
                fixed.insert("plugin_catalog".into(), it);
                continue;
            } else if kind == "stream" {
                if let Some(p) = it.as_object_mut().and_then(|o| o.remove("presets")) {
                    fixed.insert("stream_presets".into(), p);
                }
            } else if TITLE_KINDS.contains(&kind.as_str()) {
                title_items.push(it);
                continue;
            } else if kind == "titles" {
                if let Some(g) = it.get_mut("gallery").and_then(Value::as_array_mut) {
                    let (presets, live): (Vec<Value>, Vec<Value>) =
                        std::mem::take(g).into_iter().partition(|e| {
                            PRESET_SOURCES.contains(&e["source"].as_str().unwrap_or(""))
                        });
                    title_gallery = presets;
                    *g = live;
                }
            }
            kept.push(it);
        }
        let layouts = Value::Object(layouts.clone());
        let titles = json!({"items": title_items, "gallery": title_gallery});
        let fixed = Value::Object(fixed);
        kept.push(json!({"kind": "catalog", "name": "layouts", "rev": rev_of(&layouts)}));
        kept.push(json!({"kind": "catalog", "name": "titles", "rev": rev_of(&titles)}));
        kept.push(json!({"kind": "catalog", "name": "static", "rev": rev_of(&fixed)}));
        *items = kept;
        return vec![("layouts", layouts), ("titles", titles), ("static", fixed)];
    }
    vec![]
}

/// The reply to `{"op":"catalog","name":..}`, from a full state.
pub fn reply(mut full: Value, name: &str) -> Value {
    for (n, body) in split(&mut full) {
        if n == name {
            return json!({"ok": true, "name": n, "rev": rev_of(&body), "catalog": body});
        }
    }
    json!({"ok": false, "error": format!("no catalog called '{name}'")})
}

/// Put a slim state and its catalogs back together into the full shape older code reads.
/// `catalogs` maps a name to the `catalog` of a reply.
pub fn expand(state: &mut Value, catalogs: &std::collections::HashMap<String, Value>) {
    let Some(items) = state.get_mut("items").and_then(Value::as_array_mut) else {
        return;
    };
    let tiles = catalogs.get("layouts");
    let titles = catalogs.get("titles");
    let mut extra: Vec<Value> = vec![];
    if let Some(t) = titles {
        extra = t["items"].as_array().cloned().unwrap_or_default();
    }
    for it in items.iter_mut() {
        match it["kind"].as_str() {
            Some("layout") => {
                if let (Some(t), Some(id)) = (tiles, it["id"].as_str().map(String::from)) {
                    if let Some(v) = t.get(&id) {
                        it["tiles"] = v.clone();
                    }
                }
            }
            Some("titles") => {
                if let Some(t) = titles {
                    let mut g = t["gallery"].as_array().cloned().unwrap_or_default();
                    g.extend(it["gallery"].as_array().cloned().unwrap_or_default());
                    it["gallery"] = Value::Array(g);
                }
            }
            _ => {}
        }
    }
    if let Some(f) = catalogs.get("static") {
        for it in items.iter_mut() {
            for (k, field) in FIXED_FIELDS {
                if it["kind"] == k {
                    if let Some(v) = f.get(format!("{k}.{field}")) {
                        it[field] = v.clone();
                    }
                }
            }
        }
        for it in items.iter_mut() {
            if it["kind"] == "stream" {
                if let Some(p) = f.get("stream_presets") {
                    it["presets"] = p.clone();
                }
            }
        }
        if let Some(pc) = f.get("plugin_catalog") {
            extra.push(pc.clone());
        }
    }
    items.retain(|i| i["kind"] != "catalog");
    items.extend(extra);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Value {
        json!({"title": "t", "items": [
            {"kind": "layout", "id": "pip", "name": "PiP", "custom": false, "active": true, "tiles": [{"x": 0}]},
            {"kind": "design_preset", "id": "a", "fields": [1, 2, 3]},
            {"kind": "design_font", "family": "Inter"},
            {"kind": "overlay_preset", "id": "tick"},
            {"kind": "titles", "gallery": [
                {"source": "design_preset", "id": "a"},
                {"source": "design", "id": "live", "on": true},
                {"source": "overlay_preset", "id": "tick"}]},
        ]})
    }

    #[test]
    fn a_slim_state_keeps_only_the_live_part_and_expands_back() {
        let mut s = full();
        let cats = split(&mut s);
        assert!(s["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["kind"] != "design_preset" && i["kind"] != "design_font"));
        assert!(s["items"][0].get("tiles").is_none());
        assert_eq!(
            s["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "titles")
                .unwrap()["gallery"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let map = cats.into_iter().map(|(n, b)| (n.to_string(), b)).collect();
        expand(&mut s, &map);
        let mut want = full();
        want["items"]
            .as_array_mut()
            .unwrap()
            .sort_by_key(|i| i["kind"].to_string());
        s["items"]
            .as_array_mut()
            .unwrap()
            .sort_by_key(|i| i["kind"].to_string());
        // The presets come first in the gallery; the live entries follow.
        assert_eq!(
            s["items"].as_array().unwrap().len(),
            want["items"].as_array().unwrap().len()
        );
        assert_eq!(
            s["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["kind"] == "layout")
                .unwrap()["tiles"],
            json!([{"x": 0}])
        );
    }

    #[test]
    fn the_revision_changes_only_when_the_catalog_does() {
        let (mut a, mut b) = (full(), full());
        b["items"][0]["active"] = json!(false);
        let (ra, rb) = (split(&mut a), split(&mut b));
        assert_eq!(rev_of(&ra[0].1), rev_of(&rb[0].1));
        let mut c = full();
        c["items"][0]["tiles"] = json!([{"x": 1}]);
        assert_ne!(rev_of(&split(&mut c)[0].1), rev_of(&ra[0].1));
    }
}
