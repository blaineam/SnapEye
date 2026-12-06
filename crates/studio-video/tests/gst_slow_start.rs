//! A GStreamer pipeline that takes a whole second to start reading must not stall the engine:
//! starting the clock and the first ticks wait for nothing. (The delay is injected into the
//! writer's thread through STUDIO_TEST_GST_START_DELAY_MS; this binary has this one test, so
//! setting the variable cannot disturb another.)

use std::time::{Duration, Instant};

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::sources::TestPattern;
use studio_video::{gpu_for_tests, gstmedia::GstSinks};

#[test]
fn a_writer_that_takes_a_second_to_start_does_not_stall_the_engine() {
    let Some(gpu) = gpu_for_tests() else { return };
    let Some(sinks) = GstSinks::new(false) else {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "GStreamer is required here"
        );
        return;
    };
    // SAFETY: the only test in this process.
    unsafe { std::env::set_var("STUDIO_TEST_GST_START_DELAY_MS", "1000") };
    let mut p = Project::new("t");
    p.canvas.width = 320;
    p.canvas.height = 180;
    p.fps = Fps::F25;
    for id in ["a", "b", "c"] {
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
    for id in ["a", "b", "c"] {
        eng.add_source(id, Box::new(TestPattern::new(320, 180, Fps::F25)));
    }
    eng.studio.switch(0, "a", None, Origin::Manual).unwrap();
    // The runner's own tick, for a yardstick.
    let mut base = Vec::new();
    for n in 0..5u64 {
        let t = Instant::now();
        eng.tick(Fps::F25.time_of(n)).unwrap();
        base.push(t.elapsed());
    }
    base.sort();
    let base = base[2];
    let dir = tempfile::tempdir().unwrap();
    let t = Instant::now();
    let prepared = eng
        .prepare_recording(dir.path(), Box::new(sinks), None)
        .unwrap();
    eng.begin_recording(prepared, 1_000_000).unwrap();
    let start = t.elapsed();
    let mut worst = Duration::ZERO;
    for n in 0..5u64 {
        let t = Instant::now();
        eng.tick(1_040_000 + n * 40_000).unwrap();
        worst = worst.max(t.elapsed());
    }
    eprintln!("baseline tick {base:?}; prepare+begin {start:?}; worst of the next ticks {worst:?}");
    // With the one-second startup injected, anything that waited for it would be over a second.
    assert!(
        start < Duration::from_millis(500) + base * 3,
        "starting took {start:?}"
    );
    assert!(
        worst < Duration::from_millis(500) + base * 3,
        "a tick took {worst:?}"
    );
    let t = Instant::now();
    let m = eng.stop_recording(1_400_000).unwrap();
    // GStreamer very occasionally loses the last pictures of a file on a starved machine, which
    // the recorder reports (and which has nothing to do with how long the writer took to start).
    let problems: Vec<_> = m
        .problems
        .iter()
        .filter(|p| !p.contains("the encoder lost the last"))
        .collect();
    assert!(problems.is_empty(), "{problems:?}");
    eprintln!(
        "stopping (waits for the pipeline to drain) took {:?}",
        t.elapsed()
    );
    assert!(dir.path().join("program.mp4").exists());
}
