//! The bug (a corner brand mark over the program) through the protocol: set, show with a fade,
//! per-output and live-only switches, safe areas, two marks, cues, the project file, and the
//! recording.

mod common;

use serde_json::{json, Value};
use studio_core::bug::{Anchor, Mark, OutputKind, SafeArea};
use studio_core::edit::BugOp;
use studio_core::edit::Origin;
use studio_core::edl::{to_cmx3600, EdlOptions};
use studio_core::keys::KeyMap;
use studio_core::project::Project;
use studio_core::rundown::{Cue, CueAction, Rundown};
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
    s.switch(0, "wide", None, studio_core::edit::Origin::Manual)
        .unwrap();
    s
}

fn item(s: &Studio, kind: &str, id: &str) -> Value {
    s.state()
        .items
        .iter()
        .find(|i| i["kind"] == kind && i["id"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn a_mark_sits_in_its_corner_and_stays_inside_the_canvas() {
    let canvas = (1920, 1080);
    let logo = (400, 200); // 2:1
    let mut m = Mark::new("bug", "/b/logo.png");
    m.size_pct = 10.0;
    m.margin_pct = 2.0;
    // 10% of 1920 wide = 192 px, 96 tall; margin 2% of the width = 38.4 px
    let r = |m: &Mark, safe| m.place(canvas, logo, safe);
    m.anchor = Anchor::TopLeft;
    let a = r(&m, SafeArea::Off);
    assert!(near(a.x, 38.4 / 1920.0) && near(a.y, 38.4 / 1080.0));
    assert!(
        near(a.w, 0.1) && near(a.h, 96.0 / 1080.0),
        "the picture keeps its shape: {a:?}"
    );
    m.anchor = Anchor::BottomRight;
    let b = r(&m, SafeArea::Off);
    assert!(near(b.x + b.w, 1.0 - 38.4 / 1920.0) && near(b.y + b.h, 1.0 - 38.4 / 1080.0));
    m.anchor = Anchor::TopCenter;
    let c = r(&m, SafeArea::Off);
    assert!(near(c.x + c.w / 2.0, 0.5) && near(c.y, 38.4 / 1080.0));
    m.anchor = Anchor::BottomCenter;
    let d = r(&m, SafeArea::Off);
    assert!(near(d.x + d.w / 2.0, 0.5) && near(d.y + d.h, 1.0 - 38.4 / 1080.0));
    // title safe pulls a corner in by 5% of each side on top of the margin
    m.anchor = Anchor::TopRight;
    let off = r(&m, SafeArea::Off);
    let title = r(&m, SafeArea::Title);
    assert!(near(off.x - title.x, 0.05));
    assert!(near(title.y - off.y, 0.05));
    let action = r(&m, SafeArea::Action);
    assert!(near(off.x - action.x, 0.035));
    // whatever the settings, the mark stays on the canvas
    for anchor in [
        Anchor::TopLeft,
        Anchor::TopRight,
        Anchor::BottomLeft,
        Anchor::BottomRight,
        Anchor::TopCenter,
        Anchor::BottomCenter,
    ] {
        for (size, margin) in [(1.0, 0.0), (50.0, 20.0), (50.0, 0.0), (10.0, 20.0)] {
            for image in [(400, 200), (100, 800), (1, 1)] {
                for safe in [SafeArea::Off, SafeArea::Action, SafeArea::Title] {
                    let mut m = Mark::new("b", "/b.png");
                    (m.anchor, m.size_pct, m.margin_pct) = (anchor, size, margin);
                    let p = m.place((1280, 720), image, safe);
                    assert!(
                        p.x >= 0.0 && p.y >= 0.0 && p.x + p.w <= 1.0001 && p.y + p.h <= 1.0001,
                        "{anchor:?} {size} {margin} {image:?} {p:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn set_show_fade_and_clear_through_the_presses() {
    let mut s = studio();
    // nothing yet: the control exists but is disabled
    assert!(s
        .state()
        .controls
        .iter()
        .any(|c| c.id == "bug_enable" && c.disabled));
    let r = press(
        &mut s,
        0,
        "bug_set",
        json!({"image":"/b/logo.png","anchor":"top_right","size_pct":12,"margin_pct":3,"opacity":0.8,"fade_in_ms":1000,"fade_out_ms":500}),
    );
    assert!(ok(&r), "{r}");
    let m = item(&s, "bug", "bug");
    assert_eq!(
        (
            m["enabled"].clone(),
            m["anchor"].clone(),
            m["size_pct"].clone()
        ),
        (json!(false), json!("top_right"), json!(12.0))
    );
    assert!(
        s.bug_layers(0, OutputKind::Stream).is_empty(),
        "a new mark starts down"
    );
    // up with a one-second fade to 80%
    assert!(ok(&press(
        &mut s,
        secs(10),
        "bug_enable",
        json!({"on":true})
    )));
    let at = |s: &Studio, t| s.bug_layers(t, OutputKind::Stream).first().map(|d| d.alpha);
    assert_eq!(at(&s, secs(10)), None, "nothing at the first instant");
    let half = at(&s, secs(10) + 500_000).unwrap();
    assert!((half - 0.4).abs() < 1e-3, "{half}");
    assert!((at(&s, secs(12)).unwrap() - 0.8).abs() < 1e-4);
    // down with a half-second fade, starting from where it was
    assert!(ok(&press(
        &mut s,
        secs(20),
        "bug_enable",
        json!({"on":false})
    )));
    assert!((at(&s, secs(20) + 250_000).unwrap() - 0.4).abs() < 1e-3);
    assert_eq!(at(&s, secs(21)), None);
    // interrupted halfway, it fades back up from there, not from nothing
    assert!(ok(&press(
        &mut s,
        secs(30),
        "bug_enable",
        json!({"on":true})
    )));
    assert!(ok(&press(
        &mut s,
        secs(30) + 500_000,
        "bug_enable",
        json!({"on":false})
    )));
    let a = at(&s, secs(30) + 500_000).unwrap();
    assert!((a - 0.4).abs() < 1e-3, "{a}");
    assert!(at(&s, secs(30) + 750_000).unwrap() < a);
    // toggle with no argument
    assert!(ok(&press(&mut s, secs(40), "bug_enable", json!(null))));
    assert!(item(&s, "bug", "bug")["enabled"] == true);
    assert!(ok(&press(&mut s, secs(41), "bug_enable", json!(null))));
    assert!(item(&s, "bug", "bug")["enabled"] == false);
    // changing one setting leaves the rest
    assert!(ok(&press(
        &mut s,
        secs(42),
        "bug_set",
        json!({"anchor":"bottom_left"})
    )));
    let m = item(&s, "bug", "bug");
    assert_eq!(
        (
            m["anchor"].clone(),
            m["size_pct"].clone(),
            m["image"].clone()
        ),
        (json!("bottom_left"), json!(12.0), json!("/b/logo.png"))
    );
    // clear
    assert!(ok(&press(&mut s, secs(43), "bug_clear", json!(null))));
    assert_eq!(item(&s, "bug", "bug"), Value::Null);
    assert!(
        !ok(&press(&mut s, secs(43), "bug_enable", json!(null))),
        "no mark to show"
    );
}

#[test]
fn each_output_and_the_live_switch_decide_what_carries_the_mark() {
    let mut s = studio();
    let r = press(
        &mut s,
        0,
        "bug_set",
        json!({"image":"/b/logo.png","enabled":true,"fade_in_ms":0,"outputs":{"recording":false,"preview":false}}),
    );
    assert!(ok(&r), "{r}");
    let t = secs(1);
    for (o, want) in [
        (OutputKind::Stream, true),
        (OutputKind::VirtualCamera, true),
        (OutputKind::Ndi, true),
        (OutputKind::Srt, true),
        (OutputKind::Recording, false),
        (OutputKind::Preview, false),
    ] {
        assert_eq!(!s.bug_layers(t, o).is_empty(), want, "{o:?}");
    }
    // the other way round: recording only
    let r = press(
        &mut s,
        0,
        "bug_set",
        json!({"outputs":{"stream":false,"virtual_camera":false,"ndi":false,"srt":false,"recording":true}}),
    );
    assert!(ok(&r), "{r}");
    assert!(s.bug_layers(t, OutputKind::Stream).is_empty());
    assert!(!s.bug_layers(t, OutputKind::Recording).is_empty());
    // only while live
    assert!(ok(&press(
        &mut s,
        0,
        "bug_set",
        json!({"only_while_live":true})
    )));
    assert!(s.bug_layers(t, OutputKind::Recording).is_empty());
    s.set_live(true);
    assert!(!s.bug_layers(t, OutputKind::Recording).is_empty());
    assert_eq!(item(&s, "bug", "bug")["visible"], true);
    s.set_live(false);
    assert_eq!(item(&s, "bug", "bug")["visible"], false);
    // safe area is project-wide
    assert!(ok(&press(
        &mut s,
        0,
        "bug_set",
        json!({"safe_area":"title"})
    )));
    s.set_live(true);
    assert_eq!(
        s.bug_layers(t, OutputKind::Recording)[0].safe_area,
        SafeArea::Title
    );
    assert_eq!(item(&s, "bug_settings", "")["safe_area"], Value::Null);
    let st = s.state();
    let settings = st
        .items
        .iter()
        .find(|i| i["kind"] == "bug_settings")
        .unwrap();
    assert_eq!(settings["safe_area"], "title");
}

#[test]
fn two_marks_a_third_is_refused_and_bad_settings_change_nothing() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "bug_set",
        json!({"mark":"logo","image":"/b/logo.svg","anchor":"top_left"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "bug_set",
        json!({"mark":"live","image":"/b/live.webp","anchor":"bottom_right"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "bug_set",
        json!({"mark":"third","image":"/b/c.png"})
    )));
    let before = s.project().bug.clone();
    for arg in [
        json!({"mark":"logo","image":"/b/logo.jpg"}),
        json!({"mark":"logo","image":"/b/logo"}),
        json!({"mark":"logo","size_pct":0}),
        json!({"mark":"logo","size_pct":60}),
        json!({"mark":"logo","margin_pct":30}),
        json!({"mark":"logo","opacity":1.5}),
        json!({"mark":"logo","fade_in_ms":9000}),
        json!({"mark":"logo","anchor":"middle"}),
        json!({"mark":"logo","outputs":{"fax":true}}),
        json!({"mark":"logo","outputs":{"stream":"yes"}}),
        json!({"mark":"logo","safe_area":"wide"}),
        json!({"mark":"fresh"}),
    ] {
        assert!(!ok(&press(&mut s, 0, "bug_set", arg.clone())), "{arg}");
        assert_eq!(s.project().bug, before, "{arg}");
    }
    assert!(!ok(&press(
        &mut s,
        0,
        "bug_enable",
        json!({"mark":"ghost"})
    )));
    assert!(!ok(&press(&mut s, 0, "bug_clear", json!({"mark":"ghost"}))));
    // each mark on its own
    assert!(ok(&press(
        &mut s,
        0,
        "bug_enable",
        json!({"mark":"live","on":true})
    )));
    let up: Vec<_> = s
        .project()
        .bug
        .marks
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.id.clone())
        .collect();
    assert_eq!(up, ["live"]);
    // an image can come from the media pool
    let r = press(
        &mut s,
        0,
        "media_import",
        json!({"id":"mark","path":"/media/mark.png","duration_us":1,"clip":false}),
    );
    assert!(ok(&r));
    assert!(ok(&press(
        &mut s,
        0,
        "bug_set",
        json!({"mark":"logo","image":"mark"})
    )));
    assert_eq!(item(&s, "bug", "logo")["image"], "/media/mark.png");
    // clear one, then all
    assert!(ok(&press(&mut s, 0, "bug_clear", json!({"mark":"logo"}))));
    assert_eq!(s.project().bug.marks.len(), 1);
    assert!(ok(&press(&mut s, 0, "bug_clear", json!(null))));
    assert!(s.project().bug.marks.is_empty());
}

#[test]
fn the_project_file_keeps_the_marks_and_opens_as_it_was_left() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "bug_set",
        json!({"image":"/b/logo.png","enabled":true,"only_while_live":true,"outputs":{"recording":false},"safe_area":"action","anchor":"bottom_center"})
    )));
    let text = s.project().to_json();
    let back = Project::from_json(&text).unwrap();
    assert_eq!(back.bug, s.project().bug);
    let reopened = Studio::new(back);
    // up at once: the mark was up when it was saved
    let mut r = reopened;
    r.set_live(true);
    let d = &r.bug_layers(0, OutputKind::Stream);
    assert_eq!(d.len(), 1);
    assert!((d[0].alpha - 1.0).abs() < 1e-6);
    assert!(r.bug_layers(0, OutputKind::Recording).is_empty());
    // a project with no marks does not mention them (older readers are undisturbed)
    let plain = common::project().to_json();
    assert!(!plain.contains("\"bug\""));
    assert!(Project::from_json(&plain).unwrap().bug.marks.is_empty());
}

#[test]
fn a_cue_puts_the_bug_up_and_down_and_the_key_toggles_it() {
    let mut p = common::project();
    let mut m = Mark::new("bug", "/b/logo.png");
    m.fade_in_us = 0;
    p.bug.marks.push(m);
    p.rundown = Rundown {
        cues: vec![
            Cue {
                id: "on".into(),
                name: "Bug on".into(),
                actions: vec![CueAction::Bug {
                    mark: None,
                    on: true,
                }],
                timer_us: None,
            },
            Cue {
                id: "off".into(),
                name: "Bug off".into(),
                actions: vec![CueAction::Bug {
                    mark: Some("bug".into()),
                    on: false,
                }],
                timer_us: None,
            },
        ],
    };
    assert!(p.problems().is_empty(), "{:?}", p.problems());
    let mut s = Studio::new(p.clone());
    s.go(secs(1)).unwrap();
    assert!(!s.bug_layers(secs(2), OutputKind::Stream).is_empty());
    s.go(secs(5)).unwrap();
    assert!(s.bug_layers(secs(9), OutputKind::Stream).is_empty());
    // the key (Ctrl+B) toggles
    let ids: Vec<String> = s.project().scenes.iter().map(|x| x.id.clone()).collect();
    let keys = KeyMap::defaults(&ids);
    assert!(keys.handle(&mut s, secs(10), "Ctrl+B").unwrap());
    assert!(!s.bug_layers(secs(11), OutputKind::Stream).is_empty());
    assert!(keys.handle(&mut s, secs(12), "Ctrl+B").unwrap());
    assert!(s.bug_layers(secs(14), OutputKind::Stream).is_empty());
    // a cue naming a mark that is not there is a project problem; clearing the mark drops the action
    p.rundown.cues[1].actions = vec![CueAction::Bug {
        mark: Some("ghost".into()),
        on: false,
    }];
    assert_eq!(p.problems().len(), 1);
    let mut s = Studio::new({
        p.rundown.cues[1].actions = vec![CueAction::Bug {
            mark: Some("bug".into()),
            on: false,
        }];
        p
    });
    assert!(ok(&press(&mut s, 0, "bug_clear", json!({"mark":"bug"}))));
    assert!(s.project().rundown.cues[1].actions.is_empty());
    // the JSON of the action
    let a: CueAction = serde_json::from_value(json!({"type":"bug","on":true})).unwrap();
    assert_eq!(
        a,
        CueAction::Bug {
            mark: None,
            on: true
        }
    );
}

#[test]
fn a_recording_keeps_the_bug_changes_and_the_exports_and_edits_follow() {
    let mut s = studio();
    assert!(ok(&press(
        &mut s,
        0,
        "bug_set",
        json!({"image":"/b/logo.png","fade_in_ms":0,"outputs":{"recording":true}})
    )));
    s.start_recording(secs(10)).unwrap();
    s.switch(secs(11), "cam1", None, Origin::Manual).unwrap();
    s.bug_enable(secs(12), Some("bug"), Some(true)).unwrap();
    s.bug_enable(secs(16), Some("bug"), Some(false)).unwrap();
    s.switch(secs(18), "wide", None, Origin::Manual).unwrap();
    let (list, len) = s.stop_recording(secs(25)).unwrap();
    assert!(matches!(list.bug_events[0].op, BugOp::Set { .. }));
    assert_eq!(list.bug_events[0].at, 0);
    let up = |t| list.bug_at(t).iter().any(|m| m.enabled);
    assert!(!up(secs(1)) && up(secs(3)) && up(secs(5)) && !up(secs(7)));
    assert_eq!(list.bug_at(secs(3))[0].image, "/b/logo.png");
    let edl = to_cmx3600(&list, len, &EdlOptions::default());
    assert!(edl.contains("* BUG bug UP AT"), "{edl}");
    assert!(edl.contains("* BUG bug DOWN AT"), "{edl}");
    assert_eq!(
        studio_core::edit::EditList::from_json(&list.to_json()).unwrap(),
        list
    );
    // a ripple delete across the "up" keeps the mark's state afterwards
    let mut ed = studio_core::editor::EditSession::new(list, len, &common::project());
    ed.delete_range(secs(1), secs(4)).unwrap(); // takes the 12 s "up" (2 s in) out of the middle
    let l = ed.list();
    assert!(
        l.bug_at(secs(1)).iter().any(|m| m.enabled),
        "up where the range ended"
    );
    assert!(l.bug_events.iter().all(|e| e.at < ed.end()));
    assert!(
        !l.bug_at(secs(5)).iter().any(|m| m.enabled),
        "down at the old 16 s"
    );
}

#[test]
fn the_window_sets_a_cues_bug_action_and_the_live_state() {
    let mut p = common::project();
    let mut m = Mark::new("bug", "/b/logo.png");
    m.fade_in_us = 0;
    m.only_while_live = true;
    m.enabled = true;
    p.bug.marks.push(m);
    p.rundown = Rundown {
        cues: vec![Cue {
            id: "c".into(),
            name: "C".into(),
            actions: vec![],
            timer_us: None,
        }],
    };
    let mut s = Studio::new(p);
    assert!(ok(&press(
        &mut s,
        0,
        "cue_bug",
        json!({"index":0,"on":false,"mark":"bug"})
    )));
    assert_eq!(
        s.project().rundown.cues[0].actions,
        vec![CueAction::Bug {
            mark: Some("bug".into()),
            on: false
        }]
    );
    let cue = s
        .state()
        .items
        .into_iter()
        .find(|i| i["kind"] == "cue")
        .unwrap();
    assert_eq!(cue["bug"], json!({"mark":"bug","on":false}));
    // one bug action per cue: setting again replaces it; null takes it away
    assert!(ok(&press(
        &mut s,
        0,
        "cue_bug",
        json!({"index":0,"on":true})
    )));
    assert_eq!(
        s.project().rundown.cues[0].actions,
        vec![CueAction::Bug {
            mark: None,
            on: true
        }]
    );
    assert!(ok(&press(
        &mut s,
        0,
        "cue_bug",
        json!({"index":0,"on":null})
    )));
    assert!(s.project().rundown.cues[0].actions.is_empty());
    for bad in [
        json!({"index":3,"on":true}),
        json!({"index":0,"on":true,"mark":"ghost"}),
        json!({"index":0,"on":"yes"}),
        json!({"on":true}),
    ] {
        assert!(!ok(&press(&mut s, 0, "cue_bug", bad.clone())), "{bad}");
    }
    // live: the mark waits for it; the press sets or toggles it (a host with no stream can use it)
    assert!(s.bug_layers(secs(1), OutputKind::Stream).is_empty());
    assert!(ok(&press(&mut s, 0, "live", json!({"on":true}))));
    assert!(s.live() && !s.bug_layers(secs(1), OutputKind::Stream).is_empty());
    assert!(ok(&press(&mut s, 0, "live", json!(null))));
    assert!(!s.live());
}
