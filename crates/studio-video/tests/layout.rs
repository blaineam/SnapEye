//! Layout presets, tile assignment, snapping and the animated timeline (pure logic).

use std::collections::BTreeMap;

use studio_core::scene::{Corner, Rect};
use studio_core::time::{ms, secs};
use studio_video::layout::*;

const ASPECT: f32 = 16.0 / 9.0;

fn inside(r: &Rect) -> bool {
    r.x >= -1e-4
        && r.y >= -1e-4
        && r.x + r.w <= 1.0001
        && r.y + r.h <= 1.0001
        && r.w > 0.0
        && r.h > 0.0
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.intersect(b).is_some_and(|i| i.w > 1e-4 && i.h > 1e-4)
}

#[test]
fn every_preset_keeps_tiles_on_the_canvas_and_non_content_tiles_apart() {
    let presets = vec![
        Preset::Full {
            slot: "content".into(),
        },
        Preset::Pip {
            corner: Corner::BottomRight,
            fraction: 0.22,
            cams: 3,
        },
        Preset::SideBySide,
        Preset::SpeakerStrip { strip: 4 },
        Preset::Grid { n: 7 },
        Preset::ContentSidebar { n: 3 },
    ];
    for aspect in [ASPECT, 1.0, 9.0 / 16.0] {
        for p in &presets {
            let l = p.layout("x", aspect);
            assert!(!l.slots.is_empty());
            for s in &l.slots {
                assert!(inside(&s.rect), "{p:?} {aspect}: {} {:?}", s.name, s.rect);
            }
            // Tiles other than a full-frame content slot never overlap each other.
            let tiles: Vec<_> = l.slots.iter().filter(|s| s.name != "content").collect();
            for (i, a) in tiles.iter().enumerate() {
                for b in &tiles[i + 1..] {
                    assert!(
                        !overlap(&a.rect, &b.rect),
                        "{p:?} {aspect}: {} overlaps {}",
                        a.name,
                        b.name
                    );
                }
            }
        }
    }
}

#[test]
fn pip_goes_in_the_chosen_corner_and_stacks_away_from_it() {
    for (corner, right, bottom) in [
        (Corner::BottomRight, true, true),
        (Corner::BottomLeft, false, true),
        (Corner::TopRight, true, false),
        (Corner::TopLeft, false, false),
    ] {
        let l = Preset::Pip {
            corner,
            fraction: 0.2,
            cams: 2,
        }
        .layout("p", ASPECT);
        let c1 = &l.slots[1].rect;
        let c2 = &l.slots[2].rect;
        assert_eq!(c1.x > 0.5, right);
        assert_eq!(c1.y > 0.5, bottom);
        assert_eq!(c2.y < c1.y, bottom, "the second camera stacks inwards");
        assert!((c1.w - 0.2).abs() < 1e-5);
    }
}

#[test]
fn grids_of_two_to_sixteen_have_that_many_tiles_with_the_right_shape() {
    for n in 2..=16 {
        let l = Preset::Grid { n }.layout("g", ASPECT);
        assert_eq!(l.slots.len(), n);
        for s in &l.slots {
            // Every tile is 16:9 on a 16:9 canvas.
            assert!(
                (s.rect.w / s.rect.h - 1.0).abs() < 0.02,
                "n={n}: {:?}",
                s.rect
            );
        }
    }
    assert_eq!(grid_dims(4, ASPECT), (2, 2));
    assert_eq!(grid_dims(1, ASPECT), (1, 1));
    assert_eq!(grid_dims(9, ASPECT), (3, 3));
    // More than 16 is held to 16.
    assert_eq!(Preset::Grid { n: 40 }.layout("g", ASPECT).slots.len(), 16);
}

#[test]
fn feeds_are_assigned_to_the_slots_they_belong_in() {
    let l = Preset::Pip {
        corner: Corner::BottomRight,
        fraction: 0.2,
        cams: 2,
    }
    .layout("p", ASPECT);
    let a = auto_assign(&l, Some("slides"), &["camA", "camB"], &["guest1"]);
    assert_eq!(a["content"], "slides");
    assert_eq!(a["cam1"], "camA");
    assert_eq!(a["cam2"], "camB");
    // Guests fill the gallery slots after cameras.
    let g = Preset::Grid { n: 4 }.layout("g", ASPECT);
    let a = auto_assign(&g, None, &["camA"], &["g1", "g2"]);
    assert_eq!(a["tile1"], "camA");
    assert_eq!(a["tile2"], "g1");
    assert_eq!(a["tile3"], "g2");
    assert!(!a.contains_key("tile4"));
    // A layout with a slot the assignment does not have is reported.
    let mut spec = LayoutSpec::new(
        "s",
        Preset::SideBySide,
        &[("left", "a"), ("middle", "b")],
        LayoutAnim::Cut,
    );
    assert_eq!(spec.problems(ASPECT).len(), 1);
    spec.assign.remove("middle");
    assert!(spec.problems(ASPECT).is_empty());
    assert_eq!(
        spec.filled(ASPECT).len(),
        1,
        "only filled slots become tiles"
    );
}

#[test]
fn dragging_snaps_to_the_grid_and_stays_in_the_safe_area() {
    let r = snap(
        Rect {
            x: 0.013,
            y: 0.487,
            w: 0.31,
            h: 0.2,
        },
        0.05,
        0.05,
    );
    for v in [r.x, r.y, r.w, r.h] {
        assert!(((v / 0.05).round() * 0.05 - v).abs() < 1e-5, "{v}");
    }
    assert!(r.x >= 0.05 - 1e-6, "kept out of the margin: {r:?}");
    let off = snap(
        Rect {
            x: 0.95,
            y: 0.95,
            w: 0.3,
            h: 0.3,
        },
        0.05,
        0.05,
    );
    assert!(off.x + off.w <= 0.95 + 1e-5 && off.y + off.h <= 0.95 + 1e-5);
    let huge = snap(
        Rect {
            x: 0.0,
            y: 0.0,
            w: 2.0,
            h: 2.0,
        },
        0.0,
        0.05,
    );
    assert!((huge.w - 0.9).abs() < 1e-5);
}

fn two() -> (LayoutSpec, LayoutSpec) {
    let a = LayoutSpec::new(
        "one",
        Preset::Full {
            slot: "content".into(),
        },
        &[("content", "cam1")],
        LayoutAnim::Cut,
    );
    let mut b = LayoutSpec::new(
        "pip",
        Preset::Pip {
            corner: Corner::BottomRight,
            fraction: 0.25,
            cams: 1,
        },
        &[("content", "slides"), ("cam1", "cam1")],
        LayoutAnim::glide(1000),
    );
    b.names.insert("cam1".into(), "Sam".into());
    (a, b)
}

#[test]
fn a_layout_change_glides_with_easing_and_new_tiles_fade_in() {
    let (a, b) = two();
    let mut tl = LayoutTimeline::new(ASPECT);
    tl.set(0, a);
    tl.set(secs(5), b);
    let start = tl.frame_at(secs(5)).unwrap();
    let mid = tl.frame_at(secs(5) + ms(500)).unwrap();
    let end = tl.frame_at(secs(6)).unwrap();
    let cam = |f: &LayoutFrame| f.tiles.iter().find(|t| t.source == "cam1").unwrap().rect;
    let slides = |f: &LayoutFrame| {
        f.tiles
            .iter()
            .find(|t| t.source == "slides")
            .map(|t| t.opacity)
    };
    assert_eq!(cam(&start), Rect::FULL, "starts where it was");
    let (c0, cm, c1) = (cam(&start), cam(&mid), cam(&end));
    assert!(cm.w < c0.w && cm.w > c1.w, "between full and the pip size");
    assert!(
        (cm.w - (c0.w + c1.w) / 2.0).abs() < 1e-3,
        "ease in-out is halfway at half time"
    );
    assert!((c1.w - 0.25).abs() < 1e-5);
    assert_eq!(slides(&start), Some(0.0));
    assert!((slides(&mid).unwrap() - 0.5).abs() < 1e-3);
    assert_eq!(slides(&end), Some(1.0));
    assert_eq!(end.tiles.last().unwrap().label.as_deref(), Some("Sam"));
}

#[test]
fn a_cut_is_instant_and_tiles_that_leave_fade_out() {
    let (a, b) = two();
    let mut tl = LayoutTimeline::new(ASPECT);
    tl.set(0, b.clone());
    let mut cut = a;
    cut.anim = LayoutAnim::Cut;
    tl.set(secs(2), cut);
    assert_eq!(tl.frame_at(secs(2)).unwrap().tiles.len(), 1);
    let mut tl = LayoutTimeline::new(ASPECT);
    tl.set(0, b);
    let mut glide = two().0;
    glide.anim = LayoutAnim::glide(1000);
    tl.set(secs(2), glide);
    let mid = tl.frame_at(secs(2) + ms(500)).unwrap();
    let slides = mid.tiles.iter().find(|t| t.source == "slides").unwrap();
    assert!((slides.opacity - 0.5).abs() < 1e-3, "slides fade out");
    assert!(tl
        .frame_at(secs(3))
        .unwrap()
        .tiles
        .iter()
        .all(|t| t.source != "slides"));
    assert!(tl.frame_at(0).is_some());
    assert!(LayoutTimeline::new(ASPECT).frame_at(secs(1)).is_none());
}

#[test]
fn speaking_levels_follow_the_log_and_unchanged_levels_are_not_logged() {
    let (a, _) = two();
    let mut tl = LayoutTimeline::new(ASPECT);
    tl.set(0, a);
    tl.speaking(0, BTreeMap::new());
    tl.speaking(secs(1), BTreeMap::from([("cam1".to_string(), 0.8)]));
    tl.speaking(secs(2), BTreeMap::from([("cam1".to_string(), 0.8)]));
    tl.speaking(secs(3), BTreeMap::from([("cam1".to_string(), 0.0)]));
    assert_eq!(tl.events.len(), 3, "set + two changes");
    assert_eq!(tl.frame_at(ms(500)).unwrap().tiles[0].speaking, 0.0);
    assert_eq!(tl.frame_at(secs(2)).unwrap().tiles[0].speaking, 0.8);
    assert_eq!(tl.frame_at(secs(4)).unwrap().tiles[0].speaking, 0.0);
}

#[test]
fn a_timeline_rebased_to_a_recording_start_reproduces_the_same_frames() {
    let (a, b) = two();
    let mut tl = LayoutTimeline::new(ASPECT);
    tl.set(0, a);
    tl.set(secs(5), b);
    tl.speaking(secs(7), BTreeMap::from([("cam1".to_string(), 1.0)]));
    let start = secs(4);
    let r = tl.rebased(start);
    for t in [0, ms(500), secs(1), ms(1500), secs(2), secs(3), secs(5)] {
        assert_eq!(r.frame_at(t), tl.frame_at(start + t), "at {t}");
    }
    // A layout already mid-glide when recording starts begins settled (it cannot be replayed).
    let mid = tl.rebased(secs(5) + ms(400));
    assert!(
        matches!(mid.events[0], LayoutEvent::Set { at: 0, ref spec } if spec.anim == LayoutAnim::Cut)
    );
}

#[test]
fn zoom_crops_around_the_face_and_stays_inside_the_picture() {
    let (_, b) = two();
    let mut tl = LayoutTimeline::new(ASPECT);
    tl.set(0, b);
    let mut f = tl.frame_at(secs(2)).unwrap();
    let t = f.tiles.iter_mut().find(|t| t.source == "cam1").unwrap();
    t.style.zoom = 2.0;
    t.style.zoom_at = [0.9, 0.5];
    let c = t.crop();
    assert!(
        (c.left - 0.5).abs() < 1e-5 && c.right.abs() < 1e-5,
        "{c:?}: pushed back inside"
    );
    assert!((c.top - 0.25).abs() < 1e-5 && (c.bottom - 0.25).abs() < 1e-5);
    let scene = f.to_scene("layout");
    assert_eq!(scene.layers.len(), 2);
}

#[test]
fn specs_round_trip_through_json() {
    let (_, b) = two();
    let j = serde_json::to_string(&b).unwrap();
    assert_eq!(serde_json::from_str::<LayoutSpec>(&j).unwrap(), b);
    let mut tl = LayoutTimeline::new(ASPECT);
    tl.set(0, b);
    let j = serde_json::to_string(&tl).unwrap();
    assert_eq!(serde_json::from_str::<LayoutTimeline>(&j).unwrap(), tl);
}
