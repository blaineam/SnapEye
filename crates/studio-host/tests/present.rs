//! The presentation surface through the dispatcher the app uses: import a generated deck, step,
//! jump, clear, edit, add songs and reference text, and read the state the page expects. The
//! autopilot's surface steps the very same show.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use studio_core::ui::{dispatch, Surface};
use studio_host::present::PresentationSurface;
use studio_pilot::host::PilotHost;
use studio_pilot::surface::PilotSurface;

const DECK: &[u8] = include_bytes!("../../studio-slides/tests/decks/basic.pptx");

struct Rig {
    pres: PresentationSurface,
    pilot: PilotSurface,
}

fn rig() -> Rig {
    let host = Arc::new(Mutex::new(PilotHost::default()));
    Rig {
        pres: PresentationSurface::new(host.clone()),
        pilot: PilotSurface(host),
    }
}

fn press(r: &mut Rig, id: &str, arg: Value) -> Value {
    dispatch(
        &mut r.pres,
        1_000_000,
        &json!({"op": "press", "id": id, "arg": arg}),
    )
}

fn ok(r: &mut Rig, id: &str, arg: Value) -> Value {
    let v = press(r, id, arg);
    assert_eq!(v["ok"], true, "{id}: {v}");
    v["state"]["items"][0].clone()
}

fn b64(b: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(b)
}

#[test]
fn import_step_goto_clear_and_edit_through_the_real_host() {
    let mut r = rig();
    let s = ok(&mut r, "pres_enable", json!(true));
    assert_eq!(s["kind"], "presentation");
    assert_eq!(s["enabled"], true);
    assert_eq!(s["playlist"], json!([]));

    // a PowerPoint deck becomes a playlist item with its slides, labelled neutrally
    let s = ok(
        &mut r,
        "pres_import",
        json!({"name": "basic.pptx", "data": b64(DECK)}),
    );
    let item = &s["playlist"][0];
    assert_eq!(item["kind"], "deck");
    assert_eq!(item["kindLabel"], "Deck");
    assert_eq!(item["slides"].as_array().unwrap().len(), 2);
    assert_eq!(item["slides"][0]["text"], "Welcome Home\nWeekly show");
    assert_eq!(item["slides"][0]["notes"], "Greet everyone");
    assert!(s["importReport"]["counts"]["Preserved"].as_u64().unwrap() > 0);
    ok(&mut r, "pres_import_dismiss", Value::Null);

    let id = s["playlist"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(s["live"]["item"], Value::Null);
    let s = ok(&mut r, "pres_step", json!(1));
    assert_eq!(
        (s["live"]["item"].as_str(), s["live"]["slide"].as_u64()),
        (Some(id.as_str()), Some(0))
    );
    let s = ok(&mut r, "pres_step", json!(1));
    assert_eq!(s["live"]["slide"], 1);
    assert_eq!(
        press(&mut r, "pres_step", json!(1))["error"],
        "That was the last slide"
    );
    let s = ok(&mut r, "pres_goto", json!({"item": id, "slide": 0}));
    assert_eq!(s["live"]["slide"], 0);
    assert_eq!(
        press(&mut r, "pres_step", json!(-1))["error"],
        "That's the first slide"
    );
    assert_eq!(
        press(&mut r, "pres_goto", json!({"item": "nope", "slide": 0}))["ok"],
        false
    );

    // clearing text and bringing it back, and black
    let s = ok(&mut r, "pres_clear", json!("text"));
    assert_eq!(s["live"]["cleared"]["text"], true);
    let s = ok(&mut r, "pres_clear", json!("text"));
    assert_eq!(s["live"]["cleared"]["text"], false);
    assert_eq!(
        ok(&mut r, "pres_clear", json!("black"))["live"]["black"],
        true
    );
    assert_eq!(press(&mut r, "pres_clear", json!("sideways"))["ok"], false);

    // an edit sticks, also when the list is rebuilt
    let s = ok(
        &mut r,
        "pres_slide_edit",
        json!({"item": id, "slide": 1, "text": "Changed words"}),
    );
    assert_eq!(s["playlist"][0]["slides"][1]["text"], "Changed words");
    ok(&mut r, "pres_announce_add", json!("Doors open at 6"));
    let s = ok(&mut r, "pres_look_apply", json!("look2"));
    assert_eq!(s["playlist"][0]["slides"][1]["text"], "Changed words");
    assert_eq!(s["playlist"][1]["kind"], "announce");
    assert_eq!(s["playlist"][1]["kindLabel"], "Announcement");
}

#[test]
fn the_autopilot_surface_steps_the_same_show() {
    let mut r = rig();
    ok(&mut r, "pres_announce_add", json!("One"));
    ok(&mut r, "pres_announce_add", json!("Two"));
    let v = dispatch(
        &mut r.pilot,
        0,
        &json!({"op": "press", "id": "slides_next"}),
    );
    assert_eq!(v["ok"], true, "{v}");
    let s = r.pres.state().items[0].clone();
    assert_eq!(s["live"]["slide"], 0);
    assert_eq!(s["live"]["item"], s["playlist"][0]["id"]);
    dispatch(
        &mut r.pilot,
        0,
        &json!({"op": "press", "id": "slides_next"}),
    );
    assert_eq!(
        r.pres.state().items[0]["live"]["item"],
        s["playlist"][1]["id"]
    );
}

#[test]
fn playlist_edits_songs_reference_text_and_countdown() {
    let mut r = rig();
    let a = ok(&mut r, "pres_announce_add", json!("First"))["playlist"][0]["id"].clone();
    ok(&mut r, "pres_announce_add", json!("Second"));
    let s = ok(&mut r, "pres_item_move", json!({"index": 0, "by": 1}));
    assert_eq!(s["playlist"][1]["id"], a);
    let s = ok(&mut r, "pres_item_remove", a.clone());
    assert_eq!(s["playlist"].as_array().unwrap().len(), 1);
    assert_eq!(
        press(&mut r, "pres_announce_add", json!("  "))["error"],
        "Type the announcement"
    );

    let song = json!({"title": "Daily Tune", "author": "Me", "ccli": "42", "sections": [
        {"id": "v1", "name": "Verse 1", "text": "line one\nline two"},
        {"id": "c", "name": "Chorus", "text": "la la\nla la"}], "arrangement": ["v1", "c", "v1"]});
    let s = ok(&mut r, "pres_song_save", song.clone());
    let sid = s["songs"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(s["songs"][0]["ccli"], "42");
    let mut bad = song;
    bad["arrangement"] = json!(["zz"]);
    assert_eq!(press(&mut r, "pres_song_save", bad)["ok"], false);
    let s = ok(&mut r, "pres_song_add", json!(sid));
    let item = s["playlist"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (item["kind"].as_str(), item["kindLabel"].as_str()),
        (Some("song"), Some("Song"))
    );
    assert_eq!(item["slides"].as_array().unwrap().len(), 3);
    // showing the song logs its use
    let live = item["id"].as_str().unwrap();
    let s = ok(&mut r, "pres_trigger", json!(live));
    assert_eq!(s["usage"][0]["title"], "Daily Tune");

    // the user's own reference text file: nothing ships with the app
    assert_eq!(
        press(
            &mut r,
            "pres_scripture_add",
            json!({"ref": "Chapter 1:1", "translation": "mine"})
        )["error"],
        "Pick a reference text"
    );
    let s = ok(
        &mut r,
        "pres_resource_add",
        json!({"name": "mine.txt", "text": "GEN 1:1 In the beginning there was text.\nGEN 1:2 And more text.\n"}),
    );
    assert_eq!(s["translations"][0]["id"], "mine");
    assert_eq!(s["resources"][0]["kind"], "bible");
    let s = ok(
        &mut r,
        "pres_scripture_add",
        json!({"ref": "Genesis 1:1-2", "translation": "mine"}),
    );
    let item = s["playlist"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (item["kind"].as_str(), item["kindLabel"].as_str()),
        (Some("scripture"), Some("Reference"))
    );
    assert!(item["slides"][0]["text"]
        .as_str()
        .unwrap()
        .contains("In the beginning"));
    assert_eq!(
        press(
            &mut r,
            "pres_scripture_add",
            json!({"ref": "Genesis 40:1", "translation": "mine"})
        )["ok"],
        false
    );
    ok(&mut r, "pres_resource_remove", json!("mine"));

    let s = ok(&mut r, "pres_countdown", json!(30));
    assert!(s["countdownLeft"].as_i64().unwrap() > 0);
    let s = ok(&mut r, "pres_countdown", json!(0));
    assert!(s.get("countdownLeft").is_none());
    assert_eq!(
        press(&mut r, "pres_look_apply", json!("zzz"))["error"],
        "No such look"
    );
    let s = ok(
        &mut r,
        "pres_look_save",
        json!({"name": "Mine", "font": "serif", "bg": "#101010", "color": "#eeeeee"}),
    );
    assert_eq!(
        s["look"],
        s["looks"].as_array().unwrap().last().unwrap()["id"]
    );
}
