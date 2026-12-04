//! Planning a show through the protocol: the shows list and its calendar file, presets, pausing
//! the program, and the checks before going live.

mod common;

use serde_json::{json, Value};
use studio_core::bug::Mark;
use studio_core::edit::Origin;
use studio_core::keys::KeyMap;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene};
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_core::transition::Transition;
use studio_core::ui::{dispatch, Surface};

fn press(s: &mut Studio, now: u64, id: &str, arg: Value) -> Value {
    dispatch(s, now, &json!({"op":"press","id":id,"arg":arg}))
}

fn ok(v: &Value) -> bool {
    v["ok"] == true
}

fn studio() -> Studio {
    let mut p = common::project();
    p.default_transition = Transition::Cut;
    let mut s = Studio::new(p);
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

const T0: i64 = 1_800_000_000; // 2027-01-15 08:00:00 UTC

#[test]
fn shows_are_added_edited_duplicated_opened_and_deleted() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "show_add",
        json!({"title":"Weekly show","description":"The usual","starts_at":T0+86400,"duration_min":90,"destinations":["yt","tw"],"notes":"bring the banner"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "show_add",
        json!({"title":"Weekly show"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "show_add",
        json!({"title":"Product demo","id":"demo","starts_at":T0})
    )));
    // ids are made up and unique; the list is in time order, undated last
    let ids: Vec<String> = items(&s, "show")
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, ["demo", "weekly-show", "weekly-show-2"]);
    // upcoming needs the wall clock
    assert!(items(&s, "show")[0]["upcoming"].is_null());
    assert!(ok(&press(&mut s, 0, "wall_clock", json!({"unix":T0+3600}))));
    let up: Vec<Value> = items(&s, "show")
        .iter()
        .map(|i| i["upcoming"].clone())
        .collect();
    assert_eq!(
        up,
        [json!(true), json!(true), json!(true)],
        "the demo ends at T0+1h: still on at T0+1h"
    );
    assert!(ok(&press(&mut s, 0, "wall_clock", json!({"unix":T0+7200}))));
    assert_eq!(items(&s, "show")[0]["upcoming"], false);
    // edit: only what is given changes; null clears
    assert!(ok(&press(
        &mut s,
        0,
        "show_edit",
        json!({"id":"weekly-show","title":"Weekly show (live)","starts_at":null,"duration_min":60})
    )));
    let w = items(&s, "show")
        .into_iter()
        .find(|i| i["id"] == "weekly-show")
        .unwrap();
    assert_eq!(
        (
            w["title"].clone(),
            w["starts_at"].clone(),
            w["duration_min"].clone(),
            w["notes"].clone()
        ),
        (
            json!("Weekly show (live)"),
            Value::Null,
            json!(60),
            json!("bring the banner")
        )
    );
    // duplicate: a copy with no date
    assert!(ok(&press(
        &mut s,
        0,
        "show_duplicate",
        json!({"id":"demo"})
    )));
    let copy = items(&s, "show")
        .into_iter()
        .find(|i| i["id"] == "product-demo-copy")
        .expect("the copy");
    assert_eq!(
        (copy["title"].clone(), copy["starts_at"].clone()),
        (json!("Product demo (copy)"), Value::Null)
    );
    // delete
    assert!(ok(&press(
        &mut s,
        0,
        "show_delete",
        json!({"id":"product-demo-copy"})
    )));
    assert!(items(&s, "show")
        .iter()
        .all(|i| i["id"] != "product-demo-copy"));
    // refusals change nothing
    let before = s.project().shows.clone();
    for (id, arg) in [
        ("show_add", json!({"title":""})),
        ("show_add", json!({})),
        ("show_add", json!({"title":"X","id":"demo"})),
        ("show_add", json!({"title":"X","starts_at":"soon"})),
        ("show_add", json!({"title":"X","duration_min":0})),
        ("show_add", json!({"title":"X","duration_min":2000})),
        ("show_add", json!({"title":"X","destinations":"yt"})),
        ("show_add", json!({"title":"X","preset":"ghost"})),
        ("show_edit", json!({"id":"ghost","title":"Y"})),
        ("show_edit", json!({"id":"demo","title":" "})),
        ("show_delete", json!({"id":"ghost"})),
        ("show_duplicate", json!({"id":"ghost"})),
        ("show_open", json!({"id":"ghost"})),
    ] {
        assert!(!ok(&press(&mut s, 0, id, arg.clone())), "{id} {arg}");
        assert_eq!(s.project().shows, before, "{id} {arg}");
    }
    // the shows are in the project file
    let back = Project::from_json(&s.project().to_json()).unwrap();
    assert_eq!(&back, s.project());
    assert!(!common::project().to_json().contains("\"shows\""));
}

#[test]
fn the_calendar_file_has_one_event_per_dated_show_with_the_right_times() {
    let mut s = studio();
    press(
        &mut s,
        0,
        "show_add",
        json!({"title":"Weekly, show; \"live\"","id":"a","description":"Line one\nLine two","notes":"Notes","starts_at":T0,"duration_min":90}),
    );
    press(&mut s, 0, "show_add", json!({"title":"Undated","id":"b"}));
    press(
        &mut s,
        0,
        "show_add",
        json!({"title":"A very long title that must be folded because the format allows only seventy-five octets on a line","id":"c","starts_at":T0+3600}),
    );
    press(&mut s, 0, "wall_clock", json!({"unix":T0-60}));
    let ics = s.shows_ics();
    assert!(ics.starts_with("BEGIN:VCALENDAR\r\n") && ics.ends_with("END:VCALENDAR\r\n"));
    assert_eq!(
        ics.matches("BEGIN:VEVENT").count(),
        2,
        "undated shows are left out"
    );
    assert_eq!(ics.matches("END:VEVENT").count(), 2);
    assert!(ics.contains("DTSTART:20270115T080000Z\r\n"), "{ics}");
    assert!(ics.contains("DTEND:20270115T093000Z\r\n"), "{ics}");
    assert!(ics.contains("DTSTAMP:20270115T075900Z\r\n"));
    assert!(ics.contains("UID:a@snapeye.local\r\n"));
    assert!(
        ics.contains("SUMMARY:Weekly\\, show\\; \"live\"\r\n"),
        "{ics}"
    );
    assert!(
        ics.contains("DESCRIPTION:Line one\\nLine two\\nNotes\r\n"),
        "{ics}"
    );
    for line in ics.split("\r\n") {
        assert!(
            line.len() <= 75,
            "unfolded line of {} octets: {line}",
            line.len()
        );
    }
    // a folded line continues with a space; unfolded, the long title is whole again
    let unfolded = ics.replace("\r\n ", "");
    assert!(unfolded.contains("SUMMARY:A very long title that must be folded because the format allows only seventy-five octets on a line"));
}

#[test]
fn a_preset_brings_back_scenes_the_bug_the_rundown_and_tells_the_host_the_rest() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Intro","actions":[{"type":"scene","scene":"cam1"}]})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "preset_save",
        json!({"name":"Plain","audio":{"mic1":{"gain":-3.0}},"destinations":["yt"]})
    )));
    assert_eq!(items(&s, "preset")[0]["id"], "plain");
    assert_eq!(items(&s, "preset")[0]["scenes"], 4);
    // change things: more scenes, the bug, another cue
    let mut p = s.project().clone();
    p.scenes.push(Scene {
        id: "both".into(),
        name: "Both".into(),
        layers: vec![Layer::full("c1"), Layer::full("c2")],
    });
    let mut m = Mark::new("bug", "/b/logo.png");
    m.enabled = true;
    p.bug.marks.push(m);
    p.default_transition = Transition::Fade {
        duration_us: 400_000,
    };
    let presets = p.presets.clone();
    let mut s2 = Studio::new(p);
    s2.switch(0, "wide", None, Origin::Manual).unwrap();
    assert_eq!(s2.project().presets, presets);
    assert!(ok(&press(&mut s2, 0, "cue_add", json!({"name":"Extra"}))));
    assert!(ok(&press(
        &mut s2,
        0,
        "preset_save",
        json!({"name":"Busy"})
    )));
    // back to the plain one
    assert!(ok(&press(
        &mut s2,
        secs(1),
        "preset_apply",
        json!({"id":"plain"})
    )));
    assert_eq!(s2.project().scenes.len(), 4);
    assert!(s2.project().bug.marks.is_empty());
    assert_eq!(s2.project().rundown.cues.len(), 1);
    assert_eq!(s2.project().default_transition, Transition::Cut);
    assert_eq!(
        items(&s2, "preset")
            .iter()
            .find(|i| i["active"] == true)
            .unwrap()["id"],
        "plain"
    );
    let host = s2.take_host_cues();
    let audio = host
        .iter()
        .find(|h| h.target == "audio")
        .expect("audio state handed back");
    assert_eq!(audio.payload["state"]["mic1"]["gain"], -3.0);
    assert_eq!(
        host.iter()
            .find(|h| h.target == "destinations")
            .unwrap()
            .payload["only"],
        json!(["yt"])
    );
    // and quick switch the other way
    assert!(ok(&press(
        &mut s2,
        secs(2),
        "preset_apply",
        json!({"id":"busy"})
    )));
    assert_eq!(s2.project().rundown.cues.len(), 2);
    assert_eq!(s2.project().scenes.len(), 5);
    assert!(s2.project().bug.marks[0].enabled);
    // refusals change nothing: unknown preset; a scene on air that the preset lacks; a missing source
    let before = s2.project().clone();
    assert!(!ok(&press(
        &mut s2,
        secs(3),
        "preset_apply",
        json!({"id":"ghost"})
    )));
    s2.switch(secs(3), "both", None, Origin::Manual).unwrap();
    let r = press(&mut s2, secs(3), "preset_apply", json!({"id":"plain"}));
    assert!(
        !ok(&r) && r["error"].as_str().unwrap().contains("on air"),
        "{r}"
    );
    assert_eq!(s2.project(), &before);
    s2.switch(secs(4), "wide", None, Origin::Manual).unwrap();
    assert!(ok(&press(
        &mut s2,
        secs(4),
        "source_add",
        json!({"id":"tmp","kind":{"type":"phone","peer":"p"}})
    )));
    assert!(ok(&press(
        &mut s2,
        secs(4),
        "preset_save",
        json!({"name":"With phone"})
    )));
    assert!(ok(&press(
        &mut s2,
        secs(4),
        "source_remove",
        json!({"id":"tmp"})
    )));
    let r = press(&mut s2, secs(4), "preset_apply", json!({"id":"with-phone"}));
    assert!(
        !ok(&r) && r["error"].as_str().unwrap().contains("not here"),
        "{r}"
    );
    for arg in [json!({"name":" "}), json!({"name":"X","destinations":"yt"})] {
        assert!(!ok(&press(&mut s2, 0, "preset_save", arg.clone())), "{arg}");
    }
    // delete clears a show's link to it
    assert!(ok(&press(
        &mut s2,
        0,
        "show_add",
        json!({"title":"S","id":"s","preset":"busy"})
    )));
    assert!(ok(&press(
        &mut s2,
        0,
        "preset_delete",
        json!({"id":"busy"})
    )));
    assert_eq!(s2.project().shows[0].preset, None);
    assert!(!ok(&press(
        &mut s2,
        0,
        "preset_delete",
        json!({"id":"busy"})
    )));
    // the project file keeps presets
    let back = Project::from_json(&s2.project().to_json()).unwrap();
    assert_eq!(&back, s2.project());
}

#[test]
fn opening_a_show_applies_its_preset_and_destinations() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "preset_save",
        json!({"name":"Plain"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "show_add",
        json!({"title":"Friday","id":"fri","preset":"plain","destinations":["tw","yt"]})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "bug_set",
        json!({"image":"/b/l.png"})
    )));
    assert_eq!(s.project().bug.marks.len(), 1);
    assert!(ok(&press(
        &mut s,
        secs(1),
        "show_open",
        json!({"id":"fri"})
    )));
    assert!(s.project().bug.marks.is_empty(), "the preset was applied");
    assert_eq!(s.open_show().map(String::as_str), Some("fri"));
    assert_eq!(items(&s, "show")[0]["open"], true);
    let host = s.take_host_cues();
    assert_eq!(
        host.iter()
            .find(|h| h.target == "destinations")
            .unwrap()
            .payload["only"],
        json!(["tw", "yt"])
    );
}

#[test]
fn pause_holds_the_program_and_the_recording_pauses_or_goes_on_as_asked() {
    let mut s = studio();
    // nothing to pause on
    let mut bare = common::project();
    bare.scenes.retain(|x| x.id != "standby");
    let mut b = Studio::new(bare);
    b.switch(0, "wide", None, Origin::Manual).unwrap();
    let r = press(&mut b, 0, "pause", json!({}));
    assert!(
        ok(&r),
        "a project with no pause scene gets the pause card: {r}"
    );
    assert_eq!(b.program().map(String::as_str), Some("pause-card"));
    assert!(b.project().sources.iter().any(|x| x.id == "pause_card"
        && x.kind
            == studio_core::scene::SourceKind::Generated {
                name: "pause_card".into()
            }));
    assert!(
        b.project().problems().is_empty(),
        "{:?}",
        b.project().problems()
    );
    assert!(ok(&press(&mut b, secs(1), "pause", json!({}))));
    assert_eq!(b.program().map(String::as_str), Some("wide"));
    assert!(ok(&press(
        &mut s,
        0,
        "pause_set",
        json!({"scene":"standby","recording":"pause"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "pause_set",
        json!({"scene":"ghost"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "pause_set",
        json!({"recording":"later"})
    )));

    // a recording that pauses: 10 s in, pause 5 s, 5 more s
    s.start_recording(secs(100)).unwrap();
    s.switch(secs(104), "cam1", None, Origin::Manual).unwrap();
    assert!(ok(&press(&mut s, secs(110), "pause", json!({}))));
    assert_eq!(s.program().map(String::as_str), Some("standby"));
    assert!(s.is_paused());
    assert!(
        !ok(&press(&mut s, secs(111), "pause", json!({"on":true}))),
        "already paused"
    );
    assert_eq!(items(&s, "pause")[0]["paused"], true);
    assert_eq!(items(&s, "pause")[0]["recording_paused"], true);
    assert!(
        ok(&press(&mut s, secs(115), "pause", json!({}))),
        "toggles back"
    );
    assert_eq!(s.program().map(String::as_str), Some("cam1"));
    assert!(
        !ok(&press(&mut s, secs(116), "pause", json!({"on":false}))),
        "not paused"
    );
    let (list, len) = s.stop_recording(secs(120)).unwrap();
    assert_eq!(len, secs(15), "20 s of show time minus the 5 s pause");
    let segs = list.segments(len);
    let shots: Vec<(&str, u64, u64)> = segs
        .iter()
        .map(|g| (g.scene.as_str(), g.start, g.end))
        .collect();
    assert_eq!(
        shots,
        [("wide", 0, secs(4)), ("cam1", secs(4), secs(15))],
        "the pause is not in the recording"
    );

    // a recording that goes on: the holding scene is in it
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "pause_set",
        json!({"scene":"standby","recording":"continue"})
    )));
    s.start_recording(secs(100)).unwrap();
    assert!(ok(&press(&mut s, secs(110), "pause", json!({}))));
    assert_eq!(items(&s, "pause")[0]["recording_paused"], false);
    assert!(ok(&press(&mut s, secs(115), "pause", json!({}))));
    let (list, len) = s.stop_recording(secs(120)).unwrap();
    assert_eq!(len, secs(20));
    let segs = list.segments(len);
    let shots: Vec<(&str, u64)> = segs.iter().map(|g| (g.scene.as_str(), g.start)).collect();
    assert_eq!(
        shots,
        [("wide", 0), ("standby", secs(10)), ("wide", secs(15))]
    );
    // a one-off choice overrides the setting
    let mut s = studio();
    s.start_recording(0).unwrap();
    assert!(ok(&press(
        &mut s,
        secs(5),
        "pause",
        json!({"scene":"cam2","recording":"continue"})
    )));
    assert_eq!(s.program().map(String::as_str), Some("cam2"));
    assert!(
        !ok(&press(&mut s, secs(5), "pause", json!({"on":true}))),
        "already paused"
    );
    // settings persist
    assert!(ok(&press(
        &mut s,
        0,
        "pause_set",
        json!({"scene":"standby","recording":"continue"})
    )));
    let back = Project::from_json(&s.project().to_json()).unwrap();
    assert_eq!(back.pause, s.project().pause);
    assert!(!common::project().to_json().contains("\"pause\""));
    // the key
    let ids: Vec<String> = s.project().scenes.iter().map(|x| x.id.clone()).collect();
    let keys = KeyMap::defaults(&ids);
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "pause_set",
        json!({"scene":"standby"})
    )));
    assert!(keys.handle(&mut s, secs(1), "Ctrl+H").unwrap());
    assert!(s.is_paused());
    assert!(keys.handle(&mut s, secs(2), "Ctrl+H").unwrap());
    assert!(!s.is_paused());
}

#[test]
fn pausing_on_a_clip_plays_the_clip_and_resuming_returns_to_the_show() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "media_import",
        json!({"id":"loop","path":"/m/loop.mp4","duration_us":secs(4),"clip":false})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "media_clip_add",
        json!({"id":"brb","media":"loop","loop":true})
    )));
    assert!(ok(&press(&mut s, secs(1), "pause", json!({"scene":"brb"}))));
    assert_eq!(s.clip_view("brb", secs(3)).unwrap().position_us, secs(2));
    assert!(ok(&press(&mut s, secs(5), "pause", json!({}))));
    assert_eq!(s.program().map(String::as_str), Some("wide"));
    assert_eq!(
        s.clip_view("brb", secs(6)).unwrap().state,
        studio_core::media::ClipState::Idle
    );
}

fn inputs(extra: Value) -> Value {
    let mut v = json!({
        "mode":"both",
        "destinations":[{"id":"yt","name":"Video site","enabled":true,"key_present":true}],
        "disk_free_bytes": 200_000_000_000u64, "record_kbps": 8000, "expected_minutes": 60,
        "audio_peak_db": -12.0,
        "sources_live": {"c1":true,"c2":true,"cw":true,"cs":true},
        "upload_kbps": 20000, "stream_kbps": 6000
    });
    for (k, x) in extra.as_object().cloned().unwrap_or_default() {
        v[k] = x;
    }
    v
}

fn status(s: &Studio, id: &str) -> String {
    let p = items(s, "preflight");
    p[0]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .map(|c| c["status"].as_str().unwrap().to_string())
        .unwrap_or_else(|| "absent".into())
}

#[test]
fn the_preflight_list_says_pass_warn_or_fail_in_plain_words() {
    let mut s = studio();
    // before the host says anything: it cannot be ready
    let p = &items(&s, "preflight")[0];
    assert_eq!(p["known"], false);
    assert_eq!(p["ready"], false);
    assert_eq!(status(&s, "destinations"), "fail");
    // everything good
    assert!(ok(&press(&mut s, 0, "preflight_inputs", inputs(json!({})))));
    let p = &items(&s, "preflight")[0];
    assert_eq!(
        (p["known"].clone(), p["ready"].clone()),
        (json!(true), json!(true)),
        "{p}"
    );
    for id in [
        "program",
        "destinations",
        "keys",
        "disk",
        "audio",
        "cameras",
        "network",
        "project",
    ] {
        assert_eq!(status(&s, id), "pass", "{id}: {p}");
    }
    // every check has words
    for c in p["checks"].as_array().unwrap() {
        assert!(
            !c["title"].as_str().unwrap().is_empty() && !c["detail"].as_str().unwrap().is_empty()
        );
    }
    // one thing at a time
    let cases: Vec<(&str, Value, &str, &str)> = vec![
        (
            "no destination turned on",
            inputs(json!({"destinations":[{"id":"yt","enabled":false,"key_present":true}]})),
            "destinations",
            "fail",
        ),
        (
            "no destinations at all",
            inputs(json!({"destinations":[]})),
            "destinations",
            "fail",
        ),
        (
            "a key missing",
            inputs(
                json!({"destinations":[{"id":"yt","name":"Video site","enabled":true,"key_present":false}]}),
            ),
            "keys",
            "fail",
        ),
        (
            "disk too small",
            inputs(json!({"disk_free_bytes": 1_000_000_000u64})),
            "disk",
            "fail",
        ),
        (
            "disk tight",
            inputs(json!({"disk_free_bytes": 5_000_000_000u64})),
            "disk",
            "warn",
        ),
        (
            "disk unknown",
            inputs(json!({"disk_free_bytes": null})),
            "disk",
            "warn",
        ),
        (
            "no sound",
            inputs(json!({"audio_peak_db": -80.0})),
            "audio",
            "fail",
        ),
        (
            "quiet",
            inputs(json!({"audio_peak_db": -50.0})),
            "audio",
            "warn",
        ),
        (
            "sound unknown",
            inputs(json!({"audio_peak_db": null})),
            "audio",
            "warn",
        ),
        (
            "camera on air is down",
            inputs(json!({"sources_live": {"c1":true,"c2":true,"cw":false,"cs":true}})),
            "cameras",
            "fail",
        ),
        (
            "camera off air is down",
            inputs(json!({"sources_live": {"c1":false,"c2":true,"cw":true,"cs":true}})),
            "cameras",
            "warn",
        ),
        (
            "cameras not checked",
            inputs(json!({"sources_live": {}})),
            "cameras",
            "warn",
        ),
        (
            "upload too slow",
            inputs(json!({"upload_kbps": 4000})),
            "network",
            "fail",
        ),
        (
            "upload tight",
            inputs(json!({"upload_kbps": 7000})),
            "network",
            "warn",
        ),
        (
            "upload unknown",
            inputs(json!({"upload_kbps": null})),
            "network",
            "warn",
        ),
    ];
    for (what, inp, check, want) in cases {
        assert!(ok(&press(&mut s, 0, "preflight_inputs", inp)), "{what}");
        assert_eq!(
            status(&s, check),
            want,
            "{what}: {:?}",
            items(&s, "preflight")[0]["checks"]
        );
        let ready = items(&s, "preflight")[0]["ready"].clone();
        assert_eq!(
            ready,
            json!(want != "fail"),
            "{what}: ready follows the fails"
        );
    }
    // recording only: no destination or upload needed
    assert!(ok(&press(
        &mut s,
        0,
        "preflight_inputs",
        inputs(json!({"mode":"record","destinations":[],"upload_kbps":null}))
    )));
    assert_eq!(status(&s, "destinations"), "pass");
    assert_eq!(status(&s, "network"), "absent");
    assert_eq!(items(&s, "preflight")[0]["ready"], true);
    // stream only: no disk check
    assert!(ok(&press(
        &mut s,
        0,
        "preflight_inputs",
        inputs(json!({"mode":"stream"}))
    )));
    assert_eq!(status(&s, "disk"), "absent");
    // nothing on the program
    let mut empty = Studio::new(common::project());
    assert!(ok(&press(
        &mut empty,
        0,
        "preflight_inputs",
        inputs(json!({}))
    )));
    assert_eq!(status(&empty, "program"), "fail");
    // a problem in the project is a warning with words
    let mut p = common::project();
    p.rundown.cues.push(studio_core::rundown::Cue {
        id: "c".into(),
        name: "c".into(),
        actions: vec![studio_core::rundown::CueAction::Scene {
            scene: "ghost".into(),
            transition: None,
        }],
        timer_us: None,
    });
    let mut bad = Studio::new(p);
    bad.switch(0, "wide", None, Origin::Manual).unwrap();
    assert!(ok(&press(
        &mut bad,
        0,
        "preflight_inputs",
        inputs(json!({}))
    )));
    assert_eq!(status(&bad, "project"), "warn");
    // bad facts are refused
    let mut s = studio();
    assert!(!ok(&press(
        &mut s,
        0,
        "preflight_inputs",
        json!({"mode":"sideways"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "preflight_inputs",
        json!({"disk_free_bytes":"lots"})
    )));
    // an open show's length sets the disk estimate
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "show_add",
        json!({"id":"long","title":"Long","duration_min":600})
    )));
    assert!(ok(&press(&mut s, 0, "show_open", json!({"id":"long"}))));
    let mut inp = inputs(json!({"disk_free_bytes": 30_000_000_000u64}));
    inp.as_object_mut().unwrap().remove("expected_minutes");
    assert!(ok(&press(&mut s, 0, "preflight_inputs", inp)));
    assert_eq!(status(&s, "disk"), "fail", "10 hours at 8 Mbps is 36 GB");
}

#[test]
fn the_pause_card_has_words_a_logo_and_a_countdown_and_audio_only_has_its_scene() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        secs(10),
        "pause_card_set",
        json!({"message":"Back in five","logo":"/b/logo.png","countdown_s":300})
    )));
    let (m, l, c) = s.pause_card();
    assert_eq!(
        (m, l, c),
        ("Back in five", Some("/b/logo.png"), Some(secs(310)))
    );
    let it = &items(&s, "pause_card")[0];
    assert_eq!(
        (it["message"].clone(), it["countdown_to_us"].clone()),
        (json!("Back in five"), json!(secs(310)))
    );
    // only what is given changes; null or zero clears
    assert!(ok(&press(
        &mut s,
        secs(20),
        "pause_card_set",
        json!({"message":"Almost there"})
    )));
    assert_eq!(s.pause_card().2, Some(secs(310)));
    assert!(ok(&press(
        &mut s,
        secs(20),
        "pause_card_set",
        json!({"countdown_s":0,"logo":null})
    )));
    assert_eq!((s.pause_card().1, s.pause_card().2), (None, None));
    // the words and logo are saved with the project; the countdown is not
    assert!(ok(&press(
        &mut s,
        secs(30),
        "pause_card_set",
        json!({"logo":"/b/l.svg","countdown_s":60})
    )));
    let back = Project::from_json(&s.project().to_json()).unwrap();
    assert_eq!(back.pause.card.message, "Almost there");
    assert_eq!(Studio::new(back).pause_card().2, None);
    let before = s.project().pause.clone();
    for arg in [
        json!({"message":"x".repeat(201)}),
        json!({"message":5}),
        json!({"logo":"/b/l.bmp"}),
        json!({"logo":7}),
        json!({"countdown_s":-1}),
        json!({"countdown_s":100000}),
        json!({"countdown_s":"soon"}),
    ] {
        assert!(
            !ok(&press(&mut s, secs(31), "pause_card_set", arg.clone())),
            "{arg}"
        );
        assert_eq!(s.project().pause, before, "{arg}");
    }
    // the scenes over the engine's own pictures, made once
    assert!(ok(&press(
        &mut s,
        0,
        "builtin_scene_add",
        json!({"source":"pause_card"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "builtin_scene_add",
        json!({"source":"pause_card"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "builtin_scene_add",
        json!({"source":"visualizer"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "builtin_scene_add",
        json!({"source":"camera"})
    )));
    for id in ["pause-card", "audio-only"] {
        assert_eq!(
            s.project().scenes.iter().filter(|x| x.id == id).count(),
            1,
            "{id}"
        );
    }
    assert!(s.project().sources.iter().any(|x| x.id == "visualizer"));
    assert!(s.project().problems().is_empty());
    // and the audio-only scene can be taken like any other
    assert!(ok(&press(&mut s, 0, "preview:audio-only", json!(null))));
}

#[test]
fn the_built_in_scenes_are_named_hidden_until_used_and_the_visualizer_has_a_style() {
    let mut s = studio();
    let mut p = s.project().clone();
    p.add_builtin_scenes();
    p.add_builtin_scenes();
    assert_eq!(
        p.scenes
            .iter()
            .filter(|x| x.id == "pause-card" || x.id == "audio-only")
            .count(),
        2,
        "made once"
    );
    assert_eq!(
        p.scenes.iter().find(|x| x.id == "pause-card").unwrap().name,
        "Paused"
    );
    assert!(p.problems().is_empty());
    let mut s2 = Studio::new(p);
    s2.switch(0, "wide", None, Origin::Manual).unwrap();
    let hidden = |s: &Studio, id: &str| {
        items(s, "scene")
            .into_iter()
            .find(|i| i["id"] == id)
            .unwrap()["hidden"]
            .clone()
    };
    assert_eq!(
        (
            hidden(&s2, "pause-card"),
            hidden(&s2, "audio-only"),
            hidden(&s2, "wide")
        ),
        (json!(true), json!(true), json!(false))
    );
    // used: in preview, on air through a pause, named by a cue
    assert!(ok(&press(&mut s2, 0, "preview:audio-only", json!(null))));
    assert_eq!(hidden(&s2, "audio-only"), json!(false));
    assert!(ok(&press(
        &mut s2,
        secs(1),
        "pause",
        json!({"scene":"pause-card"})
    )));
    assert_eq!(hidden(&s2, "pause-card"), json!(false));
    assert!(ok(&press(&mut s2, secs(2), "pause", json!({}))));
    assert_eq!(
        hidden(&s2, "pause-card"),
        json!(true),
        "back to hidden once it is off air"
    );
    assert!(ok(&press(
        &mut s2,
        secs(2),
        "cue_add",
        json!({"name":"Break","actions":[{"type":"scene","scene":"pause-card"}]})
    )));
    assert_eq!(hidden(&s2, "pause-card"), json!(false));
    // pausing on the "Paused" scene shows the card source
    assert_eq!(
        s2.project()
            .scenes
            .iter()
            .find(|x| x.id == "pause-card")
            .unwrap()
            .layers[0]
            .source,
        "pause_card"
    );
    // the visualizer style
    assert_eq!(
        s2.visualizer_style(),
        studio_core::show::VisualizerStyle::Bars
    );
    assert!(ok(&press(
        &mut s2,
        0,
        "visualizer_set",
        json!({"style":"wave"})
    )));
    assert_eq!(items(&s2, "visualizer")[0]["style"], "wave");
    assert!(!ok(&press(
        &mut s2,
        0,
        "visualizer_set",
        json!({"style":"fireworks"})
    )));
    let back = Project::from_json(&s2.project().to_json()).unwrap();
    assert_eq!(back.visualizer, studio_core::show::VisualizerStyle::Wave);
    assert!(!common::project().to_json().contains("visualizer"));
    let _ = &mut s;
}
