//! Starting a recording must not stall the show: with real writers (a new GStreamer pipeline takes
//! a quarter of a second to start reading), the first pictures go into a queue, so beginning a
//! recording and the first ticks after it stay fast.

use std::time::Instant;
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::sources::TestPattern;
use studio_video::{default_sinks, gpu_for_tests};

#[test]
fn beginning_a_recording_and_its_first_ticks_do_not_wait_for_the_writers_to_start() {
    let Some(gpu) = gpu_for_tests() else { return };
    let Some(sinks) = default_sinks(false) else {
        return;
    };
    let mut p = Project::new("t");
    p.canvas.width = 1280;
    p.canvas.height = 720;
    p.fps = Fps::F30;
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
    let mut eng = Engine::new(Studio::new(p), Program::new(gpu, 1280, 720));
    for id in ["a", "b", "c"] {
        eng.add_source(id, Box::new(TestPattern::new(1280, 720, Fps::F30)));
    }
    eng.studio.switch(0, "a", None, Origin::Manual).unwrap();
    for n in 0..3 {
        eng.tick(Fps::F30.time_of(n)).unwrap();
    }
    // The runner's own speed: hosted runners render in software, a tick can take hundreds of
    // milliseconds there. Everything below is judged against it.
    let mut ticks = Vec::new();
    for n in 3..8u64 {
        let t = Instant::now();
        eng.tick(Fps::F30.time_of(n)).unwrap();
        ticks.push(t.elapsed());
    }
    ticks.sort();
    let base = ticks[ticks.len() / 2];
    // The stall this guards against waits for the writers to start, and it does so every time a
    // recording begins. A loaded machine can delay any one tick by a scheduler slice, so the
    // recording is begun three times and each measure is the best of the three: a real wait is in
    // all of them, a stray delay is not.
    let mut begin = std::time::Duration::MAX;
    let mut first = std::time::Duration::MAX;
    for attempt in 0..3u64 {
        let sinks = default_sinks(false).expect("sinks were there a moment ago");
        let dir = std::env::temp_dir().join(format!("bt{attempt}"));
        let at = 1_000_000 + attempt * 1_000_000;
        let prepared = eng.prepare_recording(&dir, sinks, None).unwrap();
        let t = Instant::now();
        eng.begin_recording(prepared, at).unwrap();
        begin = begin.min(t.elapsed());
        let t = Instant::now();
        eng.tick(at + 40_000).unwrap();
        first = first.min(t.elapsed());
        eng.tick(at + 80_000).unwrap();
        let m = eng.stop_recording(at + 120_000).unwrap();
        assert!(m.problems.is_empty(), "{:?}", m.problems);
        let _ = std::fs::remove_dir_all(dir);
    }
    drop(sinks);
    eprintln!("baseline tick {base:?}; best begin {begin:?}; best first tick {first:?}");
    // The stall this guards against was a quarter of a second or more of waiting for the writers
    // to start (and grows with how many there are). Starting the clock is a few milliseconds;
    // the first tick is an ordinary tick (the first pictures go into the writers' queues). Both
    // are judged against the runner's own tick speed, since hosted runners render in software.
    let slack = std::time::Duration::from_millis(100);
    assert!(
        begin < slack + base,
        "begin_recording took {begin:?} (baseline tick {base:?})"
    );
    assert!(
        first < base * 3 + slack * 2,
        "the first tick after it took {first:?} (baseline tick {base:?})"
    );
}
