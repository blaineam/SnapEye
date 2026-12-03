//! Stinger transitions through the engine and the re-render, and the program, preview and
//! sanctuary outputs.

use std::collections::HashMap;

use studio_core::edit::{EditList, Origin};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, secs, Fps};
use studio_core::transition::Transition;
use studio_video::engine::Engine;
use studio_video::outputs::{MemoryOutput, OutputRole, OutputSet};
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore, SinkFactory, EDIT_LIST_NAME};
use studio_video::rerender::{self, IsoReader, MemoryIso};
use studio_video::sources::{encode_png, ColorSource};
use studio_video::stinger::Stinger;
use studio_video::{gpu_for_tests, Frame};

const W: u32 = 160;
const H: u32 = 90;
const RED: [u8; 4] = [200, 20, 20, 255];
const BLUE: [u8; 4] = [20, 20, 200, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const WHITE: [u8; 4] = [255; 4];

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    for id in ["cam1", "cam2", "slides"] {
        p.sources.push(Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
    }
    for (s, src) in [("wide", "cam1"), ("pastor", "cam2"), ("slides", "slides")] {
        p.scenes.push(Scene {
            id: s.into(),
            name: s.into(),
            layers: vec![Layer::full(src)],
        });
    }
    p
}

fn engine() -> Option<Engine> {
    let mut e = Engine::new(Studio::new(project()), Program::new(gpu_for_tests()?, W, H));
    e.add_source("cam1", Box::new(ColorSource::new(W, H, RED)));
    e.add_source("cam2", Box::new(ColorSource::new(W, H, BLUE)));
    e.add_source("slides", Box::new(ColorSource::new(W, H, WHITE)));
    e.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    Some(e)
}

/// 25 frames: opaque green for the first 17 (until 0.68 s), then fully transparent.
fn stinger() -> Stinger {
    let frames = (0..25)
        .map(|i| Frame::solid(W, H, if i < 17 { GREEN } else { [0, 0, 0, 0] }, 0))
        .collect();
    Stinger::new(frames, Fps::F25)
}

#[test]
fn a_stinger_hides_the_switch_and_then_reveals_the_new_scene() {
    let Some(mut eng) = engine() else { return };
    eng.set_stinger(Some(stinger()));
    let t = Transition::Stinger {
        duration_us: secs(1),
        cut_point_us: ms(400),
    };
    eng.tick(0).unwrap();
    eng.studio
        .switch(secs(1), "pastor", Some(t), Origin::Manual)
        .unwrap();
    let px = |eng: &mut Engine, at| eng.tick(secs(1) + at).unwrap().live.pixel(80, 45);
    assert_eq!(px(&mut eng, ms(40)), GREEN, "stinger covers the old scene");
    assert_eq!(
        px(&mut eng, ms(480)),
        GREEN,
        "and the cut happens underneath it"
    );
    assert_eq!(
        px(&mut eng, ms(800)),
        BLUE,
        "then the new scene is revealed"
    );
    assert_eq!(px(&mut eng, ms(1200)), BLUE);
}

#[test]
fn a_stinger_re_renders_the_same_as_it_aired() {
    let Some(mut eng) = engine() else { return };
    let gpu = gpu_for_tests().unwrap();
    eng.set_stinger(Some(stinger()));
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    eng.tick(0).unwrap();
    eng.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    let t = Transition::Stinger {
        duration_us: secs(1),
        cut_point_us: ms(400),
    };
    let mut live = Vec::new();
    for n in 0..75u64 {
        let now = Fps::F25.time_of(n);
        if n == 25 {
            eng.studio
                .switch(now, "pastor", Some(t.clone()), Origin::Manual)
                .unwrap();
        }
        live.push(eng.tick(now).unwrap().live);
    }
    let m = eng.stop_recording(secs(3)).unwrap();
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
    rerender::render_with_stinger(
        &project(),
        &edit,
        &mut readers,
        &mut program,
        Some(&stinger()),
        m.fps,
        m.length_us,
        sink.as_mut(),
    )
    .unwrap();
    let rendered = out.frames(&path);
    assert_eq!(rendered.len(), live.len());
    assert!(
        live.iter().any(|f| f.pixel(80, 45) == GREEN),
        "the stinger was on air"
    );
    for (i, (a, b)) in rendered.iter().zip(&live).enumerate() {
        assert_eq!(a.rgba, b.rgba, "frame {i}");
    }
}

#[test]
fn stingers_load_from_a_png_folder_in_order() {
    let dir = tempfile::tempdir().unwrap();
    for (i, px) in [[255u8, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 128]]
        .iter()
        .enumerate()
    {
        std::fs::write(
            dir.path().join(format!("s{i:03}.png")),
            encode_png(&Frame::solid(2, 2, *px, 0)),
        )
        .unwrap();
    }
    std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
    let s = Stinger::from_png_folder(dir.path(), Fps::F25).unwrap();
    assert_eq!(s.len(), 3);
    assert_eq!(s.frame_at(0).unwrap().pixel(0, 0), [255, 0, 0, 255]);
    assert_eq!(s.frame_at(ms(45)).unwrap().pixel(0, 0), [0, 255, 0, 255]);
    assert_eq!(
        s.frame_at(secs(9)).unwrap().pixel(0, 0),
        [0, 0, 255, 128],
        "the last holds"
    );
    assert!(Stinger::from_png_folder(tempfile::tempdir().unwrap().path(), Fps::F25).is_err());
}

#[test]
fn program_preview_and_sanctuary_show_different_things() {
    let Some(mut eng) = engine() else { return };
    let (prog, prev, sanct) = (
        MemoryOutput::default(),
        MemoryOutput::default(),
        MemoryOutput::default(),
    );
    let mut set = OutputSet::default();
    set.add(OutputRole::Program, Box::new(prog.clone()));
    set.add(OutputRole::Preview, Box::new(prev.clone()));
    set.add(OutputRole::Sanctuary, Box::new(sanct.clone()));
    eng.studio.set_preview("pastor").unwrap();
    eng.set_sanctuary_scene(Some("slides"));
    let out = eng.tick(0).unwrap();
    eng.present(&mut set, &out);
    let first = |m: &MemoryOutput| m.frames.lock().unwrap()[0].pixel(80, 45);
    assert_eq!(first(&prog), RED, "the stream shows the camera");
    assert_eq!(first(&prev), BLUE, "the preview shows what is next");
    assert_eq!(first(&sanct), WHITE, "the room sees the slides");
    // With no sanctuary scene the room mirrors the program.
    eng.set_sanctuary_scene(None);
    let out = eng.tick(ms(40)).unwrap();
    eng.present(&mut set, &out);
    assert_eq!(sanct.frames.lock().unwrap()[1].pixel(80, 45), RED);
}

#[test]
fn titles_that_were_on_air_come_back_in_the_re_render() {
    use std::collections::BTreeMap;
    use studio_video::record::{Manifest, TITLES_NAME};
    let Some(mut eng) = engine() else { return };
    let gpu = gpu_for_tests().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    eng.tick(0).unwrap();
    eng.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    let mut live = Vec::new();
    for n in 0..75u64 {
        let now = Fps::F25.time_of(n);
        if n == 25 {
            let mut v = BTreeMap::new();
            v.insert("name".to_string(), "Pastor José".to_string());
            v.insert("role".to_string(), "Teaching".to_string());
            eng.studio.show_title(now, "lower-third", v).unwrap();
        }
        if n == 55 {
            eng.studio.hide_titles(now);
        }
        live.push(eng.tick(now).unwrap().live);
    }
    let m = eng.stop_recording(secs(3)).unwrap();
    assert!(dir.path().join(TITLES_NAME).exists());
    let track = Manifest::read(dir.path())
        .unwrap()
        .read_titles(dir.path())
        .unwrap()
        .expect("titles recorded");
    assert!(
        track.frames.len() > 20 && track.frames.len() < 40,
        "only frames with a title: {}",
        track.frames.len()
    );
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap())
            .unwrap();
    let go = |with_titles: bool| {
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
            with_titles.then_some(&track),
            m.fps,
            m.length_us,
            sink.as_mut(),
        )
        .unwrap();
        out.frames(&path)
    };
    let with = go(true);
    for (i, (a, b)) in with.iter().zip(&live).enumerate() {
        assert_eq!(a.rgba, b.rgba, "frame {i}");
    }
    let without = go(false);
    assert_ne!(
        without[40].rgba, live[40].rgba,
        "without the track the title is missing"
    );
    assert_eq!(without[10].rgba, live[10].rgba);
}

#[test]
fn colour_grades_are_stored_with_the_recording_and_reused_by_the_re_render() {
    use studio_color::{Cdl, Grade};
    use studio_video::record::Manifest;
    let Some(mut eng) = engine() else { return };
    let gpu = gpu_for_tests().unwrap();
    let grade = Grade {
        cdl: Cdl {
            slope: [1.0, 0.6, 0.6],
            ..Cdl::IDENTITY
        },
        ..Grade::identity()
    };
    eng.set_source_grade("cam1", Some(grade.clone()));
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    eng.tick(0).unwrap();
    eng.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    let mut live = Vec::new();
    for n in 0..10u64 {
        live.push(eng.tick(Fps::F25.time_of(n)).unwrap().live);
    }
    let m = eng.stop_recording(ms(400)).unwrap();
    let grades = Manifest::read(dir.path())
        .unwrap()
        .read_grades(dir.path())
        .unwrap();
    assert_eq!(grades.get("cam1"), Some(&grade));
    assert!(!grades.contains_key("cam2"));
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap())
            .unwrap();
    let go = |use_grades: bool| {
        let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
        for s in &m.sources {
            readers.insert(
                s.source.clone(),
                Box::new(MemoryIso::new(store.frames(&dir.path().join(&s.file)))),
            );
        }
        let mut program = Program::new(gpu.clone(), W, H);
        if use_grades {
            for (id, g) in &grades {
                program.set_source_grade(id, Some(g));
            }
        }
        let out = MemoryStore::default();
        let mut f = MemoryFactory(out.clone());
        let path = dir.path().join("final.mp4");
        let mut sink = f.create(&path, W, H, m.fps).unwrap();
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
        out.frames(&path)
    };
    let with = go(true);
    for (i, (a, b)) in with.iter().zip(&live).enumerate() {
        assert_eq!(a.rgba, b.rgba, "frame {i}");
    }
    assert_ne!(
        go(false)[3].rgba,
        live[3].rgba,
        "an ungraded re-render would look different"
    );
}

#[test]
fn a_scene_can_be_drawn_on_its_own_by_id_or_name() {
    let Some(mut eng) = engine() else { return };
    eng.tick(0).unwrap();
    let slides = eng.render_scene_frame("slides").expect("by id");
    assert_eq!(slides.pixel(80, 45), WHITE);
    let name = eng
        .studio
        .project()
        .scenes
        .iter()
        .find(|s| s.id == "pastor")
        .unwrap()
        .name
        .clone();
    let pastor = eng.render_scene_frame(&name).expect("by name");
    assert_eq!(pastor.pixel(80, 45), BLUE);
    assert!(eng.render_scene_frame("no such scene").is_none());
}

#[test]
fn each_output_gets_the_program_at_its_own_size() {
    let mut set = OutputSet::default();
    let (full, small) = (MemoryOutput::default(), MemoryOutput::default());
    set.add(OutputRole::Program, Box::new(full.clone()));
    set.add_sized(OutputRole::Program, Box::new(small.clone()), 32, 18);
    set.present(
        OutputRole::Program,
        &studio_video::Frame::solid(64, 36, [9, 9, 9, 255], 0),
    );
    assert_eq!(full.frames.lock().unwrap()[0].width, 64);
    let s = &small.frames.lock().unwrap()[0];
    assert_eq!((s.width, s.height), (32, 18));
    set.close(OutputRole::Program);
    assert_eq!(set.count(OutputRole::Program), 0);
}
