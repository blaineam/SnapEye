//! The program's size and rate change while the show runs, with the scenes and sources kept; a recording started afterwards is
//! made at the new size and rate; a change asked for during a recording waits (Busy) and applies once it ends.

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{secs, Fps};
use studio_video::engine::{Engine, OutputChange};
use studio_video::gpu_for_tests;
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore};
use studio_video::sources::TestPattern;

fn engine() -> Option<Engine> {
    let gpu = gpu_for_tests()?;
    let mut p = Project::new("t");
    p.canvas.width = 160;
    p.canvas.height = 90;
    p.fps = Fps::F25;
    p.sources.push(Source {
        id: "cam".into(),
        name: "cam".into(),
        kind: SourceKind::Camera {
            device: "cam".into(),
        },
    });
    p.scenes.push(Scene {
        id: "wide".into(),
        name: "wide".into(),
        layers: vec![Layer::full("cam")],
    });
    let mut e = Engine::new(Studio::new(p), Program::new(gpu, 160, 90));
    e.add_source("cam", Box::new(TestPattern::new(160, 90, Fps::F25)));
    e.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    Some(e)
}

#[test]
fn size_and_rate_change_live_and_a_recording_is_made_at_the_new_ones() {
    let Some(mut e) = engine() else { return };
    let first = e.tick(0).unwrap().live;
    assert_eq!((first.width, first.height), (160, 90));
    assert_eq!(
        e.set_output(Some((320, 180)), Some(Fps::F50)),
        OutputChange::Applied
    );
    assert_eq!(e.output(), ((320, 180), Fps::F50));
    let next = e.tick(20_000).unwrap().live;
    assert_eq!(
        (next.width, next.height),
        (320, 180),
        "the very next picture is the new size"
    );
    assert!(
        next.rgba.iter().any(|v| *v != 0),
        "and it is a picture, from the same source, not an empty one"
    );
    assert_eq!(e.studio.project().scenes.len(), 1, "the scenes are kept");

    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    e.start_recording(40_000, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    for n in 0..10u64 {
        e.tick(40_000 + n * 20_000).unwrap();
    }
    let m = e.stop_recording(240_000).unwrap();
    assert_eq!((m.canvas_width, m.canvas_height), (320, 180));
    assert_eq!(m.fps, Fps::F50);
    let frames = store.frames(&dir.path().join("program.mp4"));
    assert!(!frames.is_empty());
    assert!(
        frames.iter().all(|f| (f.width, f.height) == (320, 180)),
        "the file's real dimensions are the new ones"
    );
}

#[test]
fn a_change_during_a_recording_waits_and_applies_when_it_ends() {
    let Some(mut e) = engine() else { return };
    e.tick(0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    e.start_recording(20_000, dir.path(), Box::new(MemoryFactory(store)))
        .unwrap();
    e.tick(20_000).unwrap();
    assert_eq!(
        e.set_output(Some((320, 180)), Some(Fps::F30)),
        OutputChange::Busy("a recording is running")
    );
    assert_eq!(
        e.tick(40_000).unwrap().live.width,
        160,
        "the recording goes on at its own size"
    );
    e.stop_recording(secs(1)).unwrap();
    assert_eq!(
        e.set_output(Some((320, 180)), Some(Fps::F30)),
        OutputChange::Applied
    );
    assert_eq!(e.tick(60_000).unwrap().live.width, 320);
    // Automatic goes back to what the engine started with
    assert_eq!(e.set_output(None, None), OutputChange::Applied);
    assert_eq!(e.output(), ((160, 90), Fps::F25));
}

#[test]
fn a_program_lost_to_a_failed_draw_is_made_again() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = Project::new("t");
    p.canvas.width = 160;
    p.canvas.height = 90;
    let mut e = Engine::at_canvas_size(Studio::new(p), gpu);
    e.tick(0).unwrap();
    // a draw that never came back (it panicked): the job, and the program inside it, are gone
    drop(e.begin_tick(20_000).unwrap());
    assert!(
        e.tick(40_000).is_err(),
        "every turn after says it is still rendering"
    );
    assert_eq!(
        e.set_output(Some((320, 180)), None),
        OutputChange::Busy("a picture is being drawn")
    );
    assert!(e.recover_program());
    assert!(!e.recover_program(), "only once");
    let f = e.tick(60_000).unwrap().live;
    assert_eq!(
        (f.width, f.height),
        (160, 90),
        "pictures again, at the size it had"
    );
}
