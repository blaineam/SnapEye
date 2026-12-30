//! While a recording runs, the program is drawn at its own size and the pictures a person only looks at (their own view, the
//! preview) at the screen's: drawn by the GPU, never scaled down from the finished program on the processor, which at 4K took most
//! of a turn.

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::{AuxRenders, Engine};
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore};
use studio_video::{gpu_for_tests, Frame};

const CANVAS: (u32, u32) = (320, 180);
const VIEW: (u32, u32) = (160, 90);
const RED: [u8; 4] = [200, 20, 20, 255];
const BLUE: [u8; 4] = [20, 20, 200, 255];
const GREEN: [u8; 4] = [20, 200, 20, 255];

fn engine() -> Option<Engine> {
    let gpu = gpu_for_tests()?;
    let mut p = Project::new("t");
    (p.canvas.width, p.canvas.height) = CANVAS;
    p.fps = Fps::F25;
    for id in ["cam", "other"] {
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
    let mut e = Engine::new(Studio::new(p), Program::new(gpu, CANVAS.0, CANVAS.1));
    e.add_push_source("cam", "cam");
    e.add_push_source("other", "other");
    e.studio.switch(0, "cam", None, Origin::Manual).unwrap();
    e.studio.set_preview("other").unwrap();
    e.set_fresh_view(Some(VIEW));
    e.set_preview_size(Some(VIEW));
    e.set_aux_renders(AuxRenders {
        preview: true,
        ..Default::default()
    });
    Some(e)
}

fn centre(f: &Frame) -> [u8; 4] {
    f.pixel(f.width / 2, f.height / 2)
}
fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2)
}
fn size(f: &Frame) -> (u32, u32) {
    (f.width, f.height)
}
/// A camera's picture, bigger than the size that goes to the GPU in one small piece.
fn give(e: &mut Engine, id: &str, px: [u8; 4], at: u64) {
    assert!(e.set_source_frame_captured(id, Frame::solid(640, 480, px, at), at));
}

#[test]
fn a_recording_turn_scales_nothing_on_the_processor() {
    let Some(mut e) = engine() else { return };
    give(&mut e, "other", GREEN, 0);
    let (dir, store) = (tempfile::tempdir().unwrap(), MemoryStore::default());
    e.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    for (n, hold) in [(1u64, 0u64), (2, 0), (3, 80_000), (4, 80_000), (5, 80_000)] {
        let now = n * 40_000;
        e.set_picture_latency(hold);
        give(&mut e, "cam", RED, now);
        studio_video::frame::work::take();
        let o = e.tick(now).unwrap();
        assert_eq!(
            studio_video::frame::work::take().resampled,
            0,
            "turn {n}: a picture was scaled on the processor"
        );
        assert_eq!(size(&o.live), CANVAS, "turn {n}: the program is whole");
        let (view, preview) = (o.fresh.unwrap(), o.preview.unwrap());
        assert_eq!((size(&view), size(&preview)), (VIEW, VIEW), "turn {n}");
        assert!(near(centre(&view), RED) && near(centre(&preview), GREEN));
    }
    let m = e.stop_recording(240_000).unwrap();
    let program = store.frames(&dir.path().join(m.program.unwrap()));
    assert!(program.iter().all(|f| size(f) == CANVAS));
}

#[test]
fn the_view_is_the_newest_picture_and_the_program_the_held_one_every_turn() {
    let Some(mut e) = engine() else { return };
    e.set_picture_latency(80_000); // two pictures
    let colours = [RED, BLUE, GREEN];
    for n in 0..12u64 {
        let now = (n + 1) * 40_000;
        give(&mut e, "cam", colours[n as usize % 3], now);
        let o = e.tick(now).unwrap();
        let view = centre(o.fresh.as_ref().unwrap());
        assert!(near(view, colours[n as usize % 3]), "turn {n}: {view:?}");
        if n >= 2 {
            let held = centre(&o.live);
            assert!(
                near(held, colours[(n as usize - 2) % 3]),
                "turn {n}: {held:?}"
            );
        }
    }
    // Nothing held any more: both are the newest, and nothing of the held time is left in the view.
    e.set_picture_latency(0);
    give(&mut e, "cam", BLUE, 600_000);
    let o = e.tick(600_000).unwrap();
    assert!(near(centre(&o.live), BLUE));
    assert!(near(centre(o.fresh.as_ref().unwrap()), BLUE));
}

#[test]
fn a_grade_is_on_the_view_as_on_the_program() {
    let Some(mut e) = engine() else { return };
    e.set_picture_latency(80_000);
    let grade = studio_color::Grade {
        cdl: studio_color::Cdl {
            slope: [0.0, 1.0, 1.0],
            ..studio_color::Cdl::IDENTITY
        },
        ..Default::default()
    };
    for n in 1..6u64 {
        give(&mut e, "cam", RED, n * 40_000);
        if n == 4 {
            e.set_source_grade("cam", Some(grade.clone()));
        }
        let o = e.tick(n * 40_000).unwrap();
        let red = |f: &Frame| centre(f)[0];
        let view = o.fresh.as_ref().unwrap();
        if n >= 4 {
            assert!(
                red(view) < 5 && red(&o.live) < 5,
                "turn {n}: graded in both"
            );
        } else {
            assert!(red(view) > 190, "turn {n}");
        }
    }
    e.set_source_grade("cam", None);
    give(&mut e, "cam", RED, 280_000);
    let o = e.tick(280_000).unwrap();
    assert!(
        centre(o.fresh.as_ref().unwrap())[0] > 190,
        "taken off again"
    );
}

#[test]
fn a_view_as_large_as_the_program_costs_no_second_draw() {
    let Some(mut e) = engine() else { return };
    e.set_fresh_view(Some(CANVAS));
    give(&mut e, "cam", RED, 0);
    assert!(e.tick(40_000).unwrap().fresh.is_none());
}
