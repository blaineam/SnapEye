//! The presses and the preview request the desktop title editor (ui/studio/designer.js) sends.
use serde_json::{json, Value};
use studio_host::{handle, StudioState};

#[test]
fn the_engine_takes_what_the_title_editor_sends() {
    let s = StudioState::default();
    let press = |id: &str, arg: Value| {
        let r = handle(&s, &json!({"op": "press", "id": id, "arg": arg}));
        assert_eq!(r["ok"], true, "{id}: {}", r["error"]);
    };
    press(
        "design_add",
        json!({"preset": "lower-third-bar", "id": "title-1"}),
    );
    let st = handle(&s, &json!({"op": "state"}));
    let item = st["state"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "title-1" && i["kind"] == "overlay")
        .cloned()
        .unwrap();
    let mut item = item;
    for k in ["anim_in", "anim_out"] {
        let ms = item[k]["duration_ms"].as_u64().unwrap_or(0);
        item[k]["duration_us"] = json!(ms * 1000);
    }
    item["kind"] = item["overlay_kind"].clone();
    let p = handle(
        &s,
        &json!({"op": "design_preview", "overlay": item, "width": 960, "bg": "none", "safe_area": "off"}),
    );
    assert_eq!(p["ok"], true, "{}", p["error"]);
    press(
        "design_edit",
        json!({"id": "title-1", "fields": {"name": "Sam"}}),
    );
    press("design_edit", json!({"id": "title-1", "x": 0.2, "y": 0.4}));
    press(
        "design_edit",
        json!({"id": "title-1", "anchor": "top_right"}),
    );
    press("design_edit", json!({"id": "title-1", "size_pct": 50}));
    press(
        "design_edit",
        json!({"id": "title-1", "anim_in": {"kind": "slide_left", "easing": "ease_out", "duration_ms": 500, "stagger_ms": 80}}),
    );
    press(
        "design_layer_add",
        json!({"id": "title-1", "layer": {"id": "text-abc12", "type": "text", "text": "New text", "family": "Inter", "size": 0.3, "color": "#ffffff", "rect": {"x": 0.1, "y": 0.25, "w": 0.8, "h": 0.5}}}),
    );
    press(
        "design_layer_add",
        json!({"id": "title-1", "layer": {"id": "shape-abc12", "type": "shape", "fill": {"kind": "solid", "color": "#0e142ecc"}, "radius": 0.1, "rect": {"x": 0.1, "y": 0.25, "w": 0.8, "h": 0.5}}}),
    );
    press(
        "design_layer_edit",
        json!({"id": "title-1", "layer": "shape-abc12", "patch": {"fill": {"kind": "gradient", "angle": 90, "stops": [[0, "#000000"], [1, "#1eaaaa"]]}}}),
    );
    press(
        "design_layer_edit",
        json!({"id": "title-1", "layer": "text-abc12", "patch": {"field": null, "bold": true, "family": "Lora"}}),
    );
    press(
        "design_layer_move",
        json!({"id": "title-1", "layer": "shape-abc12", "to": 0}),
    );
    press(
        "design_layer_delete",
        json!({"id": "title-1", "layer": "text-abc12"}),
    );
    press("design_show", json!({"id": "title-1"}));
    press("design_hide", json!({"id": "title-1"}));
    press(
        "design_save_preset",
        json!({"id": "title-1", "name": "My strap"}),
    );
    press("design_delete", json!({"id": "title-1"}));
}
