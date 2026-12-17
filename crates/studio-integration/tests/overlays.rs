//! The overlay library, guests and comments through the protocol.

mod common;

use serde_json::{json, Value};
use studio_core::bug::OutputKind;
use studio_core::edit::{Origin, OverlayOp};
use studio_core::edl::{to_cmx3600, EdlOptions};
use studio_core::overlay::{Overlay, Phase, PRESETS};
use studio_core::project::Project;
use studio_core::rundown::{Cue, CueAction, Rundown};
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

fn item(s: &Studio, kind: &str, id: &str) -> Value {
    items(s, kind)
        .into_iter()
        .find(|i| i["id"] == id)
        .unwrap_or(Value::Null)
}

fn layers(s: &Studio, t: u64) -> Vec<studio_core::overlay::OverlayDraw> {
    s.overlay_layers(t, OutputKind::Stream)
}

#[test]
fn every_preset_makes_a_sound_overlay_and_bad_ones_are_refused() {
    let mut s = studio();
    assert_eq!(items(&s, "overlay_preset").len(), PRESETS.len());
    for p in &PRESETS {
        let mut arg = json!({"preset": p.id, "id": p.id});
        if p.id == "image-corner" {
            arg["image"] = json!("/o/anim.gif");
        }
        let r = press(&mut s, 0, "overlay_add", arg);
        assert!(ok(&r), "{}: {r}", p.id);
    }
    assert_eq!(items(&s, "overlay").len(), PRESETS.len());
    assert!(
        s.project().problems().is_empty(),
        "{:?}",
        s.project().problems()
    );
    // an id is made from the name, and kept unique
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"banner-top","name":"Big news"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"banner-top","name":"Big news"})
    )));
    assert!(
        !item(&s, "overlay", "big-news").is_null() && !item(&s, "overlay", "big-news-2").is_null()
    );
    // refusals change nothing
    let before = s.project().overlays.clone();
    for arg in [
        json!({"preset":"ghost"}),
        json!({}),
        json!({"preset":"banner-top","id":"banner-top"}),
        json!({"preset":"banner-top","size_pct":0}),
        json!({"preset":"banner-top","margin_pct":50}),
        json!({"preset":"banner-top","opacity":2}),
        json!({"preset":"banner-top","anchor":"middle"}),
        json!({"preset":"banner-top","anim_in":{"kind":"spin"}}),
        json!({"preset":"banner-top","anim_in":{"kind":"fade","duration_ms":9000}}),
        json!({"preset":"banner-top","hold_ms":0}),
        json!({"preset":"banner-top","outputs":{"fax":true}}),
        json!({"preset":"banner-top","image":"/o/x.bmp"}),
        json!({"preset":"ticker-bottom","id":"t2","ticker":{"items":[]}}),
        json!({"preset":"countdown-corner","id":"c2","countdown":null}),
        json!({"preset":"countdown-corner","id":"c3","countdown":{"duration_ms":0}}),
    ] {
        assert!(!ok(&press(&mut s, 0, "overlay_add", arg.clone())), "{arg}");
        assert_eq!(s.project().overlays, before, "{arg}");
    }
    // A picture overlay is added before its picture is chosen (the editor is where the file is picked):
    // it waits, draws nothing, and cannot go on air until it has one.
    let r = press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"image-corner","id":"nopic"}),
    );
    assert!(ok(&r), "{r}");
    assert!(item(&s, "overlay", "nopic")["image"].is_null());
    let r = press(&mut s, 0, "overlay_show", json!({"id":"nopic"}));
    assert!(!ok(&r), "{r}");
    assert_eq!(r["error"], "choose a picture first");
    assert_eq!(item(&s, "overlay", "nopic")["on"], false);
    assert!(layers(&s, 1_000_000)
        .iter()
        .all(|d| d.overlay.id != "nopic"));
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_edit",
        json!({"id":"nopic","image":"/o/logo.png"})
    )));
    assert!(ok(&press(&mut s, 0, "overlay_show", json!({"id":"nopic"}))));
    assert_eq!(item(&s, "overlay", "nopic")["on"], true);
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_delete",
        json!({"id":"nopic"})
    )));
    assert_eq!(s.project().overlays, before);
    assert!(!ok(&press(
        &mut s,
        0,
        "overlay_edit",
        json!({"id":"ghost","name":"x"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "overlay_edit",
        json!({"id":"banner-top","size_pct":900})
    )));
    assert_eq!(s.project().overlays, before);
    // the project file keeps them; what is on air is not saved
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_show",
        json!({"id":"banner-top"})
    )));
    let back = Project::from_json(&s.project().to_json()).unwrap();
    assert_eq!(&back, s.project());
    assert!(!Studio::new(back).overlay_on("banner-top"));
    assert!(!common::project().to_json().contains("\"overlays\""));
}

#[test]
fn an_overlay_animates_in_holds_and_animates_out_on_the_outputs_it_names() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"lower-third-classic","id":"lt","fields":{"title":"Ann Lee","subtitle":"Host"},"outputs":{"recording":false}})
    )));
    assert!(layers(&s, 0).is_empty());
    // show with new words; they stay
    assert!(ok(&press(
        &mut s,
        secs(10),
        "overlay_show",
        json!({"id":"lt","fields":{"title":"Bo Park"}})
    )));
    assert_eq!(item(&s, "overlay", "lt")["fields"]["title"], "Bo Park");
    assert_eq!(item(&s, "overlay", "lt")["fields"]["subtitle"], "Host");
    let d = &layers(&s, secs(10))[0];
    assert_eq!((d.phase, d.alpha), (Phase::In, 0.0));
    assert_eq!(d.lines, ["Bo Park", "Host"]);
    let mid = &layers(&s, secs(10) + 200_000)[0];
    assert!(
        mid.alpha > 0.4 && mid.alpha < 0.6 && mid.dx < 0.0,
        "{mid:?}"
    );
    let held = &layers(&s, secs(12))[0];
    assert_eq!(
        (held.phase, held.alpha, held.dx, held.scale),
        (Phase::Hold, 1.0, 0.0, 1.0)
    );
    // it is not on the recording output, but is on the others
    assert!(s.overlay_layers(secs(12), OutputKind::Recording).is_empty());
    assert!(!s.overlay_layers(secs(12), OutputKind::Ndi).is_empty());
    // the rectangle keeps the shape asked for, in the corner
    let r = held.rect((1920, 1080), (760, 190));
    assert!(
        (r.w - 0.38).abs() < 1e-4 && r.x > 0.0 && r.y + r.h < 1.0 && r.y > 0.5,
        "{r:?}"
    );
    // out: slides away and is gone
    assert!(ok(&press(
        &mut s,
        secs(20),
        "overlay_hide",
        json!({"id":"lt"})
    )));
    let out = &layers(&s, secs(20) + 150_000)[0];
    assert_eq!(out.phase, Phase::Out);
    assert!(out.alpha < 1.0 && out.alpha > 0.0);
    assert!(layers(&s, secs(21)).is_empty());
    s.tick(secs(21)).unwrap();
    assert!(!s.overlay_on("lt"));
    assert_eq!(item(&s, "overlay", "lt")["on"], false);
    // toggle by id (what a key binding sends)
    assert!(ok(&press(
        &mut s,
        secs(30),
        "overlay_toggle:lt",
        json!(null)
    )));
    assert!(s.overlay_on("lt"));
    assert!(ok(&press(
        &mut s,
        secs(31),
        "overlay_toggle:lt",
        json!(null)
    )));
    assert!(!s.overlay_on("lt"));
    assert!(!ok(&press(
        &mut s,
        secs(31),
        "overlay_toggle:ghost",
        json!(null)
    )));
    assert!(!ok(&press(
        &mut s,
        secs(31),
        "overlay_show",
        json!({"id":"ghost"})
    )));
    assert!(!ok(&press(
        &mut s,
        secs(31),
        "overlay_hide",
        json!({"id":"ghost"})
    )));
}

#[test]
fn countdowns_tickers_and_holds_run_by_themselves() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"countdown-corner","id":"cd","countdown":{"duration_ms":90_000,"hide_at_zero":true},"fields":{"label":"Back in"}})
    )));
    assert!(ok(&press(
        &mut s,
        secs(100),
        "overlay_show",
        json!({"id":"cd"})
    )));
    assert_eq!(layers(&s, secs(100))[0].lines, ["Back in", "01:30"]);
    assert_eq!(layers(&s, secs(100) + secs(30))[0].lines[1], "01:00");
    assert_eq!(
        layers(&s, secs(100) + secs(89) + 500_000)[0].lines[1],
        "00:01"
    );
    s.tick(secs(100) + secs(91)).unwrap();
    assert!(!s.overlay_on("cd"), "taken down at zero");
    s.tick(secs(100) + secs(92)).unwrap();
    assert!(layers(&s, secs(100) + secs(92)).is_empty());
    // one that holds at zero, and counts to a clock time with the wall clock
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"countdown-centre","id":"cd2","countdown":{"duration_ms":2000}})
    )));
    assert!(ok(&press(
        &mut s,
        secs(200),
        "overlay_show",
        json!({"id":"cd2"})
    )));
    s.tick(secs(210)).unwrap();
    assert_eq!(layers(&s, secs(210))[0].lines[1], "00:00");
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"countdown-corner","id":"cd3","countdown":{"duration_ms":null,"until":1_800_003_600}})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "wall_clock",
        json!({"unix":1_800_000_000})
    )));
    assert!(ok(&press(
        &mut s,
        secs(300),
        "overlay_show",
        json!({"id":"cd3"})
    )));
    let cd3 = layers(&s, secs(300))
        .into_iter()
        .find(|d| d.overlay.id == "cd3")
        .unwrap();
    assert_eq!(cd3.lines[1], "1:00:00");
    // a ticker scrolls steadily
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"ticker-bottom","id":"tk","ticker":{"items":["One","Two"],"speed_pct":20}})
    )));
    assert!(ok(&press(
        &mut s,
        secs(400),
        "overlay_show",
        json!({"id":"tk"})
    )));
    let a = layers(&s, secs(400) + secs(1))
        .into_iter()
        .find(|d| d.overlay.id == "tk")
        .unwrap();
    let b = layers(&s, secs(400) + secs(6))
        .into_iter()
        .find(|d| d.overlay.id == "tk")
        .unwrap();
    assert!((a.ticker_scroll - 0.2).abs() < 1e-4 && (b.ticker_scroll - 1.2).abs() < 1e-4);
    assert_eq!(a.ticker_text.as_deref(), Some("One   •   Two"));
    // a hold takes an overlay down by itself
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"banner-top","id":"bn","hold_ms":3000,"anim_in":{"kind":"fade","duration_ms":500}})
    )));
    assert!(ok(&press(
        &mut s,
        secs(500),
        "overlay_show",
        json!({"id":"bn"})
    )));
    s.tick(secs(500) + secs(3)).unwrap();
    assert!(s.overlay_on("bn"));
    s.tick(secs(500) + secs(4)).unwrap();
    assert!(!s.overlay_on("bn"), "held 3 s after it was fully in");
    // later layers draw above earlier ones
    assert!(ok(&press(
        &mut s,
        secs(600),
        "overlay_show",
        json!({"id":"tk"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(601),
        "overlay_show",
        json!({"id":"cd3"})
    )));
    let order: Vec<String> = layers(&s, secs(603))
        .into_iter()
        .map(|d| d.overlay.id)
        .collect();
    assert_eq!(order, ["cd2", "tk", "cd3"]);
}

#[test]
fn a_cue_puts_an_overlay_up_and_deleting_it_takes_the_cue_action_with_it() {
    let mut p = common::project();
    let mut o = Overlay::from_preset("banner-top", "bn", "Banner").unwrap();
    o.hold_us = None;
    p.overlays.push(o);
    p.rundown = Rundown {
        cues: vec![Cue {
            id: "a".into(),
            name: "Up".into(),
            actions: vec![CueAction::Overlay {
                overlay: "bn".into(),
                on: true,
            }],
            timer_us: None,
        }],
    };
    assert!(p.problems().is_empty());
    let mut s = Studio::new(p.clone());
    s.go(secs(1)).unwrap();
    assert!(s.overlay_on("bn"));
    assert!(ok(&press(
        &mut s,
        secs(2),
        "cue_add",
        json!({"name":"Down","actions":[{"type":"overlay","overlay":"bn","on":false}]})
    )));
    s.go(secs(3)).unwrap();
    assert!(!s.overlay_on("bn"));
    assert!(!ok(&press(
        &mut s,
        0,
        "cue_add",
        json!({"name":"Bad","actions":[{"type":"overlay","overlay":"ghost","on":true}]})
    )));
    assert!(ok(&press(
        &mut s,
        secs(4),
        "overlay_delete",
        json!({"id":"bn"})
    )));
    assert!(s
        .project()
        .rundown
        .cues
        .iter()
        .all(|c| c.actions.is_empty()));
    assert!(s.project().overlays.is_empty());
    assert!(!ok(&press(&mut s, 0, "overlay_delete", json!({"id":"bn"}))));
    p.rundown.cues[0].actions = vec![CueAction::Overlay {
        overlay: "ghost".into(),
        on: true,
    }];
    assert_eq!(p.problems().len(), 1);
}

#[test]
fn a_recording_keeps_what_was_on_screen_and_the_edit_follows() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"banner-top","id":"bn","hold_ms":null,"fields":{"text":"Hello"}})
    )));
    assert!(ok(&press(&mut s, 0, "overlay_show", json!({"id":"bn"}))));
    s.start_recording(secs(10)).unwrap();
    assert!(ok(&press(
        &mut s,
        secs(14),
        "overlay_hide",
        json!({"id":"bn"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(18),
        "overlay_show",
        json!({"id":"bn","fields":{"text":"Again"}})
    )));
    let (list, len) = s.stop_recording(secs(30)).unwrap();
    let up = |t| list.overlay_at(t).iter().any(|(_, on)| *on);
    assert!(up(secs(1)) && !up(secs(5)) && up(secs(9)));
    assert_eq!(list.overlay_at(secs(2))[0].0.fields["text"], "Hello");
    assert_eq!(list.overlay_at(secs(9))[0].0.fields["text"], "Again");
    let edl = to_cmx3600(&list, len, &EdlOptions::default());
    assert!(
        edl.contains("* OVERLAY bn DOWN AT") && edl.contains("* OVERLAY bn UP AT"),
        "{edl}"
    );
    assert_eq!(
        studio_core::edit::EditList::from_json(&list.to_json()).unwrap(),
        list
    );
    // a ripple delete across the "down" keeps the state where it ended
    let mut ed = studio_core::editor::EditSession::new(list, len, &common::project());
    ed.delete_range(secs(2), secs(6)).unwrap(); // takes out the hide at 4 s
    assert!(
        !ed.list().overlay_at(secs(3)).iter().any(|(_, on)| *on),
        "down where the range ended"
    );
    assert!(ed.list().overlay_events.iter().all(|e| e.at < ed.end()));
    assert!(ed
        .list()
        .overlay_events
        .iter()
        .any(|e| e.op == OverlayOp::Show && e.at == secs(4)));
}

#[test]
fn guests_wait_get_admitted_are_previewed_taken_muted_and_removed() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "guest_add",
        json!({"name":"Ann Lee"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "guest_add",
        json!({"name":"Bo Park","id":"bo","peer":"peer-9"})
    )));
    let ann = item(&s, "guest", "guest-ann-lee");
    assert_eq!(
        (
            ann["status"].clone(),
            ann["name"].clone(),
            ann["admitted"].clone()
        ),
        (json!("waiting"), json!("Ann Lee"), json!(false))
    );
    // each guest is a source and a scene, named for the layout's name label
    assert!(s
        .project()
        .sources
        .iter()
        .any(|x| x.id == "bo" && x.name == "Bo Park"));
    assert!(s
        .project()
        .scenes
        .iter()
        .any(|x| x.id == "bo" && x.name == "Bo Park"));
    // the green room: preview works, going to the program waits for the admit
    assert!(ok(&press(&mut s, 0, "guest_preview", json!({"id":"bo"}))));
    assert_eq!(item(&s, "guest", "bo")["preview"], true);
    let r = press(&mut s, 0, "guest_take", json!({"id":"bo"}));
    assert!(
        !ok(&r) && r["error"].as_str().unwrap().contains("admit"),
        "{r}"
    );
    assert!(ok(&press(
        &mut s,
        secs(1),
        "guest_admit",
        json!({"id":"bo"})
    )));
    assert_eq!(item(&s, "guest", "bo")["status"], "ready");
    assert!(ok(&press(
        &mut s,
        secs(2),
        "guest_take",
        json!({"id":"bo"})
    )));
    assert_eq!(s.program().map(String::as_str), Some("bo"));
    assert_eq!(item(&s, "guest", "bo")["status"], "live");
    // can't be sent back to the room or removed while on air
    assert!(!ok(&press(
        &mut s,
        secs(3),
        "guest_admit",
        json!({"id":"bo","on":false})
    )));
    assert!(!ok(&press(
        &mut s,
        secs(3),
        "guest_remove",
        json!({"id":"bo"})
    )));
    // mute (and tell the transport), then rename
    assert!(ok(&press(
        &mut s,
        secs(4),
        "guest_mute",
        json!({"id":"bo"})
    )));
    assert_eq!(item(&s, "guest", "bo")["status"], "muted");
    assert_eq!(item(&s, "guest", "bo")["live"], true);
    assert!(ok(&press(
        &mut s,
        secs(5),
        "guest_mute",
        json!({"id":"bo","on":false})
    )));
    assert!(ok(&press(
        &mut s,
        secs(5),
        "guest_rename",
        json!({"id":"bo","name":"Bo P."})
    )));
    assert!(s
        .project()
        .sources
        .iter()
        .any(|x| x.id == "bo" && x.name == "Bo P."));
    assert!(s
        .project()
        .scenes
        .iter()
        .any(|x| x.id == "bo" && x.name == "Bo P."));
    // off air, removal takes the guest, source and scene, and tells the transport to hang up
    s.switch(secs(6), "wide", None, Origin::Manual).unwrap();
    assert!(
        !ok(&press(&mut s, secs(6), "guest_remove", json!({"id":"bo"}))),
        "still in preview"
    );
    assert!(ok(&press(&mut s, secs(6), "preview:cam1", json!(null))));
    let _ = s.take_host_cues();
    assert!(ok(&press(
        &mut s,
        secs(7),
        "guest_remove",
        json!({"id":"bo"})
    )));
    assert!(item(&s, "guest", "bo").is_null());
    assert!(
        s.project().sources.iter().all(|x| x.id != "bo")
            && s.project().scenes.iter().all(|x| x.id != "bo")
    );
    let cues = s.take_host_cues();
    assert!(cues
        .iter()
        .any(|h| h.target == "guests" && h.payload == json!({"type":"remove","id":"bo"})));
    // refusals
    for (id, arg) in [
        ("guest_add", json!({"name":""})),
        ("guest_add", json!({"name":"X","id":"c1"})),
        ("guest_admit", json!({"id":"ghost"})),
        ("guest_take", json!({})),
        ("guest_rename", json!({"id":"guest-ann-lee","name":" "})),
        ("guest_remove", json!({"id":"ghost"})),
    ] {
        assert!(!ok(&press(&mut s, secs(8), id, arg.clone())), "{id} {arg}");
    }
    assert_eq!(items(&s, "guest").len(), 1);
}

#[test]
fn the_transport_hears_about_admits_and_mutes() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "guest_add",
        json!({"name":"Cy","id":"cy"})
    )));
    let _ = s.take_host_cues();
    assert!(ok(&press(
        &mut s,
        secs(1),
        "guest_admit",
        json!({"id":"cy"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(2),
        "guest_mute",
        json!({"id":"cy"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(3),
        "guest_admit",
        json!({"id":"cy","on":false})
    )));
    let kinds: Vec<(String, Value)> = s
        .take_host_cues()
        .into_iter()
        .filter(|h| h.target == "guests")
        .map(|h| {
            (
                h.payload["type"].as_str().unwrap().to_string(),
                h.payload["on"].clone(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("admit".to_string(), Value::Null),
            ("mute".to_string(), json!(true)),
            ("hold".to_string(), Value::Null)
        ]
    );
}

#[test]
fn comments_come_in_are_pinned_hidden_and_put_on_screen() {
    let mut s = studio();
    for (author, text) in [
        ("kim", "Hello from Lisbon"),
        ("lee", "Great show"),
        ("", "No name here"),
    ] {
        assert!(ok(&press(
            &mut s,
            0,
            "comment_add",
            json!({"author":author,"text":text,"platform":"video-site","at":1_800_000_000})
        )));
    }
    let list = items(&s, "comment");
    assert_eq!(list.len(), 3);
    assert_eq!(list[2]["author"], "Viewer", "no name: a neutral one");
    assert_eq!(list[0]["id"], "comment-1");
    // pinned float to the top
    assert!(ok(&press(
        &mut s,
        0,
        "comment_pin",
        json!({"id":"comment-2"})
    )));
    assert_eq!(items(&s, "comment")[0]["id"], "comment-2");
    assert!(ok(&press(
        &mut s,
        0,
        "comment_pin",
        json!({"id":"comment-2"})
    )));
    assert_eq!(
        items(&s, "comment")[0]["id"],
        "comment-1",
        "pressing again unpins"
    );
    // put on screen: a comment overlay shows its words
    assert!(ok(&press(
        &mut s,
        secs(5),
        "comment_show",
        json!({"id":"comment-1"})
    )));
    let d = &layers(&s, secs(6))[0];
    assert_eq!(d.overlay.id, "comment");
    assert_eq!(d.lines, ["Hello from Lisbon", "kim"]);
    assert_eq!(item(&s, "comment", "comment-1")["on_screen"], true);
    // another one replaces it
    assert!(ok(&press(
        &mut s,
        secs(8),
        "comment_show",
        json!({"id":"comment-2"})
    )));
    assert_eq!(layers(&s, secs(9))[0].lines[0], "Great show");
    assert_eq!(item(&s, "comment", "comment-1")["on_screen"], false);
    // it takes itself down after its hold, or by hand
    s.tick(secs(8) + secs(20)).unwrap();
    assert!(!s.overlay_on("comment"));
    assert!(ok(&press(
        &mut s,
        secs(40),
        "comment_show",
        json!({"id":"comment-1"})
    )));
    assert!(ok(&press(&mut s, secs(41), "comment_clear", json!(null))));
    assert!(!s.overlay_on("comment"));
    // hiding in the list tells the platform, takes it off the screen, and keeps it from the screen
    assert!(ok(&press(
        &mut s,
        secs(50),
        "comment_show",
        json!({"id":"comment-1"})
    )));
    let _ = s.take_host_cues();
    assert!(ok(&press(
        &mut s,
        secs(51),
        "comment_hide",
        json!({"id":"comment-1"})
    )));
    assert!(!s.overlay_on("comment"));
    assert_eq!(item(&s, "comment", "comment-1")["hidden"], true);
    let host = s.take_host_cues();
    assert!(host.iter().any(|h| h.target == "comments"
        && h.payload["type"] == "hide"
        && h.payload["id"] == "comment-1"
        && h.payload["platform"] == "video-site"));
    assert!(!ok(&press(
        &mut s,
        secs(52),
        "comment_show",
        json!({"id":"comment-1"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(52),
        "comment_hide",
        json!({"id":"comment-1","on":false})
    )));
    assert!(ok(&press(
        &mut s,
        secs(53),
        "comment_show",
        json!({"id":"comment-1"})
    )));
    // banning goes to the platform as well
    assert!(ok(&press(
        &mut s,
        secs(54),
        "comment_ban",
        json!({"id":"comment-2"})
    )));
    assert!(s.take_host_cues().iter().any(|h| h.target == "comments"
        && h.payload["type"] == "ban"
        && h.payload["author"] == "lee"));
    // refusals, and the feed keeps its size
    for (id, arg) in [
        ("comment_add", json!({"text":""})),
        ("comment_add", json!({"text":"x".repeat(1001)})),
        ("comment_add", json!({"text":"x","id":"comment-1"})),
        ("comment_pin", json!({"id":"ghost"})),
        ("comment_show", json!({"id":"ghost"})),
        ("comment_hide", json!({})),
    ] {
        assert!(!ok(&press(&mut s, secs(60), id, arg.clone())), "{id}");
    }
    for n in 0..600 {
        assert!(ok(&press(
            &mut s,
            secs(61),
            "comment_add",
            json!({"text":format!("c{n}")})
        )));
    }
    assert_eq!(items(&s, "comment").len(), 500);
}

#[test]
fn a_re_render_gets_the_overlays_in_the_phase_they_were_in() {
    use studio_core::bug::SafeArea;
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"lower-third-classic","id":"lt","fields":{"title":"Ann"}})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"countdown-corner","id":"cd","countdown":{"duration_ms":60000}})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"banner-top","id":"bn","hold_ms":2000,"outputs":{"recording":false}})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"social-handle","id":"so","hold_ms":2000,"anim_in":{"kind":"fade","duration_ms":500},"anim_out":{"kind":"fade","duration_ms":500}})
    )));
    s.start_recording(secs(100)).unwrap();
    assert!(ok(&press(
        &mut s,
        secs(102),
        "overlay_show",
        json!({"id":"lt"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(103),
        "overlay_show",
        json!({"id":"cd"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(103),
        "overlay_show",
        json!({"id":"bn"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(104),
        "overlay_show",
        json!({"id":"so"})
    )));
    s.tick(secs(110)).unwrap(); // the handle's hold ends by itself
    assert!(ok(&press(
        &mut s,
        secs(120),
        "overlay_hide",
        json!({"id":"lt"})
    )));
    s.tick(secs(125)).unwrap();
    let (list, _) = s.stop_recording(secs(130)).unwrap();
    let at = |t| list.overlay_draws_at(t, SafeArea::Off);
    // before anything
    assert!(at(secs(1)).is_empty());
    // 0.2 s into the lower third: sliding in
    let d = at(secs(2) + 200_000);
    assert_eq!(d.len(), 1);
    assert_eq!((d[0].overlay.id.as_str(), d[0].phase), ("lt", Phase::In));
    assert!(d[0].alpha > 0.3 && d[0].alpha < 0.7 && d[0].dx < 0.0);
    // the banner is not on the recording; the countdown counts from its show; order is by show time
    let d = at(secs(4) + 250_000);
    let ids: Vec<&str> = d.iter().map(|x| x.overlay.id.as_str()).collect();
    assert_eq!(ids, ["lt", "cd", "so"]);
    assert_eq!(d[1].lines[1], "00:59", "3.25 s into a 60 s countdown");
    assert_eq!(d[2].phase, Phase::In);
    // the handle held 2 s after its fade in, then faded out and is gone
    assert_eq!(
        at(secs(5) + 700_000)
            .iter()
            .find(|x| x.overlay.id == "so")
            .unwrap()
            .phase,
        Phase::Hold
    );
    assert_eq!(
        at(secs(6) + 750_000)
            .iter()
            .find(|x| x.overlay.id == "so")
            .unwrap()
            .phase,
        Phase::Out
    );
    assert!(at(secs(8)).iter().all(|x| x.overlay.id != "so"));
    // the lower third came down at 20 s and is gone after its out animation
    assert_eq!(
        at(secs(20) + 100_000)
            .iter()
            .find(|x| x.overlay.id == "lt")
            .unwrap()
            .phase,
        Phase::Out
    );
    assert!(at(secs(21)).iter().all(|x| x.overlay.id != "lt"));
    // a re-shown overlay restarts its countdown
    assert_eq!(
        at(secs(25))
            .iter()
            .find(|x| x.overlay.id == "cd")
            .unwrap()
            .lines[1],
        "00:38"
    );
}

fn clock(s: &Studio, t: u64, id: &str) -> String {
    layers(s, t)
        .into_iter()
        .find(|d| d.overlay.id == id)
        .map(|d| d.lines[1].clone())
        .unwrap_or_default()
}

#[test]
fn a_countdown_is_started_paused_reset_and_says_what_it_shows_at_zero() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"countdown-corner","id":"cd","countdown":{"duration_ms":60_000,"zero_text":"We are live"},"fields":{"label":"Starting"}})
    )));
    assert!(ok(&press(
        &mut s,
        secs(100),
        "overlay_show",
        json!({"id":"cd"})
    )));
    assert_eq!(
        clock(&s, secs(110), "cd"),
        "00:50",
        "it counts by itself when shown"
    );
    // Pause at 20 s in: the clock stops there.
    assert!(ok(&press(
        &mut s,
        secs(120),
        "countdown_pause",
        json!({"id":"cd"})
    )));
    assert_eq!(clock(&s, secs(121), "cd"), "00:40");
    assert_eq!(clock(&s, secs(200), "cd"), "00:40", "still stopped");
    let st = item(&s, "overlay", "cd");
    assert_eq!(st["countdown_clock"]["paused"], true);
    // Start carries on from where it stopped.
    assert!(ok(&press(
        &mut s,
        secs(200),
        "countdown_start",
        json!({"id":"cd"})
    )));
    assert_eq!(clock(&s, secs(210), "cd"), "00:30");
    // Reset: the full time, stopped; Start runs it again from the top.
    assert!(ok(&press(
        &mut s,
        secs(215),
        "countdown_reset",
        json!({"id":"cd"})
    )));
    assert_eq!(clock(&s, secs(300), "cd"), "01:00");
    assert!(ok(&press(
        &mut s,
        secs(300),
        "countdown_start",
        json!({"id":"cd"})
    )));
    assert_eq!(clock(&s, secs(330), "cd"), "00:30");
    // At zero it shows the words, not 00:00.
    assert_eq!(clock(&s, secs(360), "cd"), "We are live");
    // Restart: full time, running now.
    assert!(ok(&press(
        &mut s,
        secs(400),
        "countdown_restart",
        json!({"id":"cd"})
    )));
    assert_eq!(clock(&s, secs(405), "cd"), "00:55");
    // The words can be taken away again.
    assert!(ok(&press(
        &mut s,
        secs(410),
        "overlay_edit",
        json!({"id":"cd","countdown":{"zero_text":null}})
    )));
    assert_eq!(clock(&s, secs(500), "cd"), "00:00");
    // The clock is not an edit's to change.
    assert!(item(&s, "overlay", "cd")["countdown"]["state"]["state"] == "running");
    // Waiting for Start when it goes up.
    assert!(ok(&press(
        &mut s,
        secs(600),
        "overlay_edit",
        json!({"id":"cd","countdown":{"manual_start":true}})
    )));
    assert!(ok(&press(
        &mut s,
        secs(610),
        "overlay_show",
        json!({"id":"cd"})
    )));
    assert_eq!(clock(&s, secs(650), "cd"), "01:00", "it waits for Start");
    assert!(ok(&press(
        &mut s,
        secs(650),
        "countdown_start",
        json!({"id":"cd"})
    )));
    assert_eq!(clock(&s, secs(660), "cd"), "00:50");
    // A paused countdown does not take itself down; a running one does at zero.
    assert!(ok(&press(
        &mut s,
        secs(700),
        "overlay_edit",
        json!({"id":"cd","countdown":{"hide_at_zero":true}})
    )));
    assert!(ok(&press(
        &mut s,
        secs(700),
        "countdown_restart",
        json!({"id":"cd"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(710),
        "countdown_pause",
        json!({"id":"cd"})
    )));
    s.tick(secs(900)).unwrap();
    assert!(s.overlay_on("cd"), "paused: it never runs out");
    assert!(ok(&press(
        &mut s,
        secs(900),
        "countdown_start",
        json!({"id":"cd"})
    )));
    s.tick(secs(940)).unwrap();
    assert!(s.overlay_on("cd"));
    s.tick(secs(951)).unwrap();
    assert!(!s.overlay_on("cd"), "taken down when it runs out");
    // Something that is not a countdown says so.
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"banner-top","id":"bn"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "countdown_start",
        json!({"id":"bn"})
    )));
}

#[test]
fn a_ticker_can_scroll_either_way_and_every_overlay_can_be_taken_away() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"ticker-bottom","id":"tk","ticker":{"items":["One","Two"],"speed_pct":20,"direction":"right"}})
    )));
    assert!(ok(&press(
        &mut s,
        secs(10),
        "overlay_show",
        json!({"id":"tk"})
    )));
    let d = layers(&s, secs(12))
        .into_iter()
        .find(|d| d.overlay.id == "tk")
        .unwrap();
    assert!(
        d.ticker_scroll < 0.0,
        "scrolling to the right: {}",
        d.ticker_scroll
    );
    assert!(!ok(&press(
        &mut s,
        0,
        "overlay_edit",
        json!({"id":"tk","ticker":{"direction":"up"}})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_edit",
        json!({"id":"tk","ticker":{"direction":"left"}})
    )));
    let d = layers(&s, secs(12))
        .into_iter()
        .find(|d| d.overlay.id == "tk")
        .unwrap();
    assert!(d.ticker_scroll > 0.0);
    // Whatever kind is added, shown and deleted, nothing is left on the screen or in the list.
    for p in &PRESETS {
        let mut arg = json!({"preset": p.id, "id": format!("x-{}", p.id)});
        if p.id == "image-corner" {
            arg["image"] = json!("/o/anim.gif");
        }
        assert!(ok(&press(&mut s, secs(20), "overlay_add", arg)), "{}", p.id);
        assert!(ok(&press(
            &mut s,
            secs(21),
            "overlay_show",
            json!({"id": format!("x-{}", p.id)})
        )));
        assert!(
            ok(&press(
                &mut s,
                secs(22),
                "overlay_delete",
                json!({"id": format!("x-{}", p.id)})
            )),
            "{}",
            p.id
        );
        assert!(
            !s.overlay_on(&format!("x-{}", p.id)),
            "{} is gone from the air",
            p.id
        );
        assert_eq!(
            item(&s, "overlay", &format!("x-{}", p.id)),
            Value::Null,
            "{} is gone from the list",
            p.id
        );
    }
}

#[test]
fn a_re_render_shows_a_countdown_as_it_was_paused_and_started() {
    use studio_core::bug::SafeArea;
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "overlay_add",
        json!({"preset":"countdown-corner","id":"cd","countdown":{"duration_ms":60000}})
    )));
    s.start_recording(secs(100)).unwrap();
    assert!(ok(&press(
        &mut s,
        secs(102),
        "overlay_show",
        json!({"id":"cd"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(112),
        "countdown_pause",
        json!({"id":"cd"})
    )));
    assert!(ok(&press(
        &mut s,
        secs(122),
        "countdown_start",
        json!({"id":"cd"})
    )));
    let (list, _) = s.stop_recording(secs(140)).unwrap();
    let at = |t: u64| {
        list.overlay_draws_at(t, SafeArea::Off)
            .into_iter()
            .find(|d| d.overlay.id == "cd")
            .map(|d| d.lines[1].clone())
            .unwrap_or_default()
    };
    // The recording started at 100 s: the show was 2 s in, the pause 12 s, the start 22 s.
    assert_eq!(at(secs(7)), "00:55", "5 s after it was shown");
    assert_eq!(at(secs(15)), "00:50", "paused since 10 s of it had run");
    assert_eq!(at(secs(20)), "00:50", "still paused");
    assert_eq!(at(secs(27)), "00:45", "5 s after Start");
}
