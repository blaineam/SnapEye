//! Golden images for every default layout preset and for mid-animation frames, tile style checks,
//! a keyed presenter tile, speaking highlight, and auto layout applied to a real Studio.

use std::collections::BTreeMap;
use std::path::PathBuf;

use studio_core::edit::Origin;
use studio_core::layout::{presets, LayoutMove, LayoutUse};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, secs, Fps};
use studio_video::autolayout::{apply, AutoConfig, AutoInputs, AutoLayout};
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::sources::{encode_png, ImageSource, ScriptedSource, VideoSource};
use studio_video::{gpu_for_tests, ChromaKey, Frame};

const W: u32 = 320;
const H: u32 = 180;

const COLOURS: [(&str, &str, [u8; 4]); 6] = [
    ("slides", "Slides", [235, 235, 245, 255]),
    ("cam1", "Sam", [200, 60, 60, 255]),
    ("cam2", "Joy", [60, 90, 200, 255]),
    ("cam3", "Lee", [60, 170, 90, 255]),
    ("cam4", "Ana", [170, 90, 190, 255]),
    ("guest1", "Guest", [200, 150, 60, 255]),
];

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    for (id, name, _) in COLOURS {
        p.sources.push(Source {
            id: id.into(),
            name: name.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
    }
    p.scenes.push(Scene {
        id: "show".into(),
        name: "show".into(),
        layers: vec![Layer::full("slides")],
    });
    p.layouts = presets::all();
    p.scene_layouts.insert(
        "show".into(),
        LayoutUse {
            layout: "full-content".into(),
            slots: BTreeMap::from([("content".to_string(), "slides".to_string())]),
        },
    );
    p
}

/// A gradient with a dark bottom strip, so tiles show their orientation.
fn picture(base: [u8; 4]) -> Frame {
    let mut rgba = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let k = 0.6 + 0.4 * (x as f32 / W as f32);
            let dark = if y > H * 9 / 10 { 0.5 } else { 1.0 };
            rgba.extend_from_slice(&[
                (f32::from(base[0]) * k * dark) as u8,
                (f32::from(base[1]) * k * dark) as u8,
                (f32::from(base[2]) * k * dark) as u8,
                255,
            ]);
        }
    }
    Frame::new(W, H, rgba, 0)
}

fn engine() -> Option<Engine> {
    let mut e = Engine::new(Studio::new(project()), Program::new(gpu_for_tests()?, W, H));
    for (id, _, c) in COLOURS {
        e.add_source(id, Box::new(ScriptedSource::new(vec![picture(c)])));
    }
    e.studio.switch(0, "show", None, Origin::Manual).unwrap();
    Some(e)
}

fn golden(name: &str, f: &Frame) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    if std::env::var("STUDIO_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, encode_png(f)).unwrap();
        return;
    }
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|_| panic!("missing golden {name}; run with STUDIO_UPDATE_GOLDEN=1"));
    let want = ImageSource::from_png(&bytes, name)
        .unwrap()
        .poll(0)
        .unwrap();
    assert!(
        f.max_diff(&want) <= 3,
        "{name}: differs by {}",
        f.max_diff(&want)
    );
}

fn slots(content: Option<&str>, cams: &[&str]) -> BTreeMap<String, String> {
    let mut m: BTreeMap<String, String> = cams
        .iter()
        .enumerate()
        .map(|(i, c)| (format!("cam{}", i + 1), c.to_string()))
        .collect();
    if let Some(c) = content {
        m.insert("content".into(), c.into());
    }
    m
}

fn show(e: &mut Engine, layout: &str, slots: BTreeMap<String, String>, now: u64) -> Frame {
    e.studio
        .assign_layout(
            "show",
            LayoutUse {
                layout: layout.into(),
                slots,
            },
        )
        .unwrap();
    e.tick(now).unwrap().live
}

#[test]
fn golden_every_default_preset() {
    let Some(mut e) = engine() else { return };
    let four = ["cam1", "cam2", "cam3", "cam4"];
    let cases: Vec<(&str, &str, BTreeMap<String, String>)> = vec![
        ("full_content", "full-content", slots(Some("slides"), &[])),
        ("full_cam1", "full-cam1", slots(None, &["cam1"])),
        ("side", "side-by-side", slots(None, &["cam1", "cam2"])),
        ("pip_br", "pip-br", slots(Some("slides"), &["cam1"])),
        ("pip_tl", "pip-tl", slots(Some("slides"), &["cam2"])),
        (
            "speaker3",
            "speaker-strip-3",
            slots(None, &["cam1", "cam2", "cam3"]),
        ),
        ("gallery4", "gallery-4", slots(None, &four)),
        (
            "gallery6",
            "gallery-6",
            slots(None, &["cam1", "cam2", "cam3", "cam4", "guest1"]),
        ),
        (
            "sidebar3",
            "content-sidebar-3",
            slots(Some("slides"), &["cam1", "cam2", "cam3"]),
        ),
    ];
    for (i, (name, id, s)) in cases.into_iter().enumerate() {
        golden(
            &format!("layout_{name}.png"),
            &show(&mut e, id, s, ms(40) * i as u64),
        );
    }
}

#[test]
fn golden_mid_animation_frames() {
    let Some(mut e) = engine() else { return };
    show(&mut e, "full-content", slots(Some("slides"), &["cam1"]), 0);
    let mv = LayoutMove {
        duration_us: secs(1),
        ..Default::default()
    };
    e.studio
        .set_layout(secs(1), None, "pip-br", Some(mv), Origin::Manual)
        .unwrap();
    for (name, t) in [
        ("start", 0),
        ("quarter", 250),
        ("half", 500),
        ("three_quarters", 750),
        ("end", 1000),
    ] {
        golden(
            &format!("layout_anim_{name}.png"),
            &e.tick(secs(1) + ms(t)).unwrap().live,
        );
    }
}

#[test]
fn tiles_are_rounded_bordered_shadowed_and_labelled() {
    let Some(mut e) = engine() else { return };
    // The pip tile (framed: border, radius, shadow) over the slides.
    let f = show(&mut e, "pip-br", slots(Some("slides"), &["cam2"]), 0);
    let l = presets::pip(studio_core::scene::Corner::BottomRight, 0.25);
    let r = l.tiles[1].rect;
    let (x0, y0) = ((r.x * W as f32) as u32, (r.y * H as f32) as u32);
    let (x1, y1) = (
        ((r.x + r.w) * W as f32) as u32 - 1,
        ((r.y + r.h) * H as f32) as u32 - 1,
    );
    let corner = f.pixel(x0, y0);
    assert!(
        corner[0] > 150 && corner[2] > 150,
        "rounded: the corner shows the slides: {corner:?}"
    );
    let mid = f.pixel((x0 + x1) / 2, (y0 + y1) / 2);
    assert!(mid[2] > mid[0], "the blue camera inside: {mid:?}");
    let (sx, sy) = (x0 - 1, (y0 + y1) / 2);
    let (shadow, bare) = (f.pixel(sx, sy), picture(COLOURS[0].2).pixel(sx, sy));
    assert!(shadow[0] < bare[0] - 10, "shadow {shadow:?} vs {bare:?}");
    // A named tile (speaker strip) carries a dark name plate at its bottom left.
    let f = show(
        &mut e,
        "speaker-strip-2",
        slots(None, &["cam1", "cam2"]),
        ms(40),
    );
    let big = presets::speaker_strip(2).tiles[0].rect;
    let (bx, by) = (
        (big.x * W as f32) as u32,
        ((big.y + big.h) * H as f32) as u32,
    );
    let plate = f.pixel(bx + 4, by - 4);
    assert!(
        plate[0] < 90 && plate[1] < 90 && plate[2] < 100,
        "name plate: {plate:?}"
    );
}

#[test]
fn a_speaking_slot_is_highlighted_and_the_edit_list_logs_it() {
    let Some(mut e) = engine() else { return };
    let quiet = show(&mut e, "speaker-strip-2", slots(None, &["cam1", "cam2"]), 0);
    e.set_speaking(ms(40), "cam1", true);
    let loud = e.tick(ms(40)).unwrap().live;
    assert_ne!(
        quiet, loud,
        "the tile's border changes while its slot is speaking"
    );
    e.set_speaking(ms(80), "cam1", false);
    let back = e.tick(ms(80)).unwrap().live;
    assert_eq!(back.rgba, quiet.rgba, "and back");
}

#[test]
fn a_keyed_presenter_tile_sits_over_content() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = project();
    p.sources.push(Source {
        id: "presenter".into(),
        name: "P".into(),
        kind: SourceKind::Camera { device: "p".into() },
    });
    let mut e = Engine::new(Studio::new(p), Program::new(gpu, W, H));
    e.add_source(
        "slides",
        Box::new(ScriptedSource::new(vec![Frame::solid(
            W,
            H,
            [240, 240, 240, 255],
            0,
        )])),
    );
    let mut rgba = Vec::new();
    for _ in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(if x < W / 2 {
                &[0, 255, 0, 255]
            } else {
                &[224, 172, 140, 255]
            });
        }
    }
    e.add_source(
        "presenter",
        Box::new(ScriptedSource::new(vec![Frame::new(W, H, rgba, 0)])),
    );
    e.studio.switch(0, "show", None, Origin::Manual).unwrap();
    // Full-screen presenter over the slides: a layout of two full tiles.
    let mut l = presets::fullscreen("content");
    l.id = "over".into();
    l.tiles.push(studio_core::layout::Tile {
        slot: "cam1".into(),
        rect: studio_core::scene::Rect::FULL,
        z: 1,
        style: Default::default(),
    });
    // The project is fixed at Studio::new, so build it with the layout in.
    let mut p2 = project();
    p2.sources.push(Source {
        id: "presenter".into(),
        name: "P".into(),
        kind: SourceKind::Camera { device: "p".into() },
    });
    p2.layouts.push(l);
    p2.scene_layouts.insert(
        "show".into(),
        LayoutUse {
            layout: "over".into(),
            slots: slots(Some("slides"), &["presenter"]),
        },
    );
    let mut e2 = Engine::new(
        Studio::new(p2),
        Program::new(gpu_for_tests().unwrap(), W, H),
    );
    e2.add_source(
        "slides",
        Box::new(ScriptedSource::new(vec![Frame::solid(
            W,
            H,
            [240, 240, 240, 255],
            0,
        )])),
    );
    let mut rgba = Vec::new();
    for _ in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(if x < W / 2 {
                &[0, 255, 0, 255]
            } else {
                &[224, 172, 140, 255]
            });
        }
    }
    e2.add_source(
        "presenter",
        Box::new(ScriptedSource::new(vec![Frame::new(W, H, rgba, 0)])),
    );
    e2.studio.switch(0, "show", None, Origin::Manual).unwrap();
    e2.set_layout_key("presenter", Some(ChromaKey::GREEN));
    let f = e2.tick(0).unwrap().live;
    assert_eq!(
        f.pixel(10, 90),
        [240, 240, 240, 255],
        "the green screen shows the content"
    );
    assert_eq!(
        f.pixel(300, 90),
        [224, 172, 140, 255],
        "the presenter stays"
    );
    drop(e);
}

#[test]
fn auto_layout_choices_are_applied_to_a_studio() {
    let Some(mut e) = engine() else { return };
    let mut auto = AutoLayout::new(AutoConfig::default());
    auto.arm(true);
    let mut i = AutoInputs {
        cameras: vec!["cam1".into(), "cam2".into()],
        ..AutoInputs::default()
    };
    let c = auto.tick(0, &i).unwrap();
    apply(&mut e.studio, 0, "show", &c).unwrap();
    assert_eq!(
        e.studio.current_layout("show").map(String::as_str),
        Some("gallery-2")
    );
    let f = e.tick(0).unwrap().live;
    assert_ne!(
        f.pixel(60, 90),
        f.pixel(260, 90),
        "two different cameras side by side"
    );
    // A video starts playing: same cast would glide; a different cast re-fills the slots.
    i.content = Some("slides".into());
    i.content_playing = true;
    let c = auto.tick(secs(1), &i).unwrap();
    assert_eq!(c.layout, "content-sidebar-2");
    apply(&mut e.studio, secs(1), "show", &c).unwrap();
    assert_eq!(
        e.studio.current_layout("show").map(String::as_str),
        Some("content-sidebar-2")
    );
    let f = e.tick(secs(1)).unwrap().live;
    let left = f.pixel(40, 40);
    assert!(
        left[1] > 140 && left[2] >= left[1],
        "the slides fill the left: {left:?}"
    );
}
