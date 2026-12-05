//! A light recording writes the program file and nothing per source, however many sources show
//! pictures (the flag is read once, when the recording starts).

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::Engine;
use studio_video::gpu_for_tests;
use studio_video::program::Program;
use studio_video::record::{set_light_recording, MemoryFactory, MemoryStore};
use studio_video::sources::TestPattern;

#[test]
fn a_light_recording_has_the_program_file_and_no_source_files() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = Project::new("t");
    p.canvas.width = 320;
    p.canvas.height = 180;
    p.fps = Fps::F25;
    for id in ["a", "b"] {
        p.sources.push(Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
        p.scenes.push(Scene {
            id: id.into(),
            name: id.into(),
            layers: vec![Layer::full(id)],
        });
    }
    let mut eng = Engine::new(Studio::new(p), Program::new(gpu, 320, 180));
    for id in ["a", "b"] {
        eng.add_source(id, Box::new(TestPattern::new(320, 180, Fps::F25)));
    }
    eng.studio.switch(0, "a", None, Origin::Manual).unwrap();
    for n in 0..3 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
    }
    set_light_recording(true);
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let prepared = eng
        .prepare_recording(dir.path(), Box::new(MemoryFactory(store.clone())), None)
        .unwrap();
    eng.begin_recording(prepared, 1_000_000).unwrap();
    for n in 0..10u64 {
        eng.tick(1_040_000 + n * 40_000).unwrap();
    }
    let m = eng.stop_recording(1_500_000).unwrap();
    set_light_recording(false);
    assert!(m.program.is_some(), "the program file is written");
    assert!(m.sources.is_empty(), "no per-source files: {:?}", m.sources);
}
