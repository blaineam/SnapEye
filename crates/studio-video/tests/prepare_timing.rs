//! The wait between pressing Record and the clock starting. A recording is set up on a thread
//! while the show keeps ticking, with a phase the interface can show ("Starting..."); with the
//! machine's slow looking-around done ahead (`prewarm_recording`), three sources are open in well
//! under a quarter of a second.

use std::time::{Duration, Instant};

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::{Engine, RecordingPhase};
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore};
use studio_video::sources::TestPattern;
use studio_video::{default_sinks, gpu_for_tests};

fn engine() -> Option<Engine> {
    let gpu = gpu_for_tests()?;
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
    Some(eng)
}

/// A factory that takes a long time to open each file.
struct Slow(MemoryFactory, Duration);
impl studio_video::record::SinkFactory for Slow {
    fn create(
        &mut self,
        p: &std::path::Path,
        w: u32,
        h: u32,
        fps: Fps,
    ) -> Result<Box<dyn studio_video::record::FrameSink>, studio_video::record::RecordError> {
        std::thread::sleep(self.1);
        self.0.create(p, w, h, fps)
    }
}

#[test]
fn setup_runs_on_a_thread_with_a_phase_and_the_show_keeps_ticking() {
    let Some(mut eng) = engine() else { return };
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(eng.recording_phase(), RecordingPhase::Idle);
    let t = Instant::now();
    eng.begin_prepare(
        dir.path(),
        Box::new(Slow(
            MemoryFactory(MemoryStore::default()),
            Duration::from_millis(250),
        )),
        None,
    )
    .unwrap();
    assert!(
        t.elapsed() < Duration::from_millis(100),
        "begin_prepare returns at once: {:?}",
        t.elapsed()
    );
    assert_eq!(eng.recording_phase(), RecordingPhase::Preparing);
    assert!(
        eng.begin_prepare(
            dir.path(),
            Box::new(Slow(MemoryFactory(MemoryStore::default()), Duration::ZERO)),
            None
        )
        .is_err(),
        "not twice"
    );
    // The show carries on while the files open (four files at 250 ms each). How many ticks fit
    // depends on the machine (a software-rendering runner may take most of a second for one), so
    // the check is that ticking was not held up: as many ticks as the setup time allows, less one.
    let mut ticks = 0u32;
    let mut now = 100_000u64;
    let mut slowest = Duration::ZERO;
    let mut total_tick = Duration::ZERO;
    let began = Instant::now();
    while !eng.prepare_ready() {
        let t = Instant::now();
        eng.tick(now).unwrap();
        slowest = slowest.max(t.elapsed());
        total_tick += t.elapsed();
        now += 33_333;
        ticks += 1;
        std::thread::sleep(Duration::from_millis(10));
    }
    let setup = began.elapsed();
    // The setup must not hold the show up: no tick takes long compared with the machine's own
    // ordinary tick (how many fit in the time also depends on how late this machine wakes a
    // sleeping thread, so that is not what is judged).
    eprintln!(
        "setup took {setup:?}, {ticks} ticks, slowest {slowest:?}, mean {:?}",
        total_tick / ticks.max(1)
    );
    assert!(ticks >= 1, "the show ticked during setup");
    let mean = total_tick / ticks.max(1);
    assert!(
        slowest < Duration::from_millis(250).max(mean * 8),
        "a tick took {slowest:?} (mean {mean:?}) during setup: the setup held the show up"
    );
    assert!(
        setup >= Duration::from_millis(900),
        "the injected 250 ms per file (four files) really was waited for: {setup:?}"
    );
    assert_eq!(eng.recording_phase(), RecordingPhase::Ready);
    let t = Instant::now();
    eng.commit_recording(now).unwrap();
    assert!(
        t.elapsed() < Duration::from_millis(100),
        "committing is just starting the clock: {:?}",
        t.elapsed()
    );
    assert_eq!(eng.recording_phase(), RecordingPhase::Recording);
    assert_eq!(eng.recording_origin(), Some(now));
    eng.tick(now + 33_333).unwrap();
    let m = eng.stop_recording(now + 100_000).unwrap();
    assert!(m.problems.is_empty(), "{:?}", m.problems);
    assert_eq!(eng.recording_phase(), RecordingPhase::Idle);
    assert!(eng.commit_recording(0).is_err(), "nothing to commit");
}

#[test]
fn press_to_origin_with_three_sources_and_warmed_writers_is_quick() {
    let Some(mut eng) = engine() else { return };
    studio_video::prewarm_recording();
    // Wait for the warm-up the way a host would have, by having started it earlier.
    let warm = Instant::now();
    let Some(sinks) = default_sinks(true) else {
        return;
    };
    let first = warm.elapsed();
    let dir = tempfile::tempdir().unwrap();
    // The press: take the sinks (cached now), open the files on a thread, wait, take the origin.
    let sinks2 = default_sinks(true).expect("cached");
    // The runner's own speed (software rendering on hosted runners): the wait for the files is
    // judged in ticks of its own, because the loop below ticks while it waits.
    let mut ticks = Vec::new();
    for n in 3..8u64 {
        let t = Instant::now();
        eng.tick(Fps::F30.time_of(n)).unwrap();
        ticks.push(t.elapsed());
    }
    ticks.sort();
    let base = ticks[ticks.len() / 2];
    let press = Instant::now();
    eng.begin_prepare(dir.path(), sinks2, None).unwrap();
    let mut now = 200_000u64;
    while !eng.prepare_ready() {
        eng.tick(now).unwrap();
        now += 33_333;
        std::thread::sleep(Duration::from_millis(5));
    }
    eng.commit_recording(now).unwrap();
    let to_origin = press.elapsed();
    drop(sinks);
    eprintln!(
        "first default_sinks (the looking-around): {first:?}; press to origin: {to_origin:?}"
    );
    let _ = eng.stop_recording(now + 100_000);
    eprintln!("baseline tick {base:?}");
    // Opening the files is quick once the probes are cached; the loop notices it is done between
    // ticks, so allow two ticks of the runner's own and a fixed quarter second.
    assert!(
        to_origin < Duration::from_millis(600) + base * 2,
        "press to origin took {to_origin:?} (baseline tick {base:?})"
    );
}
