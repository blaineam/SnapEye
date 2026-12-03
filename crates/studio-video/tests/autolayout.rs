//! The auto layout rules.

use std::collections::BTreeMap;

use studio_core::time::{ms, secs};
use studio_video::autolayout::*;
use studio_video::layout::Preset;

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
fn a_playing_video_puts_the_cameras_in_picture_in_picture_and_back_when_it_ends() {
    let mut a = armed();
    let mut i = inputs(&["c1", "c2"], &[]);
    let g = a.tick(0, &i).unwrap();
    assert_eq!(g.name, "grid");
    i.content = Some("slides".into());
    i.content_playing = true;
    let p = a.tick(secs(1), &i).unwrap();
    assert_eq!(p.name, "pip");
    assert_eq!(p.assign["content"], "slides");
    assert_eq!(p.assign["cam1"], "c1");
    assert_eq!(p.assign["cam2"], "c2");
    assert!(a.tick(secs(2), &i).is_none(), "no change, no new layout");
    i.content_playing = false;
    assert_eq!(
        a.tick(secs(3), &i).unwrap().name,
        "grid",
        "content changes bypass the dwell"
    );
    // Content with no cameras is just the content.
    let mut solo = armed();
    let mut i = inputs(&[], &[]);
    i.content = Some("slides".into());
    i.content_playing = true;
    assert_eq!(solo.tick(0, &i).unwrap().name, "content");
}

#[test]
fn guests_joining_and_leaving_change_the_layout_at_once() {
    let mut a = armed();
    assert_eq!(a.tick(0, &inputs(&["c1"], &[])).unwrap().name, "full");
    let two = a.tick(ms(100), &inputs(&["c1"], &["g1"])).unwrap();
    assert_eq!(two.name, "grid");
    assert_eq!(two.assign["tile2"], "g1");
    let three = a.tick(ms(200), &inputs(&["c1"], &["g1", "g2"])).unwrap();
    assert_eq!(three.assign.len(), 3);
    assert_eq!(
        a.tick(ms(300), &inputs(&["c1"], &["g2"])).unwrap().assign["tile2"],
        "g2"
    );
}

#[test]
fn the_speaker_gets_the_big_tile_but_not_on_every_breath() {
    let mut a = armed();
    let mut i = inputs(&["c1", "c2", "c3"], &[]);
    assert_eq!(a.tick(0, &i).unwrap().name, "grid");
    speaking(&mut i, "c2", 0.9);
    // Only the speaker moved: wait out the dwell (3 s) from the last change.
    assert!(a.tick(secs(1), &i).is_none());
    let s = a.tick(secs(4), &i).unwrap();
    assert_eq!(s.name, "speaker");
    assert_eq!(s.assign["speaker"], "c2");
    assert_eq!(s.assign["strip1"], "c1");
    assert_eq!(s.assign["strip2"], "c3");
    speaking(&mut i, "c3", 0.8);
    assert!(
        a.tick(secs(5), &i).is_none(),
        "too soon to move the speaker"
    );
    assert_eq!(a.tick(secs(8), &i).unwrap().assign["speaker"], "c3");
    // A faint voice is not a speaker.
    let mut quiet = armed();
    let mut j = inputs(&["c1", "c2"], &[]);
    speaking(&mut j, "c1", 0.1);
    assert_eq!(quiet.tick(0, &j).unwrap().name, "grid");
}

#[test]
fn many_feeds_page_through_the_gallery() {
    let mut a = armed();
    let feeds: Vec<String> = (1..=12).map(|n| format!("p{n}")).collect();
    let i = AutoInputs {
        cameras: feeds.clone(),
        ..AutoInputs::default()
    };
    let first = a.tick(0, &i).unwrap();
    assert_eq!(first.assign.len(), 9);
    assert_eq!(first.assign["tile1"], "p1");
    assert!(a.tick(secs(5), &i).is_none());
    let second = a.tick(secs(9), &i).unwrap();
    assert_eq!(second.assign.len(), 3, "the rest on page two");
    assert_eq!(second.assign["tile1"], "p10");
    assert!(matches!(second.preset, Preset::Grid { n: 3 }));
    assert_eq!(
        a.tick(secs(17), &i).unwrap().assign["tile1"],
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
fn every_chosen_layout_has_no_assignment_problems() {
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
        let s = a.tick(secs(100), &i).unwrap();
        assert!(
            s.problems(16.0 / 9.0).is_empty(),
            "{}: {:?}",
            s.name,
            s.problems(16.0 / 9.0)
        );
        for src in s.assign.values() {
            assert!(
                i.cameras.contains(src)
                    || i.guests.contains(src)
                    || Some(src) == i.content.as_ref()
            );
        }
    }
}
