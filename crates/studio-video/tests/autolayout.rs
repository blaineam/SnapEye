//! The auto layout rules (they choose studio-core layout ids and fill their slots).

use std::collections::BTreeMap;

use studio_core::layout::presets;
use studio_core::time::{ms, secs};
use studio_video::autolayout::*;

fn armed() -> AutoLayout {
    let mut a = AutoLayout::new(AutoConfig::default());
    a.arm(true);
    a
}

fn inputs(cams: &[&str], guests: &[&str]) -> AutoInputs {
    AutoInputs {
        cameras: cams.iter().map(|s| s.to_string()).collect(),
        guests: guests.iter().map(|s| s.to_string()).collect(),
        ..AutoInputs::default()
    }
}

fn speaking(i: &mut AutoInputs, who: &str, level: f32) {
    i.levels = BTreeMap::from([(who.to_string(), level)]);
}

#[test]
fn nothing_happens_until_it_is_armed_and_with_no_feeds() {
    let mut a = AutoLayout::new(AutoConfig::default());
    assert!(a.tick(0, &inputs(&["c1", "c2"], &[])).is_none(), "disarmed");
    a.arm(true);
    assert!(a.tick(0, &inputs(&[], &[])).is_none(), "no feeds");
    assert!(a.tick(0, &inputs(&["c1", "c2"], &[])).is_some());
}

#[test]
fn a_playing_video_puts_the_cameras_aside_and_back_when_it_ends() {
    let mut a = armed();
    let mut i = inputs(&["c1", "c2"], &[]);
    assert!(a.tick(0, &i).unwrap().layout.starts_with("gallery"));
    i.content = Some("slides".into());
    i.content_playing = true;
    let p = a.tick(secs(1), &i).unwrap();
    assert_eq!(p.layout, "content-sidebar-2");
    assert_eq!(p.slots["content"], "slides");
    assert_eq!(p.slots["cam1"], "c1");
    assert_eq!(p.slots["cam2"], "c2");
    assert!(a.tick(secs(2), &i).is_none(), "no change, no new layout");
    i.content_playing = false;
    assert!(
        a.tick(secs(3), &i).unwrap().layout.starts_with("gallery"),
        "content changes bypass the dwell"
    );
    // One camera: picture in picture in the chosen corner.
    let mut one = armed();
    let mut j = inputs(&["c1"], &[]);
    j.content = Some("slides".into());
    j.content_playing = true;
    assert_eq!(one.tick(0, &j).unwrap().layout, "pip-br");
    // Content with no cameras is just the content.
    let mut solo = armed();
    let mut k = inputs(&[], &[]);
    k.content = Some("slides".into());
    k.content_playing = true;
    assert_eq!(solo.tick(0, &k).unwrap().layout, "full-content");
}

#[test]
fn guests_joining_and_leaving_change_the_layout_at_once() {
    let mut a = armed();
    assert_eq!(
        a.tick(0, &inputs(&["c1"], &[])).unwrap().layout,
        "full-cam1"
    );
    let two = a.tick(ms(100), &inputs(&["c1"], &["g1"])).unwrap();
    assert_eq!(two.layout, "gallery-2");
    assert_eq!(two.slots["cam2"], "g1");
    let three = a.tick(ms(200), &inputs(&["c1"], &["g1", "g2"])).unwrap();
    assert_eq!(three.layout, "gallery-3");
    assert_eq!(three.slots.len(), 3);
    let five = a
        .tick(ms(300), &inputs(&["c1"], &["g1", "g2", "g3", "g4"]))
        .unwrap();
    assert_eq!(
        five.layout, "gallery-6",
        "the smallest gallery that holds five"
    );
    assert_eq!(
        a.tick(ms(400), &inputs(&["c1"], &["g2"])).unwrap().slots["cam2"],
        "g2"
    );
}

#[test]
fn the_speaker_gets_the_big_tile_but_not_on_every_breath() {
    let mut a = armed();
    let mut i = inputs(&["c1", "c2", "c3"], &[]);
    assert_eq!(a.tick(0, &i).unwrap().layout, "gallery-3");
    speaking(&mut i, "c2", 0.9);
    // Only the speaker moved: wait out the dwell (3 s) from the last change.
    assert!(a.tick(secs(1), &i).is_none());
    let s = a.tick(secs(4), &i).unwrap();
    assert_eq!(s.layout, "speaker-strip-3");
    assert_eq!(s.slots["cam1"], "c2", "the speaker is the big tile");
    assert_eq!(s.slots["cam2"], "c1");
    assert_eq!(s.slots["cam3"], "c3");
    speaking(&mut i, "c3", 0.8);
    assert!(
        a.tick(secs(5), &i).is_none(),
        "too soon to move the speaker"
    );
    assert_eq!(a.tick(secs(8), &i).unwrap().slots["cam1"], "c3");
    let mut quiet = armed();
    let mut j = inputs(&["c1", "c2"], &[]);
    speaking(&mut j, "c1", 0.1);
    assert!(
        quiet.tick(0, &j).unwrap().layout.starts_with("gallery"),
        "a faint voice is not a speaker"
    );
}

#[test]
fn many_feeds_page_through_the_gallery() {
    let mut a = armed();
    let feeds: Vec<String> = (1..=12).map(|n| format!("p{n}")).collect();
    let i = AutoInputs {
        cameras: feeds,
        ..AutoInputs::default()
    };
    let first = a.tick(0, &i).unwrap();
    assert_eq!(first.layout, "gallery-9");
    assert_eq!(first.slots.len(), 9);
    assert_eq!(first.slots["cam1"], "p1");
    assert!(a.tick(secs(5), &i).is_none());
    let second = a.tick(secs(9), &i).unwrap();
    assert_eq!(second.slots.len(), 3, "the rest on page two");
    assert_eq!(second.slots["cam1"], "p10");
    assert_eq!(second.layout, "gallery-3");
    assert_eq!(
        a.tick(secs(17), &i).unwrap().slots["cam1"],
        "p1",
        "and round again"
    );
}

#[test]
fn a_manual_change_quiets_the_autopilot_for_a_while() {
    let mut a = armed();
    let i = inputs(&["c1", "c2"], &[]);
    assert!(a.tick(0, &i).is_some());
    a.operator_changed(secs(10));
    assert!(a.tick(secs(11), &i).is_none());
    assert!(a.tick(secs(29), &i).is_none());
    assert_eq!(a.quiet_until(), secs(30));
    assert!(
        a.tick(secs(30), &i).is_some(),
        "it resumes and re-evaluates"
    );
    a.arm(false);
    assert!(a.tick(secs(40), &i).is_none());
}

#[test]
fn every_chosen_layout_exists_in_the_default_presets_and_its_slots_are_in_it() {
    let layouts = presets::all();
    let mut a = armed();
    let mut i = inputs(&["c1", "c2", "c3", "c4"], &["g1"]);
    i.content = Some("slides".into());
    for (playing, who) in [(false, None), (true, None), (false, Some("c3"))] {
        i.content_playing = playing;
        if let Some(w) = who {
            speaking(&mut i, w, 0.9);
        }
        a.operator_changed(0);
        a.arm(true);
        let c = a.tick(secs(100), &i).unwrap();
        let l = layouts
            .iter()
            .find(|l| l.id == c.layout)
            .unwrap_or_else(|| panic!("no preset {}", c.layout));
        for slot in c.slots.keys() {
            assert!(
                l.tiles.iter().any(|t| &t.slot == slot),
                "{}: no slot {slot}",
                c.layout
            );
        }
    }
}
