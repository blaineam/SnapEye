//! Live thumbnails for the operator's strip: the right picture of each source and scene, at the
//! asked rate, skipped when the show is behind, working during a recording, and cheap.

mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Rect, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore};
use studio_video::sources::ColorSource;
use studio_video::thumbs::{shrink, ThumbRequest, Thumbnails};
use studio_video::{gpu_for_tests, Frame};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn project(w: u32, h: u32, n: usize) -> Project {
    let mut p = Project::new("t");
    p.canvas.width = w;
    p.canvas.height = h;
    p.fps = Fps::F25;
    for i in 0..n {
        let id = format!("s{i}");
        p.sources.push(Source {
            id: id.clone(),
            name: id.clone(),
            kind: SourceKind::Camera { device: id.clone() },
        });
        p.scenes.push(Scene {
            id: format!("sc{i}"),
            name: format!("sc{i}"),
            layers: vec![Layer::full(&id)],
        });
    }
    p
}

fn solid(w: u32, h: u32, c: [u8; 4]) -> Frame {
    Frame::new(w, h, c.repeat((w * h) as usize), 0)
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

#[test]
fn shrink_keeps_the_picture_and_scenes_place_their_layers() {
    let mut p = project(1920, 1080, 2);
    // A scene with the two sources side by side.
    let mut left = Layer::full("s0");
    left.transform.rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 0.5,
        h: 1.0,
    };
    let mut right = Layer::full("s1");
    right.transform.rect = Rect {
        x: 0.5,
        y: 0.0,
        w: 0.5,
        h: 1.0,
    };
    p.scenes.push(Scene {
        id: "both".into(),
        name: "both".into(),
        layers: vec![left, right],
    });
    let mut frames = BTreeMap::new();
    frames.insert("s0".to_string(), solid(1920, 1080, RED));
    frames.insert("s1".to_string(), solid(1920, 1080, BLUE));
    let mut t = Thumbnails::default();
    t.set_request(Some(ThumbRequest {
        sources: vec!["s0".into(), "s1".into()],
        scenes: vec!["both".into(), "sc0".into()],
        max_w: 160,
        fps: 10,
    }));
    let made = t.update(0, &frames, &p, false);
    assert_eq!(made.len(), 4);
    let s0 = t.get("s0").unwrap();
    assert_eq!((s0.width, s0.height), (160, 90));
    assert_eq!(px(s0, 80, 45), [255, 0, 0]);
    let both = t.get("both").unwrap();
    assert_eq!((both.width, both.height), (160, 90));
    assert_eq!(
        px(both, 20, 45),
        [255, 0, 0],
        "left half is the first camera"
    );
    assert_eq!(px(both, 140, 45), [0, 0, 255], "right half is the second");
    assert_eq!(px(t.get("sc0").unwrap(), 80, 45), [255, 0, 0]);
    // A smooth gradient survives the shrink (the mean of what it covers, not one stray pixel).
    let mut g = solid(1920, 1080, [0, 0, 0, 255]);
    for y in 0..1080usize {
        for x in 0..1920usize {
            g.rgba[(y * 1920 + x) * 4] = (x * 255 / 1919) as u8;
        }
    }
    let small = shrink(&g, 160, 90);
    assert!((i32::from(px(&small, 80, 45)[0]) - 127).abs() <= 3);
}

#[test]
fn thumbnails_come_at_the_asked_rate_and_not_while_behind() {
    let p = project(640, 360, 1);
    let mut frames = BTreeMap::new();
    frames.insert("s0".to_string(), solid(640, 360, RED));
    let mut t = Thumbnails::default();
    t.set_request(Some(ThumbRequest {
        sources: vec!["s0".into()],
        scenes: vec![],
        max_w: 80,
        fps: 5,
    }));
    // A tick every 40 ms for 2 s: 5 a second is 10 thumbnails.
    let made = (0..50u64)
        .filter(|n| !t.update(n * 40_000, &frames, &p, false).is_empty())
        .count();
    assert!((9..=11).contains(&made), "{made} thumbnails in 2 s");
    // Behind: none made for a while, but not for ever (a machine that is always behind still
    // gets its strip), and one is made as soon as it catches up.
    assert!(
        !t.update(10_000_000, &frames, &p, true).is_empty(),
        "the first after a quiet spell"
    );
    assert!(
        t.update(10_300_000, &frames, &p, true).is_empty(),
        "held off while behind"
    );
    assert!(t.update(10_900_000, &frames, &p, true).is_empty());
    assert!(
        !t.update(11_100_000, &frames, &p, true).is_empty(),
        "but not beyond a second"
    );
    assert!(!t.update(11_400_000, &frames, &p, false).is_empty());
    // Switched off: nothing, and nothing kept.
    t.set_request(None);
    assert!(t.update(20_000_000, &frames, &p, false).is_empty());
    assert!(t.get("s0").is_none());
}

#[test]
fn six_sources_cost_little_per_tick_at_1080p() {
    let p = project(1920, 1080, 6);
    let mut frames = BTreeMap::new();
    let mut ids = Vec::new();
    for i in 0..6 {
        let id = format!("s{i}");
        frames.insert(id.clone(), solid(1920, 1080, [i as u8 * 40, 80, 120, 255]));
        ids.push(id);
    }
    let mut t = Thumbnails::default();
    t.set_request(Some(ThumbRequest {
        sources: ids,
        scenes: (0..6).map(|i| format!("sc{i}")).collect(),
        max_w: 160,
        fps: 30,
    }));
    t.update(0, &frames, &p, false);
    let n = 30u64;
    let began = Instant::now();
    for k in 1..=n {
        t.update(k * 40_000, &frames, &p, false);
    }
    let each = began.elapsed() / n as u32;
    eprintln!("thumbnails of 6 sources and 6 scenes at 1080p: {each:?} per tick");
    // (An unoptimised build is several times slower than the shipped one.)
    let bound = if cfg!(debug_assertions) { 40 } else { 3 };
    assert!(
        each.as_millis() < bound,
        "{each:?} per tick (bound {bound} ms)"
    );
}

#[test]
fn the_engine_makes_them_on_its_tick_during_a_recording_and_skips_them_when_behind() {
    if common::inconclusive_for_load("engine thumbnails") {
        return;
    }
    let Some(gpu) = gpu_for_tests() else { return };
    let mut e = Engine::new(
        Studio::new(project(320, 180, 2)),
        Program::new(gpu, 320, 180),
    );
    e.add_source("s0", Box::new(ColorSource::new(320, 180, RED)));
    e.add_source("s1", Box::new(ColorSource::new(320, 180, BLUE)));
    e.studio.switch(0, "sc0", None, Origin::Manual).unwrap();
    e.set_thumbnails(Some(ThumbRequest {
        sources: vec!["s0".into(), "s1".into()],
        scenes: vec!["sc0".into(), "sc1".into()],
        max_w: 64,
        fps: 25,
    }));
    let out = e.tick(0).unwrap();
    assert_eq!(out.thumbnails.len(), 4);
    assert_eq!(px(&out.thumbnails["s1"], 32, 18), [0, 0, 255]);
    assert_eq!(px(e.thumbnail("sc0").unwrap(), 32, 18), [255, 0, 0]);
    // During a recording they keep coming.
    let dir = tempfile::tempdir().unwrap();
    let prepared = e
        .prepare_recording(
            dir.path(),
            Box::new(MemoryFactory(MemoryStore::default())),
            None,
        )
        .unwrap();
    e.begin_recording(prepared, 40_000).unwrap();
    let mut made = 0;
    for n in 2..12u64 {
        if !e.tick(n * 40_000).unwrap().thumbnails.is_empty() {
            made += 1;
        }
    }
    assert!(
        made >= 8,
        "{made} of 10 ticks made thumbnails while recording"
    );
    let _ = e.stop_recording(500_000);
    // A render that takes far longer than a frame: the next tick skips the thumbnails.
    e.set_render_delay_for_tests(Some(Duration::from_millis(120)));
    e.tick(600_000).unwrap();
    let skipped = e.tick(640_000).unwrap();
    assert!(
        skipped.thumbnails.is_empty(),
        "behind: no thumbnails this tick"
    );
    e.set_render_delay_for_tests(None);
    e.tick(700_000).unwrap(); // catches up
    assert!(!e.tick(740_000).unwrap().thumbnails.is_empty());
}
