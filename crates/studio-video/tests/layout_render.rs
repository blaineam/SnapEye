//! Layouts drawn by the compositor: golden images for every preset and for mid-animation frames,
//! tile styling, a keyed presenter over content, and live equals re-render.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use studio_core::edit::{EditList, Origin};
use studio_core::project::Project;
use studio_core::scene::{Corner, Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, secs, Fps};
use studio_video::engine::Engine;
use studio_video::layout::*;
use studio_video::program::Program;
use studio_video::record::{Manifest, MemoryFactory, MemoryStore, SinkFactory, EDIT_LIST_NAME};
use studio_video::rerender::{self, IsoReader, MemoryIso};
use studio_video::sources::{encode_png, ColorSource, ImageSource, ScriptedSource, VideoSource};
use studio_video::{gpu_for_tests, ChromaKey, Frame};

const W: u32 = 320;
const H: u32 = 180;
const ASPECT: f32 = 16.0 / 9.0;

const COLOURS: [(&str, [u8; 4]); 6] = [
    ("slides", [235, 235, 245, 255]),
    ("cam1", [200, 60, 60, 255]),
    ("cam2", [60, 90, 200, 255]),
    ("cam3", [60, 170, 90, 255]),
    ("cam4", [170, 90, 190, 255]),
    ("guest1", [200, 150, 60, 255]),
];

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    for (id, _) in COLOURS {
        p.sources.push(Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
    }
    p.scenes.push(Scene {
        id: "wide".into(),
        name: "wide".into(),
        layers: vec![Layer::full("cam1")],
    });
    p
}

/// A horizontal gradient with a dark bottom strip, so tiles show their orientation.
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
    for (id, c) in COLOURS {
        e.add_source(id, Box::new(ScriptedSource::new(vec![picture(c)])));
    }
    e.studio.switch(0, "wide", None, Origin::Manual).unwrap();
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

fn spec(name: &str, preset: Preset, cams: &[&str], content: Option<&str>) -> LayoutSpec {
    let layout = preset.layout(name, ASPECT);
    let mut s = LayoutSpec::new(name, preset, &[], LayoutAnim::Cut);
    s.assign = auto_assign(&layout, content, cams, &[]);
    for (id, _) in COLOURS {
        s.names.insert(id.into(), id.to_uppercase());
    }
    s
}

fn shot(e: &mut Engine, now: u64) -> Frame {
    e.tick(now).unwrap().live
}

#[test]
fn golden_every_preset() {
    let Some(mut e) = engine() else { return };
    let cases: Vec<(&str, LayoutSpec)> = vec![
        (
            "full",
            spec(
                "full",
                Preset::Full {
                    slot: "content".into(),
                },
                &[],
                Some("slides"),
            ),
        ),
        (
            "pip1",
            spec(
                "pip1",
                Preset::Pip {
                    corner: Corner::BottomRight,
                    fraction: 0.22,
                    cams: 1,
                },
                &["cam1"],
                Some("slides"),
            ),
        ),
        (
            "pip3_left",
            spec(
                "pip3",
                Preset::Pip {
                    corner: Corner::TopLeft,
                    fraction: 0.18,
                    cams: 3,
                },
                &["cam1", "cam2", "cam3"],
                Some("slides"),
            ),
        ),
        (
            "side",
            spec("side", Preset::SideBySide, &["cam1", "cam2"], None),
        ),
        (
            "speaker",
            spec(
                "speaker",
                Preset::SpeakerStrip { strip: 3 },
                &["cam1", "cam2", "cam3", "cam4"],
                None,
            ),
        ),
        (
            "grid4",
            spec(
                "grid4",
                Preset::Grid { n: 4 },
                &["cam1", "cam2", "cam3", "cam4"],
                None,
            ),
        ),
        (
            "grid5",
            spec(
                "grid5",
                Preset::Grid { n: 5 },
                &["cam1", "cam2", "cam3", "cam4", "guest1"],
                None,
            ),
        ),
        (
            "sidebar",
            spec(
                "sidebar",
                Preset::ContentSidebar { n: 3 },
                &["cam1", "cam2", "cam3"],
                Some("slides"),
            ),
        ),
    ];
    for (i, (name, s)) in cases.into_iter().enumerate() {
        assert!(s.problems(ASPECT).is_empty());
        let now = Fps::F25.time_of(i as u64);
        e.set_layout(now, s);
        golden(&format!("layout_{name}.png"), &shot(&mut e, now));
    }
}

#[test]
fn golden_mid_animation_frames() {
    let Some(mut e) = engine() else { return };
    let from = spec(
        "full",
        Preset::Full {
            slot: "content".into(),
        },
        &[],
        Some("cam1"),
    );
    let mut to = spec(
        "pip",
        Preset::Pip {
            corner: Corner::BottomRight,
            fraction: 0.25,
            cams: 1,
        },
        &["cam1"],
        Some("slides"),
    );
    to.anim = LayoutAnim::glide(1000);
    e.set_layout(0, from);
    shot(&mut e, 0);
    e.set_layout(secs(1), to);
    for (name, t) in [
        ("start", 0),
        ("quarter", 250),
        ("half", 500),
        ("three_quarters", 750),
        ("end", 1000),
    ] {
        golden(
            &format!("layout_anim_{name}.png"),
            &shot(&mut e, secs(1) + ms(t)),
        );
    }
}

#[test]
fn tiles_are_rounded_bordered_shadowed_and_labelled() {
    let Some(mut e) = engine() else { return };
    let mut s = spec(
        "pip",
        Preset::Pip {
            corner: Corner::BottomRight,
            fraction: 0.3,
            cams: 1,
        },
        &["cam2"],
        Some("slides"),
    );
    let _ = &mut s;
    e.set_layout(0, s);
    let f = shot(&mut e, 0);
    let layout = Preset::Pip {
        corner: Corner::BottomRight,
        fraction: 0.3,
        cams: 1,
    }
    .layout("p", ASPECT);
    let r = layout.slots[1].rect;
    let (x0, y0) = ((r.x * W as f32) as u32, (r.y * H as f32) as u32);
    let (x1, y1) = (
        ((r.x + r.w) * W as f32) as u32 - 1,
        ((r.y + r.h) * H as f32) as u32 - 1,
    );
    // The very corner is rounded away: it shows what is behind (the slides, maybe shadowed).
    let corner = f.pixel(x0, y0);
    assert!(
        corner[2] > 150 && corner[0] > 150,
        "corner shows the slides behind: {corner:?}"
    );
    // The edge midpoint is the white border; just inside it is the camera.
    let edge = f.pixel((x0 + x1) / 2, y0);
    assert!(
        edge[0] > 200 && edge[1] > 200 && edge[2] > 200,
        "border at the edge: {edge:?}"
    );
    let inside = f.pixel((x0 + x1) / 2, y0 + 6);
    assert!(inside[2] > inside[0], "the blue camera inside: {inside:?}");
    // The shadow darkens the slides just outside the tile (towards the canvas centre).
    let (sx, sy) = (x0 - 1, (y0 + y1) / 2);
    let (shadow, bare) = (f.pixel(sx, sy), picture(COLOURS[0].1).pixel(sx, sy));
    assert!(shadow[0] < bare[0] - 15, "shadow {shadow:?} vs {bare:?}");
    // The name plate is a dark bar inside the tile's bottom left.
    let plate = f.pixel(x0 + 3, y1 - 3);
    assert!(
        plate[0] < 80 && plate[1] < 80 && plate[2] < 130,
        "dark plate: {plate:?}"
    );
}

#[test]
fn a_speaking_tile_gets_the_highlight_colour() {
    let Some(mut e) = engine() else { return };
    let mut layout = Preset::SideBySide.layout("s", ASPECT);
    for s in &mut layout.slots {
        s.style.border = 0.03; // a thick border so the probe is well inside it
    }
    let s = LayoutSpec::new(
        "side",
        Preset::Custom {
            layout: layout.clone(),
        },
        &[("left", "cam1"), ("right", "cam2")],
        LayoutAnim::Cut,
    );
    e.set_layout(0, s);
    let r = layout.slots[0].rect;
    let probe = |f: &Frame| {
        f.pixel(
            ((r.x + r.w / 2.0) * W as f32) as u32,
            (r.y * H as f32) as u32 + 2,
        )
    };
    let quiet = probe(&shot(&mut e, 0));
    e.set_speaking(ms(40), BTreeMap::from([("cam1".to_string(), 1.0)]));
    let loud = probe(&shot(&mut e, ms(40)));
    assert!(quiet[0] > 200 && quiet[1] > 200, "white border: {quiet:?}");
    assert!(
        loud[1] > loud[0] && loud[1] > loud[2],
        "green highlight: {loud:?}"
    );
    e.set_speaking(ms(80), BTreeMap::new());
    assert_eq!(probe(&shot(&mut e, ms(80))), quiet, "and back");
}

#[test]
fn mirror_and_zoom_apply_to_a_tile() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.sources.push(Source {
        id: "a".into(),
        name: "a".into(),
        kind: SourceKind::Camera { device: "a".into() },
    });
    let mut e = Engine::new(Studio::new(p), Program::new(gpu, W, H));
    // Left red, right blue.
    let mut rgba = Vec::new();
    for _ in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(if x < W / 2 {
                &[255, 0, 0, 255]
            } else {
                &[0, 0, 255, 255]
            });
        }
    }
    e.add_source(
        "a",
        Box::new(ScriptedSource::new(vec![Frame::new(W, H, rgba, 0)])),
    );
    let mut layout = Preset::Full {
        slot: "content".into(),
    }
    .layout("f", ASPECT);
    layout.slots[0].style.mirror = true;
    let mut s = LayoutSpec::new(
        "custom",
        Preset::Custom {
            layout: layout.clone(),
        },
        &[("content", "a")],
        LayoutAnim::Cut,
    );
    e.set_layout(0, s.clone());
    let f = shot(&mut e, 0);
    assert_eq!(f.pixel(10, 90)[2], 255, "mirrored: blue on the left");
    layout.slots[0].style.mirror = false;
    layout.slots[0].style.zoom = 4.0;
    layout.slots[0].style.zoom_at = [0.9, 0.5];
    s.preset = Preset::Custom { layout };
    e.set_layout(ms(40), s);
    let f = shot(&mut e, ms(40));
    assert_eq!(
        f.pixel(10, 90),
        [0, 0, 255, 255],
        "zoomed into the blue half"
    );
    assert_eq!(f.pixel(310, 90), [0, 0, 255, 255]);
}

#[test]
fn a_keyed_presenter_sits_over_content_while_cameras_stay_in_the_gallery() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = project();
    p.sources.push(Source {
        id: "presenter".into(),
        name: "p".into(),
        kind: SourceKind::Camera { device: "p".into() },
    });
    let mut e = Engine::new(Studio::new(p), Program::new(gpu, W, H));
    e.add_source(
        "slides",
        Box::new(ColorSource::new(W, H, [240, 240, 240, 255])),
    );
    // The presenter is a person (skin) in front of a green screen.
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
    let mut layout = Preset::Full {
        slot: "content".into(),
    }
    .layout("f", ASPECT);
    layout.slots.push(Slot {
        name: "presenter".into(),
        rect: studio_core::scene::Rect::FULL,
        style: TileStyle::default(),
    });
    let s = LayoutSpec::new(
        "keyed",
        Preset::Custom { layout },
        &[("content", "slides"), ("presenter", "presenter")],
        LayoutAnim::Cut,
    );
    e.set_layout(0, s);
    e.set_layout_key("presenter", Some(ChromaKey::GREEN));
    let f = shot(&mut e, 0);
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
}

fn record_with_layouts() -> Option<(Engine, Vec<Frame>, MemoryStore, tempfile::TempDir, Manifest)> {
    let mut e = engine()?;
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    e.set_layout(
        0,
        spec(
            "a",
            Preset::Full {
                slot: "content".into(),
            },
            &[],
            Some("cam1"),
        ),
    );
    e.tick(0).unwrap();
    e.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    let mut live = Vec::new();
    for n in 0..100u64 {
        let now = Fps::F25.time_of(n);
        match n {
            20 => {
                let mut s = spec(
                    "pip",
                    Preset::Pip {
                        corner: Corner::BottomRight,
                        fraction: 0.25,
                        cams: 2,
                    },
                    &["cam1", "cam2"],
                    Some("slides"),
                );
                s.anim = LayoutAnim::glide(800);
                e.set_layout(now, s);
            }
            40 => e.set_speaking(now, BTreeMap::from([("cam2".to_string(), 0.9)])),
            50 => {
                let mut s = spec(
                    "grid",
                    Preset::Grid { n: 4 },
                    &["cam1", "cam2", "cam3", "cam4"],
                    None,
                );
                s.anim = LayoutAnim::glide(600);
                e.set_layout(now, s);
            }
            70 => e.set_speaking(now, BTreeMap::new()),
            80 => e.clear_layout(now),
            _ => {}
        }
        live.push(e.tick(now).unwrap().live);
    }
    let m = e.stop_recording(secs(4)).unwrap();
    Some((e, live, store, dir, m))
}

#[test]
fn a_recording_with_layout_changes_re_renders_identically() {
    let Some((_e, live, store, dir, m)) = record_with_layouts() else {
        return;
    };
    let gpu = gpu_for_tests().unwrap();
    let track = m.read_layout(dir.path()).unwrap().expect("layout.json");
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap())
            .unwrap();
    let go = |with: bool| {
        let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
        for s in &m.sources {
            readers.insert(
                s.source.clone(),
                Box::new(MemoryIso::new(store.frames(&dir.path().join(&s.file)))),
            );
        }
        let mut program = Program::new(gpu.clone(), W, H);
        let out = MemoryStore::default();
        let mut f = MemoryFactory(out.clone());
        let path = dir.path().join("final.mp4");
        let mut sink = f.create(&path, W, H, m.fps).unwrap();
        rerender::render_full(
            &project(),
            &edit,
            &mut readers,
            &mut program,
            None,
            None,
            with.then_some(&track),
            m.fps,
            m.length_us,
            sink.as_mut(),
        )
        .unwrap();
        out.frames(&path)
    };
    let with = go(true);
    assert_eq!(with.len(), live.len());
    for (i, (a, b)) in with.iter().zip(&live).enumerate() {
        assert_eq!(a.rgba, b.rgba, "frame {i}");
    }
    // The animation frames really differ from each other (it moved).
    assert_ne!(live[25].rgba, live[30].rgba);
    assert_ne!(
        go(false)[25].rgba,
        live[25].rgba,
        "without the log the layout is missing"
    );
}

#[test]
fn layout_changes_are_logged_with_their_times() {
    let Some((_e, _live, _store, dir, m)) = record_with_layouts() else {
        return;
    };
    let track = m.read_layout(dir.path()).unwrap().unwrap();
    let sets: Vec<(u64, String)> = track
        .events
        .iter()
        .filter_map(|e| match e {
            LayoutEvent::Set { at, spec } => Some((*at, spec.name.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        sets,
        vec![
            (0, "a".into()),
            (Fps::F25.time_of(20), "pip".into()),
            (Fps::F25.time_of(50), "grid".into())
        ]
    );
    assert!(track
        .events
        .iter()
        .any(|e| matches!(e, LayoutEvent::Off { at } if *at == Fps::F25.time_of(80))));
}
