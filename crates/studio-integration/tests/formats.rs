//! Output formats and thumbnail requests through the protocol.

mod common;

use serde_json::{json, Value};
use studio_core::bug::OutputKind;
use studio_core::edit::Origin;
use studio_core::outformat::{CanvasPreset, Crop};
use studio_core::project::Project;
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::ui::{dispatch, Surface};

fn press(s: &mut Studio, now: u64, id: &str, arg: Value) -> Value {
    dispatch(s, now, &json!({"op":"press","id":id,"arg":arg}))
}

fn ok(v: &Value) -> bool {
    v["ok"] == true
}

fn studio() -> Studio {
    let mut s = Studio::new(common::project());
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    s
}

fn items(s: &Studio, kind: &str) -> Vec<Value> {
    s.state()
        .items
        .into_iter()
        .filter(|i| i["kind"] == kind)
        .collect()
}

#[test]
fn an_output_takes_a_shape_of_its_own_and_a_way_to_cut_the_program() {
    let mut s = studio();
    assert!(s.output_format(OutputKind::Stream).is_none());
    // presets
    for (name, preset, w, h) in [
        ("stream", "vertical", 1080, 1920),
        ("vcam", "square", 1080, 1080),
        ("ndi", "portrait", 1080, 1350),
        ("srt", "wide", 1920, 1080),
        ("recording", "9:16", 1080, 1920),
    ] {
        let r = press(
            &mut s,
            0,
            "output_format_set",
            json!({"output":name,"preset":preset}),
        );
        assert!(ok(&r), "{name}: {r}");
        let f = s.project().output_formats.get(name).unwrap();
        assert_eq!((f.width, f.height), (w, h), "{name}");
        assert_eq!(f.crop, Crop::Center);
    }
    assert_eq!(
        s.output_format(OutputKind::Stream).unwrap().preset,
        Some(CanvasPreset::Vertical)
    );
    // a size of your own, and each way to crop
    assert!(ok(&press(
        &mut s,
        0,
        "output_format_set",
        json!({"output":"preview","preset":{"w":640,"h":360}})
    )));
    assert_eq!(s.output_format(OutputKind::Preview).unwrap().preset, None);
    assert!(ok(&press(
        &mut s,
        0,
        "output_format_set",
        json!({"output":"stream","crop":{"mode":"manual","rect":{"x":0.2,"y":0.1,"w":0.5,"h":0.8}}})
    )));
    assert!(matches!(
        s.output_format(OutputKind::Stream).unwrap().crop,
        Crop::Manual { .. }
    ));
    assert_eq!(
        s.output_format(OutputKind::Stream).unwrap().width,
        1080,
        "only the crop changed"
    );
    assert!(ok(&press(
        &mut s,
        0,
        "output_format_set",
        json!({"output":"stream","crop":{"mode":"follow_source","id":"c1"},"follow_speed":0.3})
    )));
    let f = s.output_format(OutputKind::Stream).unwrap();
    assert_eq!(
        (f.crop.clone(), f.follow_speed),
        (Crop::FollowSource { id: "c1".into() }, 0.3)
    );
    assert!(ok(&press(
        &mut s,
        0,
        "output_format_set",
        json!({"output":"stream","crop":"follow_program"})
    )));
    assert_eq!(
        s.output_format(OutputKind::Stream).unwrap().crop,
        Crop::FollowProgram
    );
    // state
    let st = items(&s, "output_format");
    assert_eq!(st.len(), 6);
    let v = st.iter().find(|i| i["output"] == "stream").unwrap();
    assert_eq!(
        (v["width"].clone(), v["height"].clone(), v["preset"].clone()),
        (json!(1080), json!(1920), json!("vertical"))
    );
    assert_eq!(v["crop"]["mode"], "follow_program");
    // clear
    assert!(ok(&press(
        &mut s,
        0,
        "output_format_clear",
        json!({"output":"stream"})
    )));
    assert!(s.output_format(OutputKind::Stream).is_none());
    assert!(!ok(&press(
        &mut s,
        0,
        "output_format_clear",
        json!({"output":"stream"})
    )));
    // the project file keeps them
    let back = Project::from_json(&s.project().to_json()).unwrap();
    assert_eq!(&back, s.project());
    assert!(!common::project().to_json().contains("output_formats"));
}

#[test]
fn bad_formats_are_refused_and_change_nothing() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "output_format_set",
        json!({"output":"stream","preset":"vertical"})
    )));
    let before = s.project().output_formats.clone();
    for arg in [
        json!({"output":"fax","preset":"wide"}),
        json!({"preset":"wide"}),
        json!({"output":"ndi"}),
        json!({"output":"ndi","preset":"cinema"}),
        json!({"output":"ndi","preset":{"w":4,"h":4}}),
        json!({"output":"ndi","preset":{"w":9000,"h":100}}),
        json!({"output":"ndi","preset":{"w":640}}),
        json!({"output":"ndi","preset":5}),
        json!({"output":"stream","follow_speed":0}),
        json!({"output":"stream","follow_speed":2}),
        json!({"output":"stream","follow_speed":"fast"}),
        json!({"output":"stream","crop":"zoom"}),
        json!({"output":"stream","crop":{"mode":"manual","rect":{"x":0.8,"y":0,"w":0.5,"h":1}}}),
        json!({"output":"stream","crop":{"mode":"manual","rect":{"x":0,"y":0,"w":0,"h":1}}}),
        json!({"output":"stream","crop":{"mode":"follow_source","id":"ghost"}}),
        json!({"output":"stream","crop":{"mode":"spin"}}),
    ] {
        assert!(
            !ok(&press(&mut s, 0, "output_format_set", arg.clone())),
            "{arg}"
        );
        assert_eq!(s.project().output_formats, before, "{arg}");
    }
}

#[test]
fn a_format_that_follows_a_source_is_centred_when_the_source_goes() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "source_add",
        json!({"id":"guest","kind":{"type":"phone","peer":"p"}})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "output_format_set",
        json!({"output":"stream","preset":"vertical","crop":{"mode":"follow_source","id":"guest"}})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "source_remove",
        json!({"id":"guest"})
    )));
    assert_eq!(
        s.output_format(OutputKind::Stream).unwrap().crop,
        Crop::Center
    );
    assert!(
        s.project().problems().is_empty(),
        "{:?}",
        s.project().problems()
    );
}

#[test]
fn presets_keep_the_output_formats() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "output_format_set",
        json!({"output":"stream","preset":"vertical"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "preset_save",
        json!({"name":"Vertical show"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "output_format_clear",
        json!({"output":"stream"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "preset_apply",
        json!({"id":"vertical-show"})
    )));
    assert_eq!(s.output_format(OutputKind::Stream).unwrap().height, 1920);
}

#[test]
fn shells_ask_for_thumbnails_and_the_request_expires_unless_renewed() {
    let mut s = studio();
    assert!(items(&s, "thumbnails").is_empty());
    assert!(s.thumbnail_request(0).is_none());
    assert!(ok(&press(
        &mut s,
        secs(1),
        "thumbnails_watch",
        json!({"client":"web","sources":["c1","c2"],"scenes":["wide"],"max_w":160,"fps":5})
    )));
    assert!(ok(&press(
        &mut s,
        secs(1),
        "thumbnails_watch",
        json!({"client":"phone","sources":["c2","cw"],"max_w":240,"fps":8})
    )));
    let r = s.thumbnail_request(secs(2)).unwrap();
    assert_eq!(r.sources, ["c1", "c2", "cw"], "the union, each once");
    assert_eq!(r.scenes, ["wide"]);
    assert_eq!((r.max_w, r.fps), (240, 8), "the larger and the faster");
    let it = &items(&s, "thumbnails")[0];
    assert_eq!(it["fps"], 8);
    // renewing keeps one; the other lapses after 10 s
    assert!(ok(&press(
        &mut s,
        secs(9),
        "thumbnails_watch",
        json!({"client":"web","sources":["c1"],"max_w":160,"fps":5})
    )));
    let r = s.thumbnail_request(secs(12)).unwrap();
    assert_eq!(r.sources, ["c1"]);
    assert_eq!((r.max_w, r.fps), (160, 5));
    assert!(s.thumbnail_request(secs(30)).is_none());
    // unwatching
    assert!(ok(&press(
        &mut s,
        secs(30),
        "thumbnails_watch",
        json!({"sources":["c1"]})
    )));
    assert!(s.thumbnail_request(secs(31)).is_some());
    assert!(ok(&press(
        &mut s,
        secs(31),
        "thumbnails_unwatch",
        json!(null)
    )));
    assert!(s.thumbnail_request(secs(31)).is_none());
    // refusals
    for arg in [
        json!({"sources":["ghost"]}),
        json!({"scenes":["ghost"]}),
        json!({"sources":"c1"}),
        json!({"sources":["c1"],"fps":0}),
        json!({"sources":["c1"],"fps":60}),
        json!({"sources":["c1"],"max_w":8}),
        json!({"sources":["c1"],"max_w":4000}),
    ] {
        assert!(
            !ok(&press(&mut s, secs(40), "thumbnails_watch", arg.clone())),
            "{arg}"
        );
    }
    assert!(s.thumbnail_request(secs(40)).is_none());
}

#[test]
fn thumbnail_versions_tell_a_shell_which_pictures_to_fetch() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        secs(1),
        "thumbnails_watch",
        json!({"sources":["c1","c2"]})
    )));
    let versions = |s: &Studio| items(s, "thumbnails")[0]["versions"].clone();
    assert_eq!(versions(&s), json!({}));
    s.note_thumbnail("c1");
    s.note_thumbnail("c1");
    s.note_thumbnail("c2");
    assert_eq!(versions(&s), json!({"c1":2,"c2":1}));
}
