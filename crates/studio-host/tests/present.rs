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

fn http_get(addr: &str, path: &str) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut out = vec![];
    let _ = s.read_to_end(&mut out);
    out
}

#[test]
fn outputs_browser_registered_and_stage_layouts_through_the_real_host() {
    use studio_host::present::OutputSpec;
    use studio_slides::output::MemoryOutput;
    let mut r = rig();
    let tick = r.pres.ticker();
    ok(&mut r, "pres_announce_add", json!("On screen"));

    // a shell registers a screen it can reach; the page lists it and turns it on
    let mem = MemoryOutput::new(320, 180);
    let kept = mem.clone();
    r.pres.register_output(
        OutputSpec {
            id: "screen1".into(),
            name: "Screen 1".into(),
            kind: "display".into(),
            address: None,
            unavailable: None,
        },
        "slides",
        Box::new(move || Ok(Box::new(kept.clone()))),
    );
    let s = ok(&mut r, "pres_output", json!({"id": "screen1", "on": true}));
    let o = s["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "screen1")
        .unwrap()
        .clone();
    assert_eq!(
        (o["on"].clone(), o["kind"].clone()),
        (json!(true), json!("display"))
    );
    ok(&mut r, "pres_step", json!(1));
    tick.tick(2_000_000);
    assert!(mem.count() >= 1, "the screen drew the slide");
    // stage content with a role redraws with that role's layout
    let s = ok(
        &mut r,
        "pres_output",
        json!({"id": "screen1", "content": "stage", "role": "preacher"}),
    );
    assert_eq!(
        s["outputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == "screen1")
            .unwrap()["role"],
        "preacher"
    );
    assert_eq!(
        press(
            &mut r,
            "pres_output",
            json!({"id": "screen1", "content": "wide"})
        )["error"],
        "Pick slides, stage or key"
    );
    assert_eq!(
        press(&mut r, "pres_output", json!({"id": "nope"}))["error"],
        "No such output"
    );
    assert_eq!(
        press(
            &mut r,
            "pres_output",
            json!({"id": "screen1", "role": "king"})
        )["error"],
        "No such role"
    );
    ok(&mut r, "pres_identify", json!("screen1"));
    assert_eq!(
        press(&mut r, "pres_identify", json!("browser-slides"))["error"],
        "Only screens can show their number"
    );
    ok(&mut r, "pres_identify_stop", Value::Null);
    ok(&mut r, "pres_output", json!({"id": "screen1", "on": false}));

    // roles carry neutral labels; the stage layout can be edited and bad ones are refused
    let s = ok(&mut r, "pres_clock_offset", json!(-300));
    let roles = s["roles"].as_array().unwrap();
    let labels: Vec<&str> = roles
        .iter()
        .map(|x| x["roleLabel"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Lead", "Speaker", "Band", "Tech"]);
    let s = ok(
        &mut r,
        "pres_stage_set",
        json!({"role": "band", "elements": [{"id": "a", "kind": "current", "rect": [0.0, 0.0, 1.0, 0.5]}]}),
    );
    let band = s["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "band")
        .unwrap()
        .clone();
    assert_eq!(band["elements"].as_array().unwrap().len(), 1);
    assert_eq!(
        press(
            &mut r,
            "pres_stage_set",
            json!({"elements": [{"kind": "current", "rect": [0, 0, 1]}]})
        )["error"],
        "A stage element needs a position"
    );
    ok(
        &mut r,
        "pres_stage_set",
        json!({"elements": [{"id": "x", "kind": "current", "rect": [0.0, 0.0, 1.0, 1.0]}]}),
    );

    // the built-in browser output serves the picture to any TV or tablet
    let s = ok(
        &mut r,
        "pres_output",
        json!({"id": "browser-slides", "on": true}),
    );
    let addr = s["outputs"][0]["address"].as_str().unwrap().to_owned();
    assert!(addr.contains("view=slides"), "{addr}");
    let rest = addr.strip_prefix("http://").unwrap();
    let (hostport, query) = rest.split_once("/?").unwrap();
    let port = hostport.rsplit(':').next().unwrap();
    let token = query.split('&').next().unwrap().trim_start_matches("t=");
    tick.tick(3_000_000);
    let reply = http_get(
        &format!("127.0.0.1:{port}"),
        &format!("/frame/slides.png?t={token}"),
    );
    let text = String::from_utf8_lossy(&reply[..reply.len().min(40)]).to_string();
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert!(
        reply.windows(4).any(|w| w == [0x89, b'P', b'N', b'G']),
        "a PNG picture came back"
    );
    let denied = http_get(&format!("127.0.0.1:{port}"), "/frame/slides.png?t=wrong");
    assert!(
        String::from_utf8_lossy(&denied[..denied.len().min(20)]).contains("40"),
        "a wrong token is refused"
    );
    ok(
        &mut r,
        "pres_output",
        json!({"id": "browser-slides", "on": false}),
    );
}

#[test]
fn autopilot_state_and_presses_use_the_shared_show() {
    let mut r = rig();
    let s = ok(&mut r, "pres_enable", json!(true));
    assert_eq!(s["autopilot"]["status"], "disarmed");
    assert_eq!(
        press(&mut r, "auto_arm", json!({"on": true}))["error"],
        "Add something to the playlist first"
    );
    ok(&mut r, "pres_announce_add", json!("A"));
    let s = ok(
        &mut r,
        "auto_sensitivity",
        json!({"event": "lyrics", "value": 0.8}),
    );
    assert!((s["autopilot"]["sensitivity"]["lyrics"].as_f64().unwrap() - 0.8).abs() < 1e-6);
    assert_eq!(
        press(
            &mut r,
            "auto_sensitivity",
            json!({"event": "dance", "value": 0.8})
        )["ok"],
        false
    );
    assert_eq!(
        press(&mut r, "auto_undo", Value::Null)["error"],
        "Nothing to undo"
    );
    assert_eq!(
        press(&mut r, "auto_test", json!({"recording": "x"}))["ok"],
        false
    );
}

#[test]
fn propresenter_documents_import_with_a_report() {
    use studio_import_propresenter::fixtures as fx;
    let mut r = rig();
    let pro = fx::encode(&fx::song(
        "Daily Tune",
        &[
            ("Verse 1", &[&["line one", "line two"]]),
            ("Chorus", &[&["la la"]]),
        ],
        &[("Main", &["Verse 1", "Chorus", "Verse 1"])],
    ));
    let s = ok(
        &mut r,
        "pres_import",
        json!({"name": "Daily Tune.pro", "data": b64(&pro)}),
    );
    let item = &s["playlist"][0];
    assert_eq!(item["kind"], "deck");
    assert!(item["name"].as_str().unwrap().contains("Daily Tune"));
    assert_eq!(
        item["slides"].as_array().unwrap().len(),
        3,
        "the arrangement order is kept"
    );
    assert!(item["slides"][0]["text"]
        .as_str()
        .unwrap()
        .contains("line one"));
    assert!(!s["importReport"]["items"].as_array().unwrap().is_empty());
    assert_eq!(
        s["songs"].as_array().unwrap().len(),
        1,
        "lyrics also reach the song library"
    );

    let six = fx::pro6_song("Old Tune", "words here");
    let s = ok(
        &mut r,
        "pres_import",
        json!({"name": "Old Tune.pro6", "text": six}),
    );
    assert_eq!(s["playlist"].as_array().unwrap().len(), 2);
    assert_eq!(
        press(&mut r, "pres_import", json!({"name": "x.key", "text": "x"}))["ok"],
        false
    );
    assert_eq!(
        press(
            &mut r,
            "pres_import",
            json!({"name": "bad.pro", "text": "not a file"})
        )["ok"],
        false
    );
}

#[test]
fn a_project_saves_and_opens_with_everything_in_it() {
    let dir = std::env::temp_dir().join(format!("snapeye-pres-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("show.json");
    let mut a = rig();
    ok(
        &mut a,
        "pres_import",
        json!({"name": "basic.pptx", "data": b64(DECK)}),
    );
    ok(&mut a, "pres_announce_add", json!("Doors open at 6"));
    ok(
        &mut a,
        "pres_song_save",
        json!({"title": "Daily Tune", "sections": [{"id": "v1", "name": "Verse 1", "text": "one\ntwo"}], "arrangement": ["v1"]}),
    );
    let id = ok(
        &mut a,
        "pres_look_save",
        json!({"name": "Mine", "bg": "#202020", "color": "#ffffff"}),
    )["playlist"][0]["id"]
        .clone();
    ok(
        &mut a,
        "pres_slide_edit",
        json!({"item": id, "slide": 0, "text": "Edited words"}),
    );
    ok(
        &mut a,
        "pres_project_save",
        json!({"path": file.to_str().unwrap()}),
    );

    let mut b = rig();
    let s = ok(
        &mut b,
        "pres_project_open",
        json!({"path": file.to_str().unwrap()}),
    );
    assert_eq!(s["playlist"].as_array().unwrap().len(), 2);
    assert_eq!(s["playlist"][0]["slides"][0]["text"], "Edited words");
    assert_eq!(s["songs"][0]["title"], "Daily Tune");
    assert_eq!(s["looks"].as_array().unwrap().len(), 3);
    assert_eq!(
        press(
            &mut b,
            "pres_project_open",
            json!({"path": "/nonexistent/x.json"})
        )["ok"],
        false
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_program_layer_reaches_the_compositor_source() {
    use studio_video::sources::VideoSource;
    let mut r = rig();
    let tick = r.pres.ticker();
    let mut src = tick.program_source();
    ok(&mut r, "pres_announce_add", json!("Lower third words"));
    let s = ok(&mut r, "pres_program", json!({"on": true, "mode": "lower"}));
    assert_eq!(s["program"], json!({"on": true, "mode": "lower"}));
    assert_eq!(
        press(&mut r, "pres_program", json!({"mode": "wide"}))["error"],
        "Pick full screen, lower third or luma key"
    );
    assert!(src.poll(0).is_none(), "nothing before the first slide");
    ok(&mut r, "pres_step", json!(1));
    tick.tick(1_000_000);
    let f = src.poll(1_000_000).expect("a picture of the slide");
    assert_eq!((f.width, f.height), (1280, 720));
    let alpha = |x: usize, y: usize| f.rgba[(y * f.width as usize + x) * 4 + 3];
    assert_eq!(
        alpha(0, 0),
        0,
        "lyrics over video: the layer is transparent where there are no words"
    );
    assert!(
        f.rgba.chunks(4).any(|p| p[3] > 0),
        "and opaque where the words are"
    );
    assert!(
        src.poll(1_000_001).is_none(),
        "an unchanged show is not sent again"
    );
    // the whole slide for a luma key
    ok(&mut r, "pres_program", json!({"mode": "luma"}));
    tick.tick(2_000_000);
    let f = src.poll(2_000_000).expect("the whole slide");
    assert_eq!(f.rgba[3], 255, "luma and full draw the whole slide");
    ok(&mut r, "pres_program", json!({"on": false}));
}

#[test]
fn a_chromecast_found_on_the_network_is_listed_and_an_unreachable_one_says_so() {
    use studio_slides_out::mdns;
    let responder = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let target = responder.local_addr().unwrap();
    // a device whose port nothing listens on
    let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = dead.local_addr().unwrap().port();
    drop(dead);
    let reply = mdns::build_response(
        "Chromecast-abc",
        "abc-host.local",
        "127.0.0.1".parse().unwrap(),
        port,
        &[("fn", "Lobby TV"), ("md", "Chromecast"), ("id", "abc123")],
    );
    std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        let (_, from) = responder.recv_from(&mut buf).unwrap();
        responder.send_to(&reply, from).unwrap();
    });
    let mut r = rig();
    r.pres.set_discovery_target(target);
    let s = ok(&mut r, "pres_cast_scan", Value::Null);
    let o = s["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["kind"] == "cast")
        .expect("the TV is listed")
        .clone();
    assert_eq!(o["name"], "Chromecast: Lobby TV");
    assert_eq!(o["on"], false);
    let v = press(&mut r, "pres_output", json!({"id": o["id"], "on": true}));
    assert_eq!(v["ok"], false);
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("Lobby TV did not answer"),
        "{v}"
    );
    let o = r.pres.state().items[0]["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["kind"] == "cast")
        .unwrap()
        .clone();
    assert_eq!(o["on"], false, "it stays off and says why");
    assert!(o["problem"].as_str().unwrap().contains("did not answer"));
}

#[test]
fn ndi_and_airplay_are_listed_honestly() {
    let mut r = rig();
    let s = ok(&mut r, "pres_enable", json!(true));
    let outs = s["outputs"].as_array().unwrap();
    let ndi = outs
        .iter()
        .find(|o| o["id"] == "ndi")
        .expect("NDI is listed");
    assert_eq!(ndi["kind"], "ndi");
    // without the NDI runtime installed, turning it on says what to install and stays off
    let v = press(&mut r, "pres_output", json!({"id": "ndi", "on": true}));
    if v["ok"] == false {
        assert!(
            v["error"]
                .as_str()
                .unwrap()
                .contains("NDI is not available"),
            "{v}"
        );
        let o = r.pres.state().items[0]["outputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == "ndi")
            .unwrap()
            .clone();
        assert_eq!(o["on"], false);
    } else {
        ok(&mut r, "pres_output", json!({"id": "ndi", "on": false}));
    }
    // AirPlay: on Windows and Linux it is listed as unavailable with the reason and the alternatives
    if let Some(a) = outs.iter().find(|o| o["id"] == "airplay") {
        assert!(a["problem"].as_str().unwrap().contains("Browser"), "{a}");
        assert_eq!(
            press(&mut r, "pres_output", json!({"id": "airplay", "on": true}))["ok"],
            false
        );
    }
}
