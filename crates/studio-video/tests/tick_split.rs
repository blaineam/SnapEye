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
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let Some(e) = engine() else { return };
    let engine = Arc::new(Mutex::new(e));
    // Which render is in flight (odd: one is; even: none), so a press can be made DURING one and
    // checked to have finished while that same render was still going, whatever the machine's speed.
    let phase = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (e2, s2, p2) = (engine.clone(), stop.clone(), phase.clone());
    // The tick thread, as the host runs it: lock, begin, unlock, render (slow), lock, finish.
    let ticker = std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut now = 100_000u64;
        while !s2.load(Ordering::SeqCst) {
            let job = e2.lock().unwrap().begin_tick(now).unwrap();
            p2.fetch_add(1, Ordering::SeqCst); // a render starts
                                               // A slow GPU: the render takes 300 ms with no lock held.
            std::thread::sleep(Duration::from_millis(300));
            let rendered = job.render();
            p2.fetch_add(1, Ordering::SeqCst); // it is over
            let o = e2.lock().unwrap().finish_tick(rendered).unwrap();
            out.push((now, o.live));
            now += 40_000;
        }
        out
    });
    // Presses made while a render is in flight: each must be answered before THAT render ends.
    // (If the machine stalls this thread past the end of a render the attempt does not count and
    // is made again: what is checked is that a press never waits for a render, not how fast the
    // machine is.)
    let (mut during, mut attempts) = (0, 0);
    while during < 6 && attempts < 200 {
        attempts += 1;
        let before = phase.load(Ordering::SeqCst);
        if before.is_multiple_of(2) {
            std::thread::yield_now();
            continue; // between renders
        }
        {
            let mut e = engine.lock().unwrap();
            let to = if during % 2 == 0 { "b" } else { "a" };
            e.studio
                .switch(10_000_000 + during, to, None, Origin::Manual)
                .unwrap();
            // A press that touches the compositor is queued, not waited for.
            e.set_source_grade("a", None);
            e.set_captions(None);
        }
        if phase.load(Ordering::SeqCst) == before {
            during += 1; // answered while the same render was still in flight
        }
        // Wait for that render to end before the next press.
        while phase.load(Ordering::SeqCst) == before {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    assert_eq!(
        during, 6,
        "presses answered during a render ({attempts} attempts)"
    );
    stop.store(true, Ordering::SeqCst);
    let out = ticker.join().unwrap();
    // In order, none missing: one picture per tick, stamped with its own time.
    assert!(out.len() >= 6, "{} pictures", out.len());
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
    use std::sync::atomic::{AtomicBool, Ordering};
    // A source whose poll does not return until the test lets it.
    struct Gated {
        open: Arc<AtomicBool>,
        returned: Arc<AtomicBool>,
    }
    impl VideoSource for Gated {
        fn poll(&mut self, now: u64) -> Option<Frame> {
            let began = Instant::now();
            while !self.open.load(Ordering::SeqCst) && began.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(2));
            }
            self.returned.store(true, Ordering::SeqCst);
            Some(Frame::new(2, 2, vec![9; 16], now))
        }
        fn size(&self) -> Option<(u32, u32)> {
            Some((2, 2))
        }
        fn describe(&self) -> String {
            "gated".into()
        }
    }
    let Some(mut e) = engine() else { return };
    let (open, returned) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    e.add_source(
        "a",
        Box::new(ThreadedSource::new(Box::new(Gated {
            open: open.clone(),
            returned: returned.clone(),
        }))),
    );
    // The engine's ticks go through while the source's poll is still blocked: a tick that waited
    // for the poll could only end after it returned.
    for n in 0..3u64 {
        let job = e.begin_tick(100_000 + 40_000 * n).unwrap();
        assert!(
            !returned.load(Ordering::SeqCst),
            "the tick waited for a poll that had not returned"
        );
        e.finish_tick(job.render()).unwrap();
    }
    // Let it go: its picture arrives on a later tick.
    open.store(true, Ordering::SeqCst);
    let began = Instant::now();
    while !returned.load(Ordering::SeqCst) {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "the poll never returned"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn preview_monitor_and_scene_pictures_are_drawn_in_the_render_phase() {
    use studio_video::engine::AuxRenders;
    use studio_video::outputs::{MemoryOutput, OutputRole, OutputSet};
    let Some(mut e) = engine() else { return };
    e.studio.set_preview("b").unwrap();
    e.set_monitor_scene(Some("b"));
    e.set_aux_renders(AuxRenders {
        preview: true,
        monitor: true,
        scenes: vec!["a".into(), "b".into()],
    });
    // begin, then (the lock is free here) render, then finish: all the pictures come out of the
    // render phase.
    let job = e.begin_tick(100_000).unwrap();
    let out = e.finish_tick(job.render()).unwrap();
    assert_eq!(
        centre(out.preview.as_ref().expect("a preview")),
        [0, 0, 255]
    );
    assert_eq!(
        centre(out.monitor.as_ref().expect("a monitor picture")),
        [0, 0, 255]
    );
    assert_eq!(centre(&out.scene_frames["a"]), [255, 0, 0]);
    assert_eq!(centre(&out.scene_frames["b"]), [0, 0, 255]);
    // present() shows those, without drawing again: hand it marked pictures and they arrive.
    let mut out = out;
    out.preview = Some(Frame::new(
        W,
        H,
        [0u8, 255, 0, 255].repeat((W * H) as usize),
        0,
    ));
    let prev = MemoryOutput::default();
    let mut set = OutputSet::default();
    set.add(OutputRole::Preview, Box::new(prev.clone()));
    e.present(&mut set, &out);
    assert_eq!(
        prev.frames.lock().unwrap()[0].pixel(W / 2, H / 2),
        [0, 255, 0, 255]
    );
    // Without a request nothing extra is drawn.
    e.set_aux_renders(AuxRenders::default());
    let out = e.tick(140_000).unwrap();
    assert!(out.preview.is_none() && out.monitor.is_none() && out.scene_frames.is_empty());
}
