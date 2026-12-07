//! Scenes that use studio-core's layouts (Project.layouts, Studio::set_layout) drawn by the
//! compositor, and the re-render from the edit list's layout events.

use std::collections::{BTreeMap, HashMap};

use studio_core::edit::{EditList, Origin};
use studio_core::layout::{presets, LayoutMove, LayoutUse};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, secs, Fps};
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::record::{Manifest, MemoryFactory, MemoryStore, SinkFactory, EDIT_LIST_NAME};
use studio_video::rerender::{self, IsoReader, MemoryIso};
use studio_video::sources::ScriptedSource;
use studio_video::{gpu_for_tests, Frame};

const W: u32 = 320;
const H: u32 = 180;

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    for (id, name) in [("slides", "Slides"), ("cam1", "Sam")] {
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
            slots: BTreeMap::from([
                ("content".to_string(), "slides".to_string()),
                ("cam1".to_string(), "cam1".to_string()),
            ]),
        },
    );
    p
}

fn picture(c: [u8; 3]) -> Frame {
    Frame::solid(W, H, [c[0], c[1], c[2], 255], 0)
}

fn engine() -> Option<Engine> {
    let mut e = Engine::new(Studio::new(project()), Program::new(gpu_for_tests()?, W, H));
    e.add_source(
        "slides",
        Box::new(ScriptedSource::new(vec![picture([230, 230, 240])])),
    );
    e.add_source(
        "cam1",
        Box::new(ScriptedSource::new(vec![picture([200, 40, 40])])),
    );
    e.studio.switch(0, "show", None, Origin::Manual).unwrap();
    Some(e)
}

#[test]
fn a_scene_with_a_layout_draws_its_tiles_with_their_style() {
    let Some(mut e) = engine() else { return };
    let f = e.tick(0).unwrap().live;
    assert_eq!(
        f.pixel(160, 90),
        [230, 230, 240, 255],
        "fullscreen: the slides only"
    );
    e.studio
        .set_layout(
            ms(40),
            None,
            "pip-br",
            Some(LayoutMove {
                duration_us: 0,
                ..Default::default()
            }),
            Origin::Manual,
        )
        .unwrap();
    let f = e.tick(ms(40)).unwrap().live;
    // The camera tile sits bottom right, with the framed style (white border, rounded, shadow).
    assert_eq!(f.pixel(10, 10), [230, 230, 240, 255]);
    let inside = f.pixel(290, 160);
    assert!(
        inside[0] > 150 && inside[1] < 80,
        "red camera inside the tile: {inside:?}"
    );
}

#[test]
fn a_layout_change_glides_through_the_compositor() {
    let Some(mut e) = engine() else { return };
    e.tick(0).unwrap();
    e.studio
        .set_layout(
            secs(1),
            None,
            "pip-br",
            Some(LayoutMove {
                duration_us: secs(1),
                ..Default::default()
            }),
            Origin::Manual,
        )
        .unwrap();
    let start = e.tick(secs(1)).unwrap().live;
    let mid = e.tick(secs(1) + ms(500)).unwrap().live;
    let end = e.tick(secs(2) + ms(40)).unwrap().live;
    assert_eq!(
        start.pixel(160, 90),
        [230, 230, 240, 255],
        "starts as the slides"
    );
    assert_ne!(mid, start);
    assert_ne!(mid, end);
    assert!(
        end.pixel(290, 160)[0] > 150,
        "ends with the camera tile in place"
    );
}

fn record() -> Option<(Vec<Frame>, MemoryStore, tempfile::TempDir, Manifest)> {
    let mut e = engine()?;
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    e.tick(0).unwrap();
    e.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    let mut live = Vec::new();
    for n in 0..75u64 {
        let now = Fps::F25.time_of(n);
        match n {
            25 => e
                .studio
                .set_layout(
                    now,
                    None,
                    "pip-br",
                    Some(LayoutMove {
                        duration_us: 800_000,
                        ..Default::default()
                    }),
                    Origin::Manual,
                )
                .unwrap(),
            50 => e
                .studio
                .set_layout(
                    now,
                    None,
                    "pip-tl",
                    Some(LayoutMove {
                        duration_us: 0,
                        ..Default::default()
                    }),
                    Origin::Manual,
                )
                .unwrap(),
            _ => {}
        }
        live.push(e.tick(now).unwrap().live);
    }
    let m = e.stop_recording(secs(3)).unwrap();
    Some((live, store, dir, m))
}

#[test]
fn the_re_render_reproduces_the_layout_motion_from_the_edit_list() {
    let Some((live, store, dir, m)) = record() else {
        return;
    };
    let gpu = gpu_for_tests().unwrap();
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap())
            .unwrap();
    assert_eq!(
        edit.layout_events.len(),
        2,
        "both changes are in the edit list"
    );
    let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
    for s in &m.sources {
        readers.insert(
            s.source.clone(),
            Box::new(MemoryIso::new(store.frames(&dir.path().join(&s.file)))),
        );
    }
    let mut program = Program::new(gpu, W, H);
    let out = MemoryStore::default();
    let mut f = MemoryFactory(out.clone());
    let path = dir.path().join("final.mp4");
    let mut sink = f.create(&path, W, H, m.fps).unwrap();
    // The project the editor loads is the one the show started with.
    rerender::render(
        &project(),
        &edit,
        &mut readers,
        &mut program,
        m.fps,
        m.length_us,
        sink.as_mut(),
    )
    .unwrap();
    let rendered = out.frames(&path);
    assert_eq!(rendered.len(), live.len());
    for (i, (a, b)) in rendered.iter().zip(&live).enumerate() {
        assert_eq!(a.rgba, b.rgba, "frame {i}");
    }
    assert_ne!(live[10].rgba, live[30].rgba, "the layout really changed");
}

#[test]
fn thumbnails_and_the_on_air_set_feed_the_camera_rig() {
    let Some(mut e) = engine() else { return };
    e.tick(0).unwrap();
    let thumbs = e.source_thumbs(16, 9);
    assert_eq!(thumbs.len(), 2);
    assert!(thumbs
        .iter()
        .all(|t| (t.width, t.height) == (16, 9) && t.rgba.len() == 16 * 9 * 4));
    let cam = thumbs.iter().find(|t| t.id == "cam1").unwrap();
    assert_eq!(
        &cam.rgba[..4],
        &[200, 40, 40, 255],
        "a flat picture stays flat"
    );
    // The fullscreen layout puts only the slides on air; the camera is free to be matched.
    assert_eq!(e.on_air_sources(0), vec!["slides".to_string()]);
    e.studio
        .set_layout(
            ms(40),
            None,
            "pip-br",
            Some(LayoutMove {
                duration_us: 0,
                ..Default::default()
            }),
            Origin::Manual,
        )
        .unwrap();
    let mut on = e.on_air_sources(ms(40));
    on.sort();
    assert_eq!(on, vec!["cam1".to_string(), "slides".to_string()]);
}

#[test]
fn a_transition_between_two_layout_scenes_re_renders_identically() {
    use studio_core::transition::Transition;
    let gpu = gpu_for_tests();
    let Some(gpu) = gpu else { return };
    let mut p = project();
    p.scenes.push(Scene {
        id: "other".into(),
        name: "other".into(),
        layers: vec![Layer::full("cam1")],
    });
    p.scene_layouts.insert(
        "other".into(),
        LayoutUse {
            layout: "pip-tl".into(),
            slots: BTreeMap::from([
                ("content".to_string(), "cam1".to_string()),
                ("cam1".to_string(), "slides".to_string()),
            ]),
        },
    );
    let mut e = Engine::new(Studio::new(p.clone()), Program::new(gpu.clone(), W, H));
    e.add_source(
        "slides",
        Box::new(ScriptedSource::new(vec![picture([230, 230, 240])])),
    );
    e.add_source(
        "cam1",
        Box::new(ScriptedSource::new(vec![picture([200, 40, 40])])),
    );
    e.studio.switch(0, "show", None, Origin::Manual).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    e.tick(0).unwrap();
    e.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    let mut live = Vec::new();
    for n in 0..50u64 {
        let now = Fps::F25.time_of(n);
        if n == 10 {
            e.studio
                .switch(
                    now,
                    "other",
                    Some(Transition::Fade {
                        duration_us: 800_000,
                    }),
                    Origin::Manual,
                )
                .unwrap();
        }
        live.push(e.tick(now).unwrap().live);
    }
    let m = e.stop_recording(secs(2)).unwrap();
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap())
            .unwrap();
    let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
    for s in &m.sources {
        readers.insert(
            s.source.clone(),
            Box::new(MemoryIso::new(store.frames(&dir.path().join(&s.file)))),
        );
    }
    let mut program = Program::new(gpu, W, H);
    let out = MemoryStore::default();
    let mut f = MemoryFactory(out.clone());
    let path = dir.path().join("final.mp4");
    let mut sink = f.create(&path, W, H, m.fps).unwrap();
    rerender::render(
        &p,
        &edit,
        &mut readers,
        &mut program,
        m.fps,
        m.length_us,
        sink.as_mut(),
    )
    .unwrap();
    for (i, (a, b)) in out.frames(&path).iter().zip(&live).enumerate() {
        assert_eq!(a.rgba, b.rgba, "frame {i}");
    }
    assert_ne!(live[5].rgba, live[20].rgba);
}

#[test]
fn a_layout_scene_looks_the_same_as_preview_as_it_does_on_air() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = project();
    // As in a real project: what the scene shows comes from its layout, not from plain layers.
    for sc in &mut p.scenes {
        sc.layers.clear();
    }
    p.scenes.push(Scene {
        id: "other".into(),
        name: "other".into(),
        layers: Vec::new(),
    });
    let mut e = Engine::new(Studio::new(p), Program::new(gpu, W, H));
    e.add_source(
        "slides",
        Box::new(ScriptedSource::new(vec![picture([230, 230, 240])])),
    );
    e.studio.switch(0, "show", None, Origin::Manual).unwrap();
    let on_air = e.tick(0).unwrap().live;
    // Take something else to air, so "show" is only in preview.
    e.studio
        .switch(40_000, "other", None, Origin::Manual)
        .unwrap();
    e.studio.set_preview("show").unwrap();
    e.set_aux_renders(studio_video::engine::AuxRenders {
        preview: true,
        monitor: false,
        scenes: vec!["show".into()],
    });
    let out = e.tick(80_000).unwrap();
    let preview = out.preview.expect("a preview");
    assert_eq!(preview.pixel(160, 90), on_air.pixel(160, 90));
    assert_eq!(
        out.scene_frames["show"].pixel(160, 90),
        on_air.pixel(160, 90)
    );
    let once = e.render_preview().expect("a preview");
    assert_eq!(once.pixel(160, 90), on_air.pixel(160, 90));
}
