//! A tick in three parts (begin under the host's lock, render with none, finish under it): a
//! press made while a slow render is in flight returns at once, and no picture is lost or
//! reordered.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::sources::{ColorSource, ThreadedSource, VideoSource};
use studio_video::{gpu_for_tests, Frame};

const W: u32 = 64;
const H: u32 = 36;

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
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
    p
}

fn engine() -> Option<Engine> {
    let mut e = Engine::new(Studio::new(project()), Program::new(gpu_for_tests()?, W, H));
    e.add_source("a", Box::new(ColorSource::new(W, H, [255, 0, 0, 255])));
    e.add_source("b", Box::new(ColorSource::new(W, H, [0, 0, 255, 255])));
    e.studio.switch(0, "a", None, Origin::Manual).unwrap();
    Some(e)
}

fn centre(f: &Frame) -> [u8; 3] {
    let i = (((H / 2) * W + W / 2) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

#[test]
fn a_press_during_a_slow_render_returns_at_once_and_no_picture_is_lost() {
    let Some(e) = engine() else { return };
    let engine = Arc::new(Mutex::new(e));
    // The tick thread, as the host runs it: lock, begin, unlock, render (slow), lock, finish.
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (e2, s2) = (engine.clone(), stop.clone());
    let ticker = std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut now = 100_000u64;
        while !s2.load(std::sync::atomic::Ordering::SeqCst) {
            let job = e2.lock().unwrap().begin_tick(now).unwrap();
            // A slow GPU: the render takes 300 ms with no lock held.
            std::thread::sleep(Duration::from_millis(300));
            let rendered = job.render();
            let o = e2.lock().unwrap().finish_tick(rendered).unwrap();
            out.push((now, o.live));
            now += 40_000;
        }
        out
    });
    std::thread::sleep(Duration::from_millis(500));
    // Presses while a render is in flight.
    let mut worst = Duration::ZERO;
    for i in 0..6 {
        let t = Instant::now();
        {
            let mut e = engine.lock().unwrap();
            let to = if i % 2 == 0 { "b" } else { "a" };
            e.studio
                .switch(10_000_000 + i, to, None, Origin::Manual)
                .unwrap();
            // A press that touches the compositor is queued, not waited for.
            e.set_source_grade("a", None);
            e.set_captions(None);
        }
        worst = worst.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(90));
    }
    assert!(
        worst < Duration::from_millis(60),
        "a press took {worst:?} while a render was in flight"
    );
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let out = ticker.join().unwrap();
    assert!(
        out.len() >= 4,
        "the show kept ticking: {} pictures",
        out.len()
    );
    // In order, none missing: one picture per tick, stamped with its own time.
    for (i, (now, f)) in out.iter().enumerate() {
        assert_eq!(f.pts, *now, "picture {i} carries its own time");
        assert_eq!(
            *now,
            100_000 + 40_000 * i as u64,
            "no tick skipped or repeated"
        );
    }
    // The cuts made during renders showed up in later pictures (red and blue both seen).
    let seen: std::collections::BTreeSet<_> = out.iter().map(|(_, f)| centre(f)).collect();
    assert!(seen.len() >= 2, "the presses took effect: {seen:?}");
}

#[test]
fn a_second_tick_cannot_begin_before_the_first_is_finished() {
    let Some(mut e) = engine() else { return };
    let job = e.begin_tick(100_000).unwrap();
    assert!(e.begin_tick(140_000).is_err(), "the compositor is out");
    let out = e.finish_tick(job.render()).unwrap();
    assert_eq!(out.live.pts, 100_000);
    e.begin_tick(140_000).unwrap().render();
}

#[test]
fn tick_is_the_three_parts_in_a_row() {
    let (Some(mut a), Some(mut b)) = (engine(), engine()) else {
        return;
    };
    for n in 0..5u64 {
        let now = 100_000 + 40_000 * n;
        let x = a.tick(now).unwrap();
        let job = b.begin_tick(now).unwrap();
        let y = b.finish_tick(job.render()).unwrap();
        assert_eq!(x.live, y.live);
    }
}

#[test]
fn a_source_that_blocks_in_poll_does_not_hold_the_tick_when_threaded() {
    struct Slow(u32);
    impl VideoSource for Slow {
        fn poll(&mut self, now: u64) -> Option<Frame> {
            std::thread::sleep(Duration::from_millis(400));
            self.0 += 1;
            Some(Frame::new(2, 2, vec![self.0 as u8; 16], now))
        }
        fn size(&self) -> Option<(u32, u32)> {
            Some((2, 2))
        }
        fn describe(&self) -> String {
            "slow".into()
        }
    }
    let Some(mut e) = engine() else { return };
    e.add_source("a", Box::new(ThreadedSource::new(Box::new(Slow(0)))));
    let began = Instant::now();
    for n in 0..5u64 {
        e.tick(100_000 + 40_000 * n).unwrap();
    }
    assert!(
        began.elapsed() < Duration::from_millis(300),
        "five ticks took {:?} with a source that blocks 400 ms per poll",
        began.elapsed()
    );
}
