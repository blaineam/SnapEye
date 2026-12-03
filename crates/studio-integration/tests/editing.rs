//! Editing a recording through the protocol: a real directed recording, edited by presses, then
//! exported. After every edit the list must still be one unbroken program, undo must put back
//! exactly what was there, and a refused edit must change nothing.

mod common;

use std::collections::BTreeMap;

use proptest::prelude::*;
use serde_json::{json, Value};
use studio_core::edit::{EditList, Origin};
use studio_core::editor::EditSession;
use studio_core::edl::{to_cmx3600, EdlOptions};
use studio_core::fcpxml::{to_fcpxml, FcpxmlOptions};
use studio_core::studio::Studio;
use studio_core::time::{secs, Micros};
use studio_core::transition::Transition;
use studio_core::ui::{dispatch, Surface};

/// A recording made the way the live show makes one: switches, a title up and down.
fn recorded() -> (EditSession, Micros) {
    let mut s = Studio::new(common::project());
    s.switch(0, "wide", None, Origin::Manual).unwrap();
    s.start_recording(secs(1)).unwrap();
    s.switch(secs(3), "cam1", None, Origin::Auto).unwrap();
    s.show_title(
        secs(4),
        "lower-third",
        BTreeMap::from([("name".into(), "Ann".into())]),
    )
    .unwrap();
    s.switch(secs(8), "cam2", None, Origin::Auto).unwrap();
    s.hide_titles(secs(9));
    s.switch(secs(12), "wide", None, Origin::Manual).unwrap();
    let (list, len) = s.stop_recording(secs(16)).unwrap();
    (EditSession::new(list, len, &common::project()), len)
}

fn press(s: &mut EditSession, id: &str, arg: Value) -> Value {
    dispatch(s, 0, &json!({"op":"press","id":id,"arg":arg}))
}

fn exports_are_sound(s: &EditSession) {
    let opts = EdlOptions::default();
    let edl = to_cmx3600(s.list(), s.end(), &opts);
    let shots = s.list().segments(s.end()).len();
    let events = edl
        .lines()
        .filter(|l| l.len() > 3 && l.as_bytes()[..3].iter().all(u8::is_ascii_digit))
        .count();
    assert!(events >= shots, "EDL lost shots: {events} < {shots}\n{edl}");
    let xml = to_fcpxml(
        s.list(),
        s.end(),
        &FcpxmlOptions {
            name: "T".into(),
            width: 160,
            height: 90,
            media: BTreeMap::new(),
        },
    );
    roxmltree::Document::parse_with_options(
        &xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .expect("the FCPXML is well formed");
}

#[test]
fn the_editor_surface_edits_a_real_recording_and_the_exports_follow() {
    let (mut s, _len) = recorded();
    let st = s.state();
    let shots = st.items.iter().filter(|i| i["kind"] == "shot").count();
    let titles = st.items.iter().filter(|i| i["kind"] == "title").count();
    assert_eq!((shots, titles), (4, 1), "{:?}", st.items);
    let original = s.list().clone();

    // move the second cut 1 s later; the title and layout logs are not disturbed
    let r = press(&mut s, "edit:move_cut", json!({"index":1,"at":secs(3)}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(s.list().events[1].at, secs(3));
    exports_are_sound(&s);

    // trim the in point of the third shot, the out point of the last
    assert_eq!(
        press(&mut s, "edit:trim_in", json!({"segment":2,"at":secs(7)}))["ok"],
        true
    );
    assert_eq!(
        press(&mut s, "edit:trim_out", json!({"segment":3,"at":secs(14)}))["ok"],
        true
    );
    assert_eq!(s.end(), secs(14));
    exports_are_sound(&s);

    // delete a cut: the previous shot runs on
    let n = s.list().events.len();
    assert_eq!(
        press(&mut s, "edit:delete_cut", json!({"index":2}))["ok"],
        true
    );
    assert_eq!(s.list().events.len(), n - 1);
    exports_are_sound(&s);

    // show another scene in a shot; the same scene as a neighbour merges the shots
    let n = s.list().events.len();
    assert_eq!(
        press(
            &mut s,
            "edit:set_shot",
            json!({"index":1,"scene":"standby"})
        )["ok"],
        true
    );
    assert_eq!(s.list().events[1].scene, "standby");
    assert_eq!(
        press(
            &mut s,
            "edit:set_shot",
            json!({"index":1,"scene":"standby"})
        )["ok"],
        false
    );
    assert_eq!(s.list().events.len(), n);
    exports_are_sound(&s);

    assert_eq!(
        press(&mut s, "edit:swap_scene", json!({"index":1,"scene":"cam2"}))["ok"],
        true
    );
    assert_eq!(s.list().events[1].scene, "cam2");
    assert_eq!(press(&mut s, "edit:undo", json!(null))["ok"], true);
    assert_eq!(s.list().events[1].scene, "standby");
    assert_eq!(press(&mut s, "edit:redo", json!(null))["ok"], true);
    exports_are_sound(&s);

    // add a cut, then a title, move it, delete it
    assert_eq!(
        press(&mut s, "edit:add_cut", json!({"at":secs(5),"scene":"cam1"}))["ok"],
        true
    );
    assert_eq!(
        press(
            &mut s,
            "edit:add_title",
            json!({"template":"title","values":{"title":"Hi"},"start":secs(1),"end":secs(2)})
        )["ok"],
        true
    );
    assert_eq!(
        press(
            &mut s,
            "edit:move_title",
            json!({"index":0,"start":secs(2)})
        )["ok"],
        true
    );
    let edl = to_cmx3600(s.list(), s.end(), &EdlOptions::default());
    assert!(edl.contains("* TITLE title UP"), "{edl}");
    assert_eq!(
        press(&mut s, "edit:delete_title", json!({"index":0}))["ok"],
        true
    );
    assert!(s.problems().is_empty(), "{:?}", s.problems());
    exports_are_sound(&s);

    // refused edits say why and change nothing
    let before = s.list().clone();
    for (id, arg) in [
        ("edit:move_cut", json!({"index":1,"at":secs(100)})),
        ("edit:move_cut", json!({"index":99,"at":0})),
        ("edit:add_cut", json!({"at":secs(5),"scene":"nonexistent"})),
        ("edit:trim_out", json!({"segment":99,"at":0})),
        ("edit:delete_title", json!({"index":42})),
        ("edit:move_cut", json!({"wrong":"shape"})),
    ] {
        let r = press(&mut s, id, arg);
        assert_eq!(r["ok"], false, "{id}: {r}");
    }
    assert_eq!(s.list(), &before);
    assert_eq!(press(&mut s, "edit:nonsense", json!(null))["ok"], false);

    // undo everything, exactly back to the recording; redo everything, back to the edit
    let edited = (s.list().clone(), s.end());
    while s.can_undo() {
        assert_eq!(press(&mut s, "edit:undo", json!(null))["ok"], true);
    }
    assert_eq!(s.list(), &original);
    assert_eq!(s.end(), secs(15));
    while s.can_redo() {
        assert_eq!(press(&mut s, "edit:redo", json!(null))["ok"], true);
    }
    assert_eq!((s.list().clone(), s.end()), edited);
}

#[test]
fn editing_rules_hold() {
    let (mut s, len) = recorded();
    // the last cut of a one-shot program cannot go; an end past the material cannot be asked for
    assert!(s.trim_out(3, len + secs(5)).is_err());
    // the same scene as the shot it lands in is refused
    assert!(s.add_cut(secs(5), "cam1", Transition::Cut).is_err());
    // deleting the first cut makes the next shot start at the program start
    s.delete_cut(0).unwrap();
    assert_eq!(s.list().events[0].at, 0);
    // a title may not overlap itself
    s.add_title("title", BTreeMap::new(), secs(1), secs(3))
        .unwrap();
    assert!(s
        .add_title("title", BTreeMap::new(), secs(2), secs(4))
        .is_err());
    // an edit can change a transition
    s.set_transition(
        1,
        Transition::Fade {
            duration_us: secs(1),
        },
    )
    .unwrap();
    assert!(matches!(
        s.list().events[1].transition,
        Transition::Fade { .. }
    ));
    assert!(s.problems().is_empty());
}

#[derive(Clone, Debug)]
enum Op {
    Move(usize, u64),
    TrimIn(usize, u64),
    TrimOut(usize, u64),
    Delete(usize),
    Add(u64, usize),
    AddTitle(u64, u64),
    MoveTitle(usize, u64),
    DeleteTitle(usize),
    DeleteRange(u64, u64),
    Undo,
    Redo,
}

fn op() -> impl Strategy<Value = Op> {
    let t = 0u64..20_000_000;
    prop_oneof![
        (0usize..6, t.clone()).prop_map(|(i, a)| Op::Move(i, a)),
        (0usize..6, t.clone()).prop_map(|(i, a)| Op::TrimIn(i, a)),
        (0usize..6, t.clone()).prop_map(|(i, a)| Op::TrimOut(i, a)),
        (0usize..6).prop_map(Op::Delete),
        (t.clone(), 0usize..4).prop_map(|(a, s)| Op::Add(a, s)),
        (t.clone(), t.clone()).prop_map(|(a, b)| Op::AddTitle(a, b)),
        (0usize..4, t.clone()).prop_map(|(i, a)| Op::MoveTitle(i, a)),
        (0usize..4).prop_map(Op::DeleteTitle),
        (t.clone(), t.clone()).prop_map(|(a, b)| Op::DeleteRange(a, b)),
        Just(Op::Undo),
        Just(Op::Redo),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// Whatever is pressed, the list stays valid, a refused edit changes nothing, and the exports
    /// still describe one program.
    #[test]
    fn any_sequence_of_edits_keeps_the_list_valid(ops in proptest::collection::vec(op(), 1..40)) {
        let (mut s, _) = recorded();
        let scenes = ["cam1", "cam2", "wide", "standby"];
        for o in ops {
            let before: (EditList, Micros) = (s.list().clone(), s.end());
            let res = match o {
                Op::Move(i, a) => s.move_cut(i, a),
                Op::TrimIn(i, a) => s.trim_in(i, a),
                Op::TrimOut(i, a) => s.trim_out(i, a),
                Op::Delete(i) => s.delete_cut(i),
                Op::Add(a, sc) => s.add_cut(a, scenes[sc], Transition::Cut),
                Op::AddTitle(a, b) => s.add_title("title", BTreeMap::new(), a, b),
                Op::MoveTitle(i, a) => s.move_title(i, a, None),
                Op::DeleteTitle(i) => s.delete_title(i),
                Op::DeleteRange(a, b) => s.delete_range(a, b),
                Op::Undo => s.undo(),
                Op::Redo => s.redo(),
            };
            if res.is_err() {
                prop_assert_eq!((s.list().clone(), s.end()), before);
            }
            prop_assert!(s.problems().is_empty(), "{:?}", s.problems());
            let kept = s.kept_ranges();
            let total: Micros = kept.iter().map(|r| r.to_us - r.from_us).sum();
            prop_assert_eq!(total, s.end());
            for w in kept.windows(2) {
                prop_assert!(w[0].to_us < w[1].from_us);
            }
            let spans = s.title_spans();
            for sp in &spans {
                prop_assert!(sp.start < sp.end && sp.end <= s.end());
            }
        }
        exports_are_sound(&s);
        // undo all the way is the recording
        while s.can_undo() { s.undo().unwrap(); }
        let (fresh, _) = recorded();
        prop_assert_eq!(s.list(), fresh.list());
    }
}

/// The edit ids in `design/STUDIO-PROTOCOL.md` are exactly the ones the editor offers or
/// understands.
#[test]
fn the_documented_edit_ids_are_the_editors() {
    let doc = include_str!("../../../design/STUDIO-PROTOCOL.md").replace("\r\n", "\n");
    let block = doc
        .split("```edit-ids\n")
        .nth(1)
        .and_then(|b| b.split("```").next())
        .expect("the document has an edit-ids block");
    let ids: Vec<&str> = block
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let (mut s, _) = recorded();
    for id in &ids {
        // an unknown id is `Unknown`; anything else (done, or refused for its argument) is known
        let r = s.press(0, id, None);
        assert!(
            !matches!(r, Err(studio_core::ui::PressError::Unknown(_))),
            "{id} is documented but not understood"
        );
    }
    assert!(ids.len() >= 14);
    for c in s.state().controls {
        assert!(
            ids.contains(&c.id.as_str()),
            "{} is offered but not documented",
            c.id
        );
    }
}

/// The recording above: wide 0-2 s, cam1 2-7 s, cam2 7-11 s, wide 11-15 s (program time, the
/// recording started at 1 s); title up 3 s to 8 s.
#[test]
fn deleting_the_middle_shifts_what_follows_and_reports_the_kept_stretches() {
    let (mut s, len) = recorded();
    let before = s.list().events.clone();
    let n = before.len();
    assert_eq!(s.kept_ranges().len(), 1);
    let r = press(
        &mut s,
        "edit:delete_range",
        json!({"from_us": secs(4), "to_us": secs(9)}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(s.end(), len - secs(5));
    // the cut at 7 s was inside the range; the cam2 shot that was in force at 9 s starts at 4 s
    let ev = &s.list().events;
    assert!(ev.iter().all(|e| e.at < s.end()));
    assert_eq!(ev.len(), n);
    let at4 = ev.iter().find(|e| e.at == secs(4)).expect("a cut at 4 s");
    assert_eq!(at4.scene, "cam2");
    // the later wide cut moved earlier by 5 s
    assert!(ev
        .iter()
        .any(|e| e.scene == "wide" && e.at == before[n - 1].at - secs(5)));
    // the title (3 s..8 s) lost the part inside the range: 3 s..4 s
    let spans = s.title_spans();
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].start, spans[0].end), (secs(3), secs(4)));
    // the stretches kept: 0..4 s and 9 s to the end of the recording
    let k = s.kept_ranges();
    assert_eq!(k.len(), 2);
    assert_eq!((k[0].from_us, k[0].to_us), (0, secs(4)));
    assert_eq!((k[1].from_us, k[1].to_us), (secs(9), len));
    assert!(s.problems().is_empty(), "{:?}", s.problems());
    exports_are_sound(&s);

    // a second delete across the join is recorded on the recording clock and merged
    assert_eq!(
        press(
            &mut s,
            "edit:delete_range",
            json!({"from_us": secs(2), "to_us": secs(6)})
        )["ok"],
        true
    );
    let k = s.kept_ranges();
    assert_eq!(k.len(), 2);
    assert_eq!((k[0].from_us, k[0].to_us), (0, secs(2)));
    assert_eq!(k[1].to_us, len);
    let total: Micros = k.iter().map(|r| r.to_us - r.from_us).sum();
    assert_eq!(total, s.end());

    // undo twice is the recording again, with its length and no deletes
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(s.end(), len);
    assert_eq!(s.list().events, before);
    assert!(s.list().removed.is_empty());
    s.redo().unwrap();
    assert_eq!(s.end(), len - secs(5));
}

#[test]
fn a_title_spanning_the_range_stays_one_shorter_span_and_refusals_change_nothing() {
    let (mut s, len) = recorded();
    // the title runs 3 s to 8 s; delete 5 s..6 s inside it
    s.delete_range(secs(5), secs(6)).unwrap();
    let spans = s.title_spans();
    assert_eq!((spans[0].start, spans[0].end), (secs(3), secs(7)));
    // delete the tail: nothing carries past the end
    let end = s.end();
    s.delete_range(end - secs(2), end).unwrap();
    assert_eq!(s.end(), len - secs(3));
    assert!(s.problems().is_empty());
    // a title wholly inside goes
    s.delete_range(secs(2), secs(9)).unwrap();
    assert!(s.title_spans().iter().all(|t| t.end <= s.end()));

    let (mut s, len) = recorded();
    let before = (s.list().clone(), s.end());
    for (a, b) in [
        (secs(5), secs(5)),
        (secs(6), secs(5)),
        (secs(1), len + secs(1)),
        (0, len),
    ] {
        assert!(s.delete_range(a, b).is_err(), "{a}..{b}");
        assert_eq!((s.list().clone(), s.end()), before);
    }
    assert!(!s.can_undo());
}

#[test]
fn delete_cut_loses_no_time_but_delete_range_does() {
    let (mut s, len) = recorded();
    s.delete_cut(1).unwrap();
    assert_eq!(s.end(), len);
    assert!(s.list().removed.is_empty());
    s.delete_range(secs(1), secs(2)).unwrap();
    assert_eq!(s.end(), len - secs(1));
    assert_eq!(s.list().removed.len(), 1);
}
