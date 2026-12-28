//! Media clips through the protocol: a video file with its sound played on a cue. Play on take,
//! pause and seek, loops, what happens at the end, chained cues, a recording with a clip in it,
//! and refusals.

mod common;

use serde_json::{json, Value};
use studio_core::edit::{MediaOp, Origin};
use studio_core::edl::{to_cmx3600, EdlOptions};
use studio_core::keys::KeyMap;
use studio_core::media::{ClipEventKind, ClipState, MediaCommand};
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

/// A show on the wide shot with a 10 s file in the pool and a clip "bumper" over it.
fn show(extra: Value) -> Studio {
    let mut p = common::project();
    p.default_transition = Transition::Cut;
    let mut s = Studio::new(p);
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    let r = press(
        &mut s,
        0,
        "media_import",
        json!({"id":"intro","path":"/media/intro.mp4","name":"Intro","duration_us":secs(10),
               "clip":false,"size_bytes":123456,"has_audio":true,"width":1920,"height":1080,"thumbnail":"t.png"}),
    );
    assert!(ok(&r), "{r}");
    let mut arg = json!({"id":"bumper","media":"intro","name":"Bumper"});
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        arg[k] = v;
    }
    let r = press(&mut s, 0, "media_clip_add", arg);
    assert!(ok(&r), "{r}");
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

#[test]
fn the_pool_lists_imports_and_refuses_what_is_wrong() {
    let mut s = show(json!({}));
    let m = item(&s, "clip", "bumper");
    assert_eq!(m["durationMs"], 10_000);
    assert_eq!(m["hasAudio"], true);
    assert_eq!(
        (m["width"].clone(), m["height"].clone()),
        (json!(1920), json!(1080))
    );
    assert_eq!(m["thumb"], "t.png");
    assert_eq!(m["sceneId"], "bumper");
    assert_eq!(m["onEnd"], "hold");
    assert_eq!(m["playOnTake"], true);
    assert_eq!(
        item(&s, "media_item", "intro"),
        Value::Null,
        "a file a clip plays is the clip"
    );
    // duplicates, empty files and zero lengths are refused
    for arg in [
        json!({"id":"intro","path":"/other.mp4","duration_us":1}),
        json!({"id":"other","path":"/media/intro.mp4","duration_us":1}),
        json!({"id":"zero","path":"/z.mp4","duration_us":0}),
        json!({"id":"nopath","duration_us":5}),
    ] {
        assert!(!ok(&press(&mut s, 0, "media_import", arg.clone())), "{arg}");
    }
    assert_eq!(s.project().media.len(), 1);
    // an unused file can be removed (one a clip plays goes with its clip: see the removal tests below)
    assert!(ok(&press(
        &mut s,
        0,
        "media_import",
        json!({"id":"spare","path":"/media/spare.mp4","duration_us":secs(3),"clip":false})
    )));
    assert!(ok(&press(&mut s, 0, "media_remove", json!({"id":"spare"}))));
    assert!(!ok(&press(
        &mut s,
        0,
        "media_remove",
        json!({"id":"spare"})
    )));
    // a clip needs a pool file
    assert!(!ok(&press(
        &mut s,
        0,
        "media_clip_add",
        json!({"id":"x","media":"ghost"})
    )));
}

#[test]
fn a_clip_plays_when_its_scene_is_taken_and_pauses_and_seeks() {
    let mut s = show(json!({}));
    assert_eq!(item(&s, "clip", "bumper")["state"], "idle");
    assert_eq!(s.clip_view("bumper", 0).unwrap().state, ClipState::Idle);
    // take it: it starts at its beginning
    assert!(ok(&press(&mut s, secs(1), "preview:bumper", json!(null))));
    assert!(ok(&press(&mut s, secs(1), "take", json!(null))));
    s.tick(secs(3)).unwrap();
    let v = s.clip_view("bumper", secs(3)).unwrap();
    assert_eq!((v.state, v.position_us), (ClipState::Playing, secs(2)));
    assert_eq!(v.duration_us, secs(10));
    // its sound is a mixer input with the clip's id
    let a = s.clip_audio(secs(3));
    assert_eq!(a.len(), 1);
    assert_eq!(
        (a[0].clip.as_str(), a[0].playing, a[0].volume),
        ("bumper", true, 1.0)
    );
    // pause holds the position
    assert!(ok(&press(
        &mut s,
        secs(3),
        "media_pause",
        json!({"clip":"bumper"})
    )));
    assert_eq!(s.clip_view("bumper", secs(7)).unwrap().position_us, secs(2));
    assert_eq!(item(&s, "clip", "bumper")["state"], "paused");
    // seek while paused, then play from there
    assert!(ok(&press(
        &mut s,
        secs(7),
        "media_seek",
        json!({"position_us":secs(8)})
    )));
    assert_eq!(s.clip_view("bumper", secs(7)).unwrap().position_us, secs(8));
    assert!(ok(&press(&mut s, secs(7), "media_play", json!(null))));
    assert_eq!(s.clip_view("bumper", secs(8)).unwrap().position_us, secs(9));
    // volume
    assert!(ok(&press(
        &mut s,
        secs(8),
        "media_set_volume",
        json!({"volume":0.4})
    )));
    assert!((s.clip_audio(secs(8))[0].volume - 0.4).abs() < 1e-6);
    // stop goes back to the start, idle, and takes its sound off the mixer
    assert!(ok(&press(&mut s, secs(8), "media_stop", json!(null))));
    assert_eq!(s.clip_view("bumper", secs(8)).unwrap().position_us, 0);
    assert!(s.clip_audio(secs(8)).is_empty());
    // restart starts again from the beginning
    assert!(ok(&press(&mut s, secs(9), "media_restart", json!(null))));
    assert_eq!(
        s.clip_view("bumper", secs(10)).unwrap().position_us,
        secs(1)
    );
    let kinds: Vec<_> = s.take_clip_events().into_iter().map(|e| e.kind).collect();
    assert!(kinds.contains(&ClipEventKind::Started));
    assert!(kinds.contains(&ClipEventKind::Paused));
    assert!(kinds.contains(&ClipEventKind::Sought));
    assert!(kinds.contains(&ClipEventKind::Stopped));
}

#[test]
fn a_clip_that_does_not_play_on_take_waits_for_its_cue() {
    let mut s = show(json!({"play_on_take": false}));
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    s.tick(secs(2)).unwrap();
    assert_eq!(
        s.clip_view("bumper", secs(2)).unwrap().state,
        ClipState::Idle
    );
    s.apply(
        secs(2),
        &CueAction::Media {
            clip: "bumper".into(),
            command: MediaCommand::Play,
        },
        Origin::Cue,
    )
    .unwrap();
    assert_eq!(s.clip_view("bumper", secs(3)).unwrap().position_us, secs(1));
}

#[test]
fn a_range_loops_and_never_ends() {
    let mut s = show(json!({"loop": true, "start_at_us": secs(2), "end_at_us": secs(6)}));
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    // range is 2..6 s: after 1 s of play it is at 3 s, after 5 s at 3 s again (4 s lap)
    assert_eq!(s.clip_view("bumper", secs(2)).unwrap().position_us, secs(3));
    assert_eq!(s.clip_view("bumper", secs(5)).unwrap().position_us, secs(2));
    for t in 2..40 {
        s.tick(secs(t)).unwrap();
    }
    assert_eq!(
        s.clip_view("bumper", secs(39)).unwrap().state,
        ClipState::Playing
    );
    assert!(s
        .take_clip_events()
        .iter()
        .all(|e| e.kind != ClipEventKind::Ended));
}

#[test]
fn hold_and_black_end_the_clip_and_say_so() {
    for (on_end, black) in [("hold", false), ("black", true)] {
        let mut s = show(json!({"end_at_us": secs(4), "on_end": on_end}));
        s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
        s.tick(secs(4)).unwrap();
        assert_eq!(
            s.clip_view("bumper", secs(4)).unwrap().state,
            ClipState::Playing
        );
        s.tick(secs(6)).unwrap();
        let v = s.clip_view("bumper", secs(6)).unwrap();
        assert_eq!(
            (v.state, v.position_us, v.black),
            (ClipState::Ended, secs(4), black)
        );
        assert_eq!(
            s.program().map(String::as_str),
            Some("bumper"),
            "{on_end} stays on air"
        );
        let ended: Vec<_> = s
            .take_clip_events()
            .into_iter()
            .filter(|e| e.kind == ClipEventKind::Ended)
            .collect();
        assert_eq!(ended.len(), 1);
        // the end is stamped when the clip reached it, not when the tick came
        assert_eq!(ended[0].at, secs(5));
        s.tick(secs(9)).unwrap();
        assert!(s.take_clip_events().is_empty(), "it ends once");
        // playing an ended clip starts it over
        s.media_command(secs(9), "bumper", &MediaCommand::Play)
            .unwrap();
        assert_eq!(s.clip_view("bumper", secs(9)).unwrap().position_us, 0);
    }
}

#[test]
fn previous_returns_to_the_scene_before_and_only_while_the_clip_is_on_air() {
    let mut s = show(json!({"end_at_us": secs(3), "on_end": "previous"}));
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    s.tick(secs(3)).unwrap();
    assert_eq!(s.program().map(String::as_str), Some("bumper"));
    s.tick(secs(4)).unwrap();
    assert_eq!(s.program().map(String::as_str), Some("wide"));
    // leaving the clip's scene stops it, as for any play-on-take clip; the end was reported
    assert_eq!(
        s.clip_view("bumper", secs(4)).unwrap().state,
        ClipState::Idle
    );
    assert!(s
        .take_clip_events()
        .iter()
        .any(|e| e.kind == ClipEventKind::Ended));

    // the operator moved on before it ended: the end does not yank the show back
    let mut s = show(json!({"end_at_us": secs(3), "on_end": "previous", "play_on_take": false}));
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    s.media_command(secs(1), "bumper", &MediaCommand::Play)
        .unwrap();
    s.switch(secs(2), "cam1", None, Origin::Manual).unwrap();
    s.tick(secs(9)).unwrap();
    assert_eq!(s.program().map(String::as_str), Some("cam1"));
}

#[test]
fn next_cue_chains_the_rundown_from_one_clip_to_the_next() {
    let mut s = show(json!({"end_at_us": secs(3), "on_end": "next_cue"}));
    let mut project = s.project().clone();
    project.rundown = Rundown {
        cues: vec![
            Cue {
                id: "bump".into(),
                name: "Bumper".into(),
                actions: vec![CueAction::Scene {
                    scene: "bumper".into(),
                    transition: None,
                }],
                timer_us: None,
            },
            Cue {
                id: "after".into(),
                name: "After".into(),
                actions: vec![
                    CueAction::Scene {
                        scene: "cam1".into(),
                        transition: None,
                    },
                    CueAction::Title {
                        template: "lower-third".into(),
                        values: [("name".to_string(), "Ann".to_string())].into(),
                    },
                ],
                timer_us: None,
            },
        ],
    };
    assert!(project.problems().is_empty(), "{:?}", project.problems());
    let mut s2 = Studio::new(project);
    std::mem::swap(&mut s, &mut s2);
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    s.go(secs(1)).unwrap();
    assert_eq!(s.program().map(String::as_str), Some("bumper"));
    s.tick(secs(3)).unwrap();
    assert_eq!(s.program().map(String::as_str), Some("bumper"));
    s.tick(secs(5)).unwrap();
    assert_eq!(
        s.program().map(String::as_str),
        Some("cam1"),
        "the clip's end fired the next cue"
    );
    assert!(!s.title_looks(secs(6)).is_empty());
}

#[test]
fn a_fade_stops_the_old_clip_when_the_fade_is_over() {
    let mut s = show(json!({}));
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    s.switch(
        secs(3),
        "cam1",
        Some(Transition::Fade {
            duration_us: secs(1),
        }),
        Origin::Manual,
    )
    .unwrap();
    s.tick(secs(3) + 500_000).unwrap();
    assert_eq!(
        s.clip_view("bumper", secs(4)).unwrap().state,
        ClipState::Playing,
        "still fading"
    );
    s.tick(secs(4)).unwrap();
    assert_eq!(
        s.clip_view("bumper", secs(4)).unwrap().state,
        ClipState::Idle
    );
    // taking it again starts it over
    s.switch(secs(5), "bumper", None, Origin::Manual).unwrap();
    assert_eq!(s.clip_view("bumper", secs(6)).unwrap().position_us, secs(1));
}

#[test]
fn a_recording_keeps_the_clip_cuts_and_its_playback_and_the_exports_follow() {
    let mut s = show(json!({"end_at_us": secs(5)}));
    s.start_recording(secs(10)).unwrap();
    s.switch(secs(12), "bumper", None, Origin::Cue).unwrap();
    s.media_command(secs(13), "bumper", &MediaCommand::Pause)
        .unwrap();
    s.media_command(
        secs(14),
        "bumper",
        &MediaCommand::Seek {
            position_us: secs(1),
        },
    )
    .unwrap();
    s.media_command(secs(14), "bumper", &MediaCommand::Play)
        .unwrap();
    s.tick(secs(20)).unwrap(); // ended at 14 + (5 - 1) = 18 s
    s.switch(secs(21), "wide", None, Origin::Manual).unwrap();
    let (list, len) = s.stop_recording(secs(25)).unwrap();
    let segs = list.segments(len);
    let clip_shot = segs
        .iter()
        .find(|g| g.scene == "bumper")
        .expect("the clip's scene is a shot");
    assert_eq!(clip_shot.source.as_deref(), Some("bumper"));
    assert_eq!((clip_shot.start, clip_shot.end), (secs(2), secs(11)));
    let ops: Vec<&MediaOp> = list.media_events.iter().map(|e| &e.op).collect();
    assert!(
        matches!(ops[0], MediaOp::Play { position_us: 0 }),
        "{ops:?}"
    );
    assert!(ops.iter().any(|o| matches!(o, MediaOp::Pause { .. })));
    assert!(ops.iter().any(|o| matches!(o, MediaOp::Seek { .. })));
    assert!(ops.iter().any(|o| matches!(o, MediaOp::Ended { .. })));
    // where the clip was at any time in the recording
    let at = |t| list.media_at("bumper", t).map(|(st, pos, _)| (st, pos));
    assert_eq!(at(secs(2) + 500_000), Some(("playing", 500_000)));
    assert_eq!(at(secs(3) + 500_000), Some(("paused", secs(1))));
    assert_eq!(at(secs(5)), Some(("playing", secs(2))));
    assert_eq!(at(secs(9)).map(|a| a.0), Some("ended"));
    // exports carry them
    let edl = to_cmx3600(&list, len, &EdlOptions::default());
    assert!(edl.contains("CLIP bumper PLAY FROM 0 us"), "{edl}");
    let xml = studio_core::fcpxml::to_fcpxml(
        &list,
        len,
        &studio_core::fcpxml::FcpxmlOptions {
            name: "T".into(),
            width: 160,
            height: 90,
            media: Default::default(),
        },
    );
    assert!(xml.contains("CLIP bumper PLAY FROM 0 us"));
    // the list survives JSON
    let back = studio_core::edit::EditList::from_json(&list.to_json()).unwrap();
    assert_eq!(back, list);

    // a ripple delete across the pause keeps the clip's state right afterwards
    let mut ed = studio_core::editor::EditSession::new(list, len, &common::project());
    ed.delete_range(secs(2), secs(5)).unwrap();
    let l = ed.list();
    assert!(l.media_events.iter().all(|e| e.at < ed.end()));
    // at the old 5 s it was playing at 2 s of the file; that is where the shortened show is
    let (state, pos, _) = l.media_at("bumper", secs(2)).unwrap();
    assert_eq!((state, pos), ("playing", secs(2)));
    assert_eq!(l.media_at("bumper", secs(3)).unwrap().1, secs(3));
}

#[test]
fn what_cannot_be_done_is_refused_and_changes_nothing() {
    let mut s = show(json!({}));
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    for (id, arg) in [
        ("media_play", json!({"clip":"ghost"})),
        ("media_play", json!({"clip":"cam1"})), // a camera is not a clip
        ("media_seek", json!({"position_us":secs(11)})),
        ("media_seek", json!({})),
        ("media_set_volume", json!({"volume":1.6})),
        ("media_set_volume", json!({"volume":-0.1})),
    ] {
        let r = press(&mut s, secs(2), id, arg.clone());
        assert!(!ok(&r), "{id} {arg}: {r}");
    }
    assert_eq!(s.clip_view("bumper", secs(2)).unwrap().position_us, secs(1));
    // pause only a playing clip
    s.media_command(secs(2), "bumper", &MediaCommand::Stop)
        .unwrap();
    assert!(!ok(&press(&mut s, secs(2), "media_pause", json!(null))));
    // bad clip definitions
    for kind in [
        json!({"type":"media","path":"/a.mp4","start_at_us":5,"end_at_us":5}),
        json!({"type":"media","path":"","end_at_us":5}),
        json!({"type":"media","path":"/a.mp4","volume":2.0}),
    ] {
        assert!(
            !ok(&press(
                &mut s,
                0,
                "source_add",
                json!({"id":"bad","kind":kind})
            )),
            "{kind}"
        );
    }
    // a clip with no known length (not in the pool, no end) cannot play
    assert!(ok(&press(
        &mut s,
        0,
        "source_add",
        json!({"id":"loose","kind":{"type":"media","path":"/loose.mp4"}})
    )));
    let r = press(&mut s, secs(3), "media_play", json!({"clip":"loose"}));
    assert!(!ok(&r), "{r}");
    // with two clips a press must say which
    let r = press(&mut s, secs(3), "media_seek", json!({"position_us":0}));
    assert!(ok(&r), "the clip on the program is the default: {r}");
    s.switch(secs(4), "wide", None, Origin::Manual).unwrap();
    assert!(!ok(&press(&mut s, secs(4), "media_play", json!(null))));
    // removing a clip takes its cue actions with it and refuses while it is on air
    s.switch(secs(5), "bumper", None, Origin::Manual).unwrap();
    assert!(!ok(&press(
        &mut s,
        secs(5),
        "source_remove",
        json!({"id":"bumper"})
    )));
    s.switch(secs(6), "wide", None, Origin::Manual).unwrap();
    assert!(ok(&press(
        &mut s,
        secs(6),
        "source_remove",
        json!({"id":"bumper"})
    )));
    assert!(s.clip_view("bumper", secs(6)).is_none());
    assert!(ok(&press(
        &mut s,
        secs(6),
        "media_remove",
        json!({"id":"intro"})
    )));
}

#[test]
fn keys_play_pause_restart_and_stop_the_clip_on_air() {
    let mut s = show(json!({}));
    let ids: Vec<String> = s.project().scenes.iter().map(|x| x.id.clone()).collect();
    let keys = KeyMap::defaults(&ids);
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    assert!(keys.handle(&mut s, secs(3), "Ctrl+P").unwrap());
    assert_eq!(
        s.clip_view("bumper", secs(3)).unwrap().state,
        ClipState::Paused
    );
    assert!(keys.handle(&mut s, secs(4), "Ctrl+P").unwrap());
    assert_eq!(
        s.clip_view("bumper", secs(4)).unwrap().state,
        ClipState::Playing
    );
    assert!(keys.handle(&mut s, secs(5), "ctrl+shift+p").unwrap());
    assert_eq!(s.clip_view("bumper", secs(6)).unwrap().position_us, secs(1));
    assert!(keys.handle(&mut s, secs(6), "Ctrl+.").unwrap());
    assert_eq!(
        s.clip_view("bumper", secs(6)).unwrap().state,
        ClipState::Idle
    );
}

#[test]
fn a_cue_json_with_a_media_action_round_trips_and_a_bad_clip_is_a_project_problem() {
    let a: CueAction = serde_json::from_value(json!({
        "type":"media","clip":"bumper","command":{"type":"seek","position_us":5}
    }))
    .unwrap();
    assert_eq!(
        a,
        CueAction::Media {
            clip: "bumper".into(),
            command: MediaCommand::Seek { position_us: 5 }
        }
    );
    let mut p = common::project();
    p.rundown.cues.push(Cue {
        id: "c".into(),
        name: "c".into(),
        actions: vec![a],
        timer_us: None,
    });
    assert_eq!(p.problems().len(), 1, "{:?}", p.problems());
    // an older project with `looped` still reads
    let k: studio_core::scene::SourceKind =
        serde_json::from_value(json!({"type":"media","path":"/a.mp4","looped":true})).unwrap();
    assert!(
        matches!(k, studio_core::scene::SourceKind::Media { looped: true, volume, .. } if volume == 1.0)
    );
}

#[test]
fn the_studio_window_flow_import_scene_set_toggle_cue_and_remove() {
    let mut p = common::project();
    p.default_transition = Transition::Cut;
    p.rundown = Rundown {
        cues: vec![Cue {
            id: "c1".into(),
            name: "One".into(),
            actions: vec![],
            timer_us: None,
        }],
    };
    let mut s = Studio::new(p);
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    // the host probes the file; the engine makes the clip, with no scene yet
    let r = press(
        &mut s,
        0,
        "media_import",
        json!({"path":"/Users/me/Walk In.mp4","duration_us":secs(8),"has_audio":true}),
    );
    assert!(ok(&r), "{r}");
    let c = item(&s, "clip", "Walk-In");
    assert_eq!(c["name"], "Walk In");
    assert_eq!(c["sceneId"], Value::Null);
    assert_eq!(c["state"], "idle");
    // the same file again is refused, with a reason
    assert!(!ok(&press(
        &mut s,
        0,
        "media_import",
        json!({"path":"/Users/me/Walk In.mp4","duration_us":secs(8)})
    )));
    // a scene for it, once; asking again changes nothing
    assert!(ok(&press(&mut s, 0, "media_scene", json!("Walk-In"))));
    assert!(ok(&press(
        &mut s,
        0,
        "media_scene",
        json!({"id":"Walk-In"})
    )));
    assert_eq!(
        s.project()
            .scenes
            .iter()
            .filter(|x| x.id.starts_with("Walk-In"))
            .count(),
        1
    );
    assert_eq!(item(&s, "clip", "Walk-In")["sceneId"], "Walk-In");
    // rules: loop, volume up to 1.5, play on take off, on end to a scene
    let r = press(
        &mut s,
        0,
        "media_set",
        json!({"id":"Walk-In","loop":true,"volume":1.5,"playOnTake":false,"onEnd":"scene:cam1"}),
    );
    assert!(ok(&r), "{r}");
    let c = item(&s, "clip", "Walk-In");
    assert_eq!(
        (
            c["loop"].clone(),
            c["volume"].clone(),
            c["playOnTake"].clone()
        ),
        (json!(true), json!(1.5), json!(false))
    );
    assert_eq!(c["onEnd"], "scene:cam1");
    for bad in [
        json!({"id":"Walk-In","volume":1.6}),
        json!({"id":"Walk-In","onEnd":"scene:ghost"}),
        json!({"id":"Walk-In","onEnd":"sometimes"}),
        json!({"id":"ghost","loop":true}),
    ] {
        assert!(!ok(&press(&mut s, 0, "media_set", bad.clone())), "{bad}");
    }
    // the clip key works as the id does
    assert!(ok(&press(
        &mut s,
        0,
        "media_set",
        json!({"clip":"Walk-In","on_end":"hold","play_on_take":true})
    )));
    assert_eq!(item(&s, "clip", "Walk-In")["onEnd"], "hold");
    assert!(ok(&press(
        &mut s,
        0,
        "media_set",
        json!({"id":"Walk-In","onEnd":"scene:cam1","playOnTake":false})
    )));
    // toggle by id, seek in milliseconds, progress in milliseconds
    assert!(ok(&press(
        &mut s,
        secs(1),
        "media_toggle:Walk-In",
        json!(null)
    )));
    assert!(ok(&press(
        &mut s,
        secs(2),
        "media_seek",
        json!({"id":"Walk-In","ms":5000})
    )));
    let c = item(&s, "clip", "Walk-In");
    assert_eq!(
        (c["state"].clone(), c["positionMs"].clone()),
        (json!("playing"), json!(5000))
    );
    assert!(ok(&press(&mut s, secs(2), "media_pause", json!("Walk-In"))));
    // on end to a scene: a clip that ends on air sends the show there
    assert!(ok(&press(
        &mut s,
        secs(3),
        "media_set",
        json!({"id":"Walk-In","loop":false})
    )));
    s.switch(secs(3), "Walk-In", None, Origin::Manual).unwrap();
    s.media_command(
        secs(3),
        "Walk-In",
        &MediaCommand::Seek {
            position_us: secs(7),
        },
    )
    .unwrap();
    s.media_command(secs(3), "Walk-In", &MediaCommand::Play)
        .unwrap();
    s.tick(secs(5)).unwrap();
    assert_eq!(s.program().map(String::as_str), Some("cam1"));
    // a cue carries a clip action
    assert!(ok(&press(
        &mut s,
        0,
        "cue_media",
        json!({"index":0,"op":"play","clip":"Walk-In"})
    )));
    let cue = s
        .state()
        .items
        .into_iter()
        .find(|i| i["kind"] == "cue")
        .unwrap();
    assert_eq!(cue["media"], json!({"op":"play","clip":"Walk-In"}));
    assert!(!ok(&press(
        &mut s,
        0,
        "cue_media",
        json!({"index":4,"op":"play","clip":"Walk-In"})
    )));
    assert!(!ok(&press(
        &mut s,
        0,
        "cue_media",
        json!({"index":0,"op":"dance","clip":"Walk-In"})
    )));
    assert!(ok(&press(
        &mut s,
        0,
        "cue_media",
        json!({"index":0,"op":null,"clip":"Walk-In"})
    )));
    assert_eq!(s.project().rundown.cues[0].actions.len(), 0);
    // removing: refused on air, then the clip, its scene and its file go
    s.switch(secs(6), "Walk-In", None, Origin::Manual).unwrap();
    assert!(!ok(&press(
        &mut s,
        secs(6),
        "media_remove",
        json!("Walk-In")
    )));
    assert!(
        s.project().media.len() == 1,
        "a refused remove changes nothing"
    );
    s.switch(secs(7), "wide", None, Origin::Manual).unwrap();
    assert!(ok(&press(
        &mut s,
        secs(7),
        "media_remove",
        json!("Walk-In")
    )));
    assert!(s.project().media.is_empty());
    assert_eq!(item(&s, "clip", "Walk-In"), Value::Null);
    assert!(s.project().scenes.iter().all(|x| x.id != "Walk-In"));
}

#[test]
fn a_clip_waits_for_its_decoder_before_its_clock_starts() {
    use studio_core::media::ClipHealth;
    let mut s = show(json!({}));
    s.set_clip_health(0, "bumper", ClipHealth::Preparing)
        .unwrap();
    // taking the scene asks it to play, but nothing runs yet
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    assert_eq!(
        s.clip_view("bumper", secs(3)).unwrap().state,
        ClipState::Preparing
    );
    assert_eq!(
        s.clip_view("bumper", secs(3)).unwrap().position_us,
        0,
        "not at wall speed"
    );
    assert_eq!(item(&s, "clip", "bumper")["state"], "preparing");
    assert_eq!(item(&s, "clip", "bumper")["preparing"], true);
    assert_eq!(item(&s, "clip", "bumper")["failed"], false);
    assert!(s.clip_audio(secs(3)).is_empty(), "no sound while preparing");
    // ready at 4 s: the clock starts then
    s.start_recording(secs(3)).unwrap();
    s.set_clip_health(secs(4), "bumper", ClipHealth::Ready)
        .unwrap();
    assert_eq!(s.clip_view("bumper", secs(6)).unwrap().position_us, secs(2));
    assert_eq!(
        s.clip_view("bumper", secs(6)).unwrap().state,
        ClipState::Playing
    );
    let (list, _) = s.stop_recording(secs(8)).unwrap();
    let plays: Vec<_> = list
        .media_events
        .iter()
        .filter(|e| matches!(e.op, MediaOp::Play { .. }))
        .collect();
    assert_eq!(
        plays.last().unwrap().at,
        secs(1),
        "the clock started when it was ready (1 s into the recording)"
    );
    // pausing a clip that is still waiting cancels the start
    let mut s = show(json!({}));
    s.set_clip_health(0, "bumper", ClipHealth::Preparing)
        .unwrap();
    s.media_command(secs(1), "bumper", &MediaCommand::Play)
        .unwrap();
    s.media_command(secs(2), "bumper", &MediaCommand::Pause)
        .unwrap();
    s.set_clip_health(secs(3), "bumper", ClipHealth::Ready)
        .unwrap();
    assert_eq!(
        s.clip_view("bumper", secs(9)).unwrap().state,
        ClipState::Paused
    );
    // a clip that was playing and stalls holds its place, then goes on
    let mut s = show(json!({}));
    s.media_command(secs(1), "bumper", &MediaCommand::Play)
        .unwrap();
    s.set_clip_health(secs(3), "bumper", ClipHealth::Preparing)
        .unwrap();
    assert_eq!(s.clip_view("bumper", secs(8)).unwrap().position_us, secs(2));
    assert_eq!(
        s.clip_view("bumper", secs(8)).unwrap().state,
        ClipState::Preparing
    );
    s.set_clip_health(secs(8), "bumper", ClipHealth::Ready)
        .unwrap();
    assert_eq!(s.clip_view("bumper", secs(9)).unwrap().position_us, secs(3));
}

#[test]
fn a_clip_whose_decoder_fails_says_why_and_falls_back_as_its_end_says() {
    use studio_core::media::ClipHealth;
    for (on_end, check) in [
        ("hold", "hold"),
        ("black", "black"),
        ("previous", "previous"),
        ("scene:cam1", "scene"),
    ] {
        let mut s = show(json!({"on_end": on_end}));
        s.set_clip_health(0, "bumper", ClipHealth::Preparing)
            .unwrap();
        s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
        s.set_clip_health(
            secs(6),
            "bumper",
            ClipHealth::Failed("the file has no picture".into()),
        )
        .unwrap();
        let v = s.clip_view("bumper", secs(7)).unwrap();
        assert_eq!(v.state, ClipState::Error, "{on_end}");
        assert_eq!(v.error.as_deref(), Some("the file has no picture"));
        assert_eq!(v.position_us, 0, "never ran at wall speed");
        let it = item(&s, "clip", "bumper");
        assert_eq!(
            (it["state"].clone(), it["error"].clone()),
            (json!("error"), json!("the file has no picture"))
        );
        assert!(s.clip_audio(secs(7)).is_empty());
        let events: Vec<_> = s.take_clip_events().into_iter().map(|e| e.kind).collect();
        assert!(events.contains(&ClipEventKind::Failed), "{on_end}");
        match check {
            "black" => assert!(v.black),
            "previous" => assert_eq!(s.program().map(String::as_str), Some("wide")),
            "scene" => assert_eq!(s.program().map(String::as_str), Some("cam1")),
            _ => assert_eq!(s.program().map(String::as_str), Some("bumper")),
        }
        // it will not play, and says why; stop is harmless
        let r = press(&mut s, secs(8), "media_play", json!({"clip":"bumper"}));
        assert!(
            !ok(&r)
                && r["error"]
                    .as_str()
                    .unwrap()
                    .contains("the file has no picture"),
            "{r}"
        );
        assert!(!ok(&press(
            &mut s,
            secs(8),
            "media_seek",
            json!({"clip":"bumper","position_us":0})
        )));
        assert!(ok(&press(
            &mut s,
            secs(8),
            "media_stop",
            json!({"clip":"bumper"})
        )));
        // the host makes it good again: back to idle, playable
        s.set_clip_health(secs(9), "bumper", ClipHealth::Ready)
            .unwrap();
        assert_eq!(
            s.clip_view("bumper", secs(9)).unwrap().state,
            ClipState::Idle
        );
        assert!(ok(&press(
            &mut s,
            secs(9),
            "media_play",
            json!({"clip":"bumper"})
        )));
        assert_eq!(
            s.clip_view("bumper", secs(10)).unwrap().state,
            ClipState::Playing
        );
    }
    // next_cue chains on, a playing clip that fails stops where it was
    let mut s = show(json!({"on_end":"next_cue"}));
    let mut p = s.project().clone();
    p.rundown = Rundown {
        cues: vec![Cue {
            id: "after".into(),
            name: "After".into(),
            actions: vec![CueAction::Scene {
                scene: "cam1".into(),
                transition: None,
            }],
            timer_us: None,
        }],
    };
    let mut s2 = Studio::new(p);
    std::mem::swap(&mut s, &mut s2);
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    s.set_clip_health(
        secs(3),
        "bumper",
        ClipHealth::Failed("decoder stopped".into()),
    )
    .unwrap();
    assert_eq!(
        s.program().map(String::as_str),
        Some("cam1"),
        "the next cue ran"
    );
    assert_eq!(
        s.clip_view("bumper", secs(4)).unwrap().position_us,
        secs(2),
        "held where it was"
    );
}

#[test]
fn the_host_reports_clip_health_through_a_press() {
    let mut s = show(json!({}));
    assert!(ok(&press(
        &mut s,
        0,
        "clip_health",
        json!({"clip":"bumper","state":"preparing"})
    )));
    s.switch(secs(1), "bumper", None, Origin::Manual).unwrap();
    assert_eq!(item(&s, "clip", "bumper")["state"], "preparing");
    assert!(ok(&press(
        &mut s,
        secs(2),
        "clip_health",
        json!({"clip":"bumper","state":"ready"})
    )));
    assert_eq!(item(&s, "clip", "bumper")["state"], "playing");
    assert!(ok(&press(
        &mut s,
        secs(3),
        "clip_health",
        json!({"clip":"bumper","state":"failed"})
    )));
    assert_eq!(item(&s, "clip", "bumper")["state"], "error");
    for arg in [
        json!({"clip":"ghost","state":"ready"}),
        json!({"clip":"bumper","state":"asleep"}),
        json!({"state":"ready"}),
    ] {
        assert!(
            !ok(&press(&mut s, secs(4), "clip_health", arg.clone())),
            "{arg}"
        );
    }
}

// ----- removing a media item from the project -----

mod removal {
    use super::*;
    use studio_core::layout::LayoutUse;
    use studio_core::media::MediaItem;
    use studio_core::scene::{Layer, Scene, Source, SourceKind};

    fn clip_source(id: &str, path: &str) -> Source {
        Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Media {
                path: path.into(),
                looped: false,
                start_at_us: 0,
                end_at_us: None,
                volume: 1.0,
                audio: true,
                on_end: studio_core::media::OnEnd::Hold,
                play_on_take: true,
            },
        }
    }

    /// The wide shot on air; a file "intro" with two clips on it ("bumper", alone in its own scene,
    /// and "extra"), a scene "pip" that shows the wide shot with "bumper" over it, a scene "grid"
    /// whose layout slot "inset" holds "extra", and a clip "other" on a different file that goes
    /// to "bumper" when it ends.
    fn project() -> Studio {
        let mut p = common::project();
        p.default_transition = Transition::Cut;
        for (id, path, secs_) in [
            ("intro", "/media/intro.mp4", 10),
            ("keep", "/media/keep.mp4", 5),
        ] {
            p.media.push(MediaItem {
                id: id.into(),
                name: id.into(),
                path: path.into(),
                duration_us: secs(secs_),
                size_bytes: 1,
                has_audio: true,
                width: Some(320),
                height: Some(180),
                thumbnail: None,
            });
        }
        p.sources.push(clip_source("bumper", "/media/intro.mp4"));
        p.sources.push(clip_source("extra", "/media/intro.mp4"));
        let mut other = clip_source("other", "/media/keep.mp4");
        if let SourceKind::Media { on_end, .. } = &mut other.kind {
            *on_end = studio_core::media::OnEnd::Scene("bumper".into());
        }
        p.sources.push(other);
        p.scenes.push(Scene {
            id: "bumper".into(),
            name: "Bumper".into(),
            layers: vec![Layer::full("bumper")],
        });
        p.scenes.push(Scene {
            id: "pip".into(),
            name: "Picture in picture".into(),
            layers: vec![Layer::full("cw"), Layer::full("bumper")],
        });
        p.scenes.push(Scene {
            id: "grid".into(),
            name: "Grid".into(),
            layers: vec![Layer::full("c1")],
        });
        p.scenes.push(Scene {
            id: "keep".into(),
            name: "Keep".into(),
            layers: vec![Layer::full("other")],
        });
        p.scene_layouts.insert(
            "grid".into(),
            LayoutUse {
                layout: "full-content".into(),
                slots: [("inset".to_string(), "extra".to_string())].into(),
            },
        );
        let mut s = Studio::new(p);
        s.switch(0, "wide", None, Origin::Manual).unwrap();
        s
    }

    fn remove(s: &mut Studio, now: u64, id: &str) -> Value {
        press(s, now, "media_remove", json!({"id": id}))
    }

    fn has_source(s: &Studio, id: &str) -> bool {
        s.project().sources.iter().any(|x| x.id == id)
    }

    #[test]
    fn removing_a_file_takes_its_clips_and_empties_the_places_that_showed_them() {
        let mut s = project();
        let r = press(
            &mut s,
            0,
            "cue_add",
            json!({"name":"Bumper","actions":[{"type":"scene","scene":"bumper"},{"type":"media","clip":"bumper","command":{"type":"play"}}]}),
        );
        assert!(ok(&r), "{r}");
        let r = remove(&mut s, secs(1), "intro");
        assert!(ok(&r), "{r}");
        // the file, both clips and the scene made only of the clip are gone
        assert!(s.project().media.iter().all(|m| m.id != "intro"));
        assert!(!has_source(&s, "bumper") && !has_source(&s, "extra"));
        assert!(s.project().scenes.iter().all(|x| x.id != "bumper"));
        // the scene that showed the wide shot with the clip over it keeps the wide shot
        let pip = s.project().scene("pip").unwrap();
        assert_eq!(pip.layers.len(), 1);
        assert_eq!(pip.layers[0].source, "cw");
        // the layout slot that held the clip is empty, the scene stays
        assert!(s.project().scene("grid").is_some());
        assert!(s.project().scene_layouts["grid"].slots.is_empty());
        assert!(
            s.project().problems().is_empty(),
            "{:?}",
            s.project().problems()
        );
        // a step that took the clip's scene and played the clip keeps nothing of it
        let cue = &s.project().rundown.cues[0];
        assert!(cue.actions.is_empty(), "{:?}", cue.actions);
        // a clip that went to the removed scene when it ended now holds
        match &s
            .project()
            .sources
            .iter()
            .find(|x| x.id == "other")
            .unwrap()
            .kind
        {
            SourceKind::Media { on_end, .. } => {
                assert_eq!(*on_end, studio_core::media::OnEnd::Hold)
            }
            _ => unreachable!(),
        }
        // what plays another file is untouched
        assert!(s.project().media.iter().any(|m| m.id == "keep"));
        assert!(s.project().scene("keep").is_some());
        // and the engine still ticks, with nothing left to decode or mix for the clips
        s.tick(secs(2)).unwrap();
        assert!(s.clip_view("bumper", secs(2)).is_none());
        assert!(s.clip_audio(secs(2)).is_empty());
    }

    #[test]
    fn removing_by_a_clips_id_means_its_file() {
        let mut s = project();
        let r = remove(&mut s, 0, "extra");
        assert!(ok(&r), "{r}");
        assert!(s.project().media.iter().all(|m| m.id != "intro"));
        assert!(!has_source(&s, "bumper"));
    }

    #[test]
    fn the_last_item_can_go_and_the_pool_is_empty() {
        let mut s = project();
        assert!(ok(&remove(&mut s, 0, "intro")));
        assert!(ok(&remove(&mut s, 0, "keep")));
        assert!(s.project().media.is_empty());
        assert!(s
            .project()
            .sources
            .iter()
            .all(|x| !matches!(x.kind, SourceKind::Media { .. })));
        let items = s.state().items;
        assert!(items
            .iter()
            .all(|i| i["kind"] != "clip" && i["kind"] != "media_item"));
        assert!(!ok(&remove(&mut s, 0, "keep")), "nothing left to remove");
        assert!(
            !ok(&remove(&mut s, 0, "c1")),
            "a camera is not a media item"
        );
        assert!(has_source(&s, "c1"));
    }

    #[test]
    fn nothing_is_removed_while_a_scene_that_shows_it_is_on_air_or_in_preview() {
        for scene in ["bumper", "pip"] {
            let mut s = project();
            s.switch(secs(1), scene, None, Origin::Manual).unwrap();
            let before = s.project().clone();
            let r = remove(&mut s, secs(2), "intro");
            assert!(!ok(&r), "{scene}: {r}");
            assert_eq!(s.project(), &before, "{scene}: a refusal changes nothing");
            let clip = item(&s, "clip", "bumper");
            assert_eq!(clip["remove_blocked"], "media_on_air", "{scene}");
            // off air it goes
            s.switch(secs(3), "wide", None, Origin::Manual).unwrap();
            assert!(ok(&remove(&mut s, secs(4), "intro")), "{scene}");
        }
        // the layout slot's scene counts too
        let mut s = project();
        s.switch(secs(1), "grid", None, Origin::Manual).unwrap();
        assert!(!ok(&remove(&mut s, secs(2), "intro")));
        // preview
        let mut s = project();
        assert!(ok(&press(&mut s, 0, "preview:pip", json!(null))));
        let r = remove(&mut s, secs(1), "intro");
        assert!(!ok(&r), "{r}");
        assert_eq!(
            item(&s, "clip", "bumper")["remove_blocked"],
            "media_in_preview"
        );
        assert!(ok(&press(&mut s, secs(2), "preview:cam1", json!(null))));
        assert!(ok(&remove(&mut s, secs(3), "intro")));
    }

    #[test]
    fn a_clip_that_is_playing_is_not_removed_from_under_its_sound() {
        let mut s = project();
        let r = press(&mut s, secs(1), "media_play", json!({"clip": "extra"}));
        assert!(ok(&r), "{r}");
        s.tick(secs(2)).unwrap();
        assert_eq!(
            s.clip_view("extra", secs(2)).unwrap().state,
            ClipState::Playing
        );
        let before = s.project().clone();
        let r = remove(&mut s, secs(2), "intro");
        assert!(!ok(&r), "{r}");
        assert_eq!(s.project(), &before);
        assert_eq!(item(&s, "clip", "extra")["remove_blocked"], "media_playing");
        assert!(ok(&press(
            &mut s,
            secs(3),
            "media_stop",
            json!({"clip": "extra"})
        )));
        assert!(ok(&remove(&mut s, secs(4), "intro")));
        assert!(s.clip_audio(secs(4)).is_empty());
    }

    #[test]
    fn a_clip_in_the_show_stays_while_it_is_being_recorded() {
        let mut s = project();
        // a file nobody plays is only a file: it can go during a recording
        assert!(ok(&press(
            &mut s,
            0,
            "media_import",
            json!({"id":"spare","path":"/media/spare.mp4","duration_us":secs(3),"clip":false})
        )));
        s.start_recording(secs(1)).unwrap();
        s.tick(secs(2)).unwrap();
        let before = s.project().clone();
        let r = remove(&mut s, secs(3), "intro");
        assert!(!ok(&r), "{r}");
        assert_eq!(s.project(), &before);
        assert_eq!(
            item(&s, "clip", "bumper")["remove_blocked"],
            "media_recorded"
        );
        assert!(ok(&remove(&mut s, secs(3), "spare")));
        assert!(s.recording(), "the recording runs on");
        s.stop_recording(secs(5)).unwrap();
        // after it ends the item can go
        assert!(ok(&remove(&mut s, secs(6), "intro")));
    }

    #[test]
    fn the_state_says_which_file_a_clip_plays() {
        let s = project();
        let clip = item(&s, "clip", "bumper");
        assert_eq!(clip["media"], "intro");
        assert_eq!(clip["remove_blocked"], Value::Null);
    }
}
