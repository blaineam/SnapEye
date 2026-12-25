//! Live thumbnails for the operator's strip: the right picture of each source and scene, at the
//! asked rate, skipped when the show is behind, working during a recording, and cheap.

mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use studio_core::edit::Origin;
use studio_core::layout::{presets, LayoutUse, TileLayer};
use studio_core::project::Project;
use studio_core::scene::{Layer, Rect, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::compositor::fit;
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

/// The tiles of a scene without a layout.
fn plain(p: &Project) -> impl Fn(&str) -> Vec<TileLayer> + '_ {
    |id| {
        let layers = &p.scene(id).unwrap().layers;
        layers
            .iter()
            .enumerate()
            .map(|(i, l)| TileLayer::plain(l, i as i32))
            .collect()
    }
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
    let made = t.update(0, &frames, &p, &plain(&p), false);
    // Two scenes, two sources, and each source again under `source:<id>`.
    assert_eq!(made.len(), 6);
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
        .filter(|n| {
            !t.update(n * 40_000, &frames, &p, &plain(&p), false)
                .is_empty()
        })
        .count();
    assert!((9..=11).contains(&made), "{made} thumbnails in 2 s");
    // Behind: none made for a while, but not for ever (a machine that is always behind still
    // gets its strip), and one is made as soon as it catches up.
    assert!(
        !t.update(10_000_000, &frames, &p, &plain(&p), true)
            .is_empty(),
        "the first after a quiet spell"
    );
    assert!(
        t.update(10_300_000, &frames, &p, &plain(&p), true)
            .is_empty(),
        "held off while behind"
    );
    assert!(t
        .update(10_900_000, &frames, &p, &plain(&p), true)
        .is_empty());
    assert!(
        !t.update(11_100_000, &frames, &p, &plain(&p), true)
            .is_empty(),
        "but not beyond a second"
    );
    assert!(!t
        .update(11_400_000, &frames, &p, &plain(&p), false)
        .is_empty());
    // Switched off: nothing, and nothing kept.
    t.set_request(None);
    assert!(t
        .update(20_000_000, &frames, &p, &plain(&p), false)
        .is_empty());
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
    t.update(0, &frames, &p, &plain(&p), false);
    let n = 30u64;
    let began = Instant::now();
    for k in 1..=n {
        t.update(k * 40_000, &frames, &p, &plain(&p), false);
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
    assert_eq!(
        out.thumbnails.len(),
        6,
        "two scenes, two sources, and each source as source:<id>"
    );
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

/// Red on the left half, green on the right: shows which part of a picture ended up where.
fn two_tone(w: u32, h: u32, left: [u8; 4], right: [u8; 4]) -> Frame {
    let mut f = solid(w, h, left);
    for y in 0..h as usize {
        for x in w as usize / 2..w as usize {
            let i = (y * w as usize + x) * 4;
            f.rgba[i..i + 4].copy_from_slice(&right);
        }
    }
    f
}

#[test]
fn a_two_up_made_with_a_layout_shows_both_tiles_in_its_thumbnail() {
    // The sample studio's shape: the scene keeps one plain layer and its layout places two.
    let mut p = project(1920, 1080, 2);
    let layout = presets::side_by_side();
    p.scene_layouts.insert(
        "sc0".into(),
        LayoutUse {
            layout: layout.id.clone(),
            slots: [("content", "s0"), ("cam1", "s1")]
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .into(),
        },
    );
    p.layouts = presets::all();
    let studio = Studio::new(p);
    let p = studio.project();
    let mut frames = BTreeMap::new();
    frames.insert("s0".to_string(), solid(1920, 1080, RED));
    frames.insert("s1".to_string(), solid(1920, 1080, BLUE));
    let mut t = Thumbnails::default();
    t.set_request(Some(ThumbRequest {
        sources: vec!["s0".into()],
        scenes: vec!["sc0".into()],
        max_w: 160,
        fps: 10,
    }));
    t.update(0, &frames, p, &|id| studio.scene_tiles(id, 0), false);
    let (scene, alone) = (t.get("sc0").unwrap(), t.get("s0").unwrap());
    assert_ne!(scene.rgba, alone.rgba);
    assert_eq!(px(scene, 40, 45), [255, 0, 0], "the first tile");
    assert_eq!(px(scene, 120, 45), [0, 0, 255], "the second tile");
}

#[test]
fn a_narrow_tile_shows_the_middle_of_a_wide_picture_not_a_squeezed_one() {
    let mut p = project(1920, 1080, 1);
    p.scenes[0].layers[0].transform.rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 0.25,
        h: 1.0,
    };
    // A red band down the left eighth of the picture: trimmed away by a centred cover crop,
    // visible if the whole picture were squeezed into the tile.
    let mut f = solid(1920, 1080, BLUE);
    for y in 0..1080usize {
        for x in 0..240usize {
            f.rgba[(y * 1920 + x) * 4..][..4].copy_from_slice(&RED);
        }
    }
    let mut frames = BTreeMap::new();
    frames.insert("s0".to_string(), f);
    let mut t = Thumbnails::default();
    t.set_request(Some(ThumbRequest {
        sources: vec![],
        scenes: vec!["sc0".into()],
        max_w: 160,
        fps: 10,
    }));
    t.update(0, &frames, &p, &plain(&p), false);
    assert_eq!(px(t.get("sc0").unwrap(), 1, 45), [0, 0, 255]);

    // A screen is never trimmed: all of it sits in the middle of the tile, black around.
    p.sources[0].kind = SourceKind::Screen { display: 0 };
    frames.insert("s0".to_string(), two_tone(1920, 1080, RED, BLUE));
    t.update(1_000_000, &frames, &p, &plain(&p), false);
    let s = t.get("sc0").unwrap();
    assert_eq!(px(s, 20, 5), [0, 0, 0], "above the letterboxed screen");
    assert_eq!(px(s, 5, 45), [255, 0, 0], "its left edge is kept");
    assert_eq!(px(s, 35, 45), [0, 0, 255], "and its right edge");
}

#[test]
fn fit_trims_to_cover_and_shrinks_to_show_whole() {
    // 16:9 into a half-width tile: the sides go, equally.
    let (crop, size) = fit([0.0; 4], (1920, 1080), [960.0, 1080.0], false);
    assert_eq!((crop, size), ([0.25, 0.0, 0.25, 0.0], [960.0, 1080.0]));
    // A tall phone picture into a wide frame: top and bottom go.
    let (crop, _) = fit([0.0; 4], (1080, 1920), [1920.0, 1080.0], false);
    // The trim keeps the upper part, where faces are: a quarter of it from the top, the rest below.
    assert!(crop[0] == 0.0 && crop[2] == 0.0);
    assert!(
        (crop[1] - 0.1709).abs() < 0.001 && (crop[3] - 0.5127).abs() < 0.001,
        "{crop:?}"
    );
    // Evenly, when asked.
    let (even, _) = studio_video::compositor::fit_anchored(
        [0.0; 4],
        (1080, 1920),
        [1920.0, 1080.0],
        false,
        0.5,
    );
    assert!((even[1] - 0.3418).abs() < 0.001 && even[1] == even[3]);
    // A portrait phone camera in the default corner picture (30% x 30% of a 16:9 canvas is 16:9):
    // the whole width, headroom kept, never a strip.
    let r = studio_core::scene::Rect::pip(
        studio_core::scene::Corner::BottomRight,
        0.3,
        16.0 / 9.0,
        0.02,
    );
    let dst = [r.w * 1920.0, r.h * 1080.0];
    assert!((dst[0] / dst[1] - 16.0 / 9.0).abs() < 0.01, "{dst:?}");
    let (crop, _) = fit([0.0; 4], (1080, 1920), dst, false);
    assert!(
        crop[1] < crop[3] && (1.0 - crop[1] - crop[3]) > 0.3,
        "{crop:?}"
    );
    // The same shape is left exactly alone.
    assert_eq!(
        fit([0.0; 4], (640, 360), [1920.0, 1080.0], false).0,
        [0.0; 4]
    );
    // Whole: the rectangle gives way instead.
    let (crop, size) = fit([0.0; 4], (1920, 1080), [960.0, 1080.0], true);
    assert_eq!((crop, size), ([0.0; 4], [960.0, 540.0]));
}

#[test]
fn a_source_keeps_its_own_picture_under_source_key_when_a_scene_has_its_id() {
    // `source_add {scene: true}` makes a scene with the same id as its source. The scene's picture is the bare id; the
    // source's raw picture is also kept under `source:<id>`, so the two are different pictures.
    let mut p = project(64, 36, 1);
    let mut half = Layer::full("s0");
    half.transform.rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 0.5,
        h: 1.0,
    };
    p.scenes.push(Scene {
        id: "s0".into(),
        name: "s0".into(),
        layers: vec![half],
    });
    let mut t = Thumbnails::default();
    t.set_request(Some(ThumbRequest {
        sources: vec!["s0".into()],
        scenes: vec!["s0".into()],
        max_w: 32,
        fps: 5,
    }));
    let mut sources = BTreeMap::new();
    sources.insert("s0".to_string(), solid(64, 36, RED));
    let made = t.update(0, &sources, &p, &plain(&p), false);
    assert!(made.contains(&"source:s0".to_string()), "made: {made:?}");
    let raw = t.get("source:s0").expect("the raw source picture");
    let scene = t.get("s0").expect("the scene picture");
    assert_eq!(px(raw, raw.width - 2, raw.height / 2), [255, 0, 0]);
    assert_eq!(
        px(scene, scene.width - 2, scene.height / 2),
        [0, 0, 0],
        "the scene shows the source on its left half only"
    );
}

#[test]
fn a_scene_thumbnail_shows_a_source_turned_mirrored_and_cropped_as_it_is_set() {
    // A source whose left half is red and right half blue, in a full-canvas scene.
    let mut p = project(64, 36, 1);
    let mut src = solid(64, 36, BLUE);
    for y in 0..36 {
        for x in 0..32 {
            let i = ((y * 64 + x) * 4) as usize;
            src.rgba[i..i + 4].copy_from_slice(&RED);
        }
    }
    let mut sources = BTreeMap::new();
    sources.insert("s0".to_string(), src);
    let req = ThumbRequest {
        sources: vec![],
        scenes: vec!["sc0".into()],
        max_w: 64,
        fps: 5,
    };
    let shot = |p: &Project| {
        let mut t = Thumbnails::default();
        t.set_request(Some(req.clone()));
        t.update(0, &sources, p, &plain(p), false);
        t.get("sc0").unwrap().clone()
    };
    let f = shot(&p);
    assert_eq!(px(&f, 4, 18), [255, 0, 0], "as it comes: red on the left");

    // Turned right: the picture's left (red) is now on top.
    p.orientations.insert(
        "s0".into(),
        studio_core::scene::Orientation {
            turn_deg: 90.0,
            ..Default::default()
        },
    );
    let f = shot(&p);
    assert_eq!(px(&f, 32, 2), [255, 0, 0], "turned 90: red on top");
    assert_eq!(px(&f, 32, 33), [0, 0, 255], "turned 90: blue below");

    // Mirrored, not turned: red on the right.
    p.orientations.insert(
        "s0".into(),
        studio_core::scene::Orientation {
            mirror: true,
            ..Default::default()
        },
    );
    let f = shot(&p);
    assert_eq!(px(&f, 60, 18), [255, 0, 0], "mirrored: red on the right");

    // The right half cropped away: only red is left, filling the tile.
    p.orientations.insert(
        "s0".into(),
        studio_core::scene::Orientation {
            crop: studio_core::scene::Crop {
                right: 0.5,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let f = shot(&p);
    assert_eq!(px(&f, 32, 18), [255, 0, 0], "cropped: red fills the middle");
}
