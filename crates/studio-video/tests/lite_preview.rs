//! The light preview: while nothing records or sends the program, the host may have it drawn at the size the screen shows
//! (`Engine::set_lite_view`). A recording is always made at the canvas size, with every picture, whatever the host asked for.

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::{Engine, RecordingPhase};
use studio_video::gpu_for_tests;
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore};
use studio_video::sources::ColorSource;

const W: u32 = 160;
const H: u32 = 90;
const RED: [u8; 4] = [200, 20, 20, 255];

fn engine() -> Option<Engine> {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    p.sources.push(Source {
        id: "cam1".into(),
        name: "cam1".into(),
        kind: SourceKind::Camera {
            device: "cam1".into(),
        },
    });
    p.scenes.push(Scene {
        id: "wide".into(),
        name: "wide".into(),
        layers: vec![Layer::full("cam1")],
    });
    let Some(gpu) = gpu_for_tests() else {
        eprintln!("skipped: no graphics adapter on this machine");
        return None;
    };
    let mut e = Engine::new(Studio::new(p), Program::new(gpu, W, H));
    e.add_source("cam1", Box::new(ColorSource::new(W, H, RED)));
    e.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    Some(e)
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 2)
}

#[test]
fn a_light_preview_is_drawn_at_the_screens_size_and_goes_back_to_the_canvas() {
    let Some(mut eng) = engine() else { return };
    let canvas = eng.output().0;
    assert_eq!(canvas, (W, H));
    // Off by default: the canvas.
    let o = eng.tick(0).unwrap();
    assert!(!o.lite);
    assert_eq!((o.live.width, o.live.height), (W, H));
    // Asked for: the small size, the same picture, no copy of the canvas.
    eng.set_lite_view(Some((80, 45)));
    for n in 1..4u64 {
        let o = eng.tick(n * 40_000).unwrap();
        assert!(o.lite);
        assert_eq!((o.live.width, o.live.height), (80, 45));
        assert!(
            near(o.live.pixel(40, 22), RED),
            "{:?}",
            o.live.pixel(40, 22)
        );
    }
    // The engine's own output (what a recording or a stream is made at) is still the canvas.
    assert_eq!(eng.output().0, (W, H));
    // Withdrawn: the canvas again, from the next picture.
    eng.set_lite_view(None);
    let o = eng.tick(200_000).unwrap();
    assert!(!o.lite);
    assert_eq!((o.live.width, o.live.height), (W, H));
    assert!(near(o.live.pixel(80, 45), RED));
    // A size at or above the canvas is the canvas.
    eng.set_lite_view(Some((W, H)));
    assert!(!eng.tick(240_000).unwrap().lite);
    eng.set_lite_view(Some((320, 180)));
    assert!(!eng.tick(280_000).unwrap().lite);
}

#[test]
fn a_recording_is_made_at_the_canvas_with_every_picture_though_the_host_asks_for_light() {
    let Some(mut eng) = engine() else { return };
    eng.set_lite_view(Some((80, 45)));
    let mut now = 0u64;
    let step = Fps::F25.time_of(1);
    for _ in 0..5 {
        assert!(eng.tick(now).unwrap().lite, "while only looking");
        now += step;
    }
    // Record is pressed: the files are set up on a thread while the show goes on.
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    eng.begin_prepare(dir.path(), Box::new(MemoryFactory(store.clone())), None)
        .unwrap();
    // From the press on, every picture is at the canvas: the first recorded picture is made at the chosen size.
    let mut waited = 0;
    while eng.recording_phase() != RecordingPhase::Ready {
        let o = eng.tick(now).unwrap();
        assert!(!o.lite, "setting up: already at the canvas");
        assert_eq!((o.live.width, o.live.height), (W, H));
        now += step;
        waited += 1;
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(waited < 2000, "the setup finished");
    }
    eng.commit_recording(now).unwrap();
    let recorded_from = now;
    let mut count = 0u64;
    for _ in 0..30 {
        let o = eng.tick(now).unwrap();
        assert!(!o.lite, "recording");
        assert_eq!((o.live.width, o.live.height), (W, H));
        assert!(near(o.live.pixel(80, 45), RED));
        now += step;
        count += 1;
    }
    let m = eng.stop_recording(now).unwrap();
    assert_eq!((m.canvas_width, m.canvas_height), (W, H));
    assert_eq!(m.fps, Fps::F25);
    let program = store.frames(&dir.path().join(m.program.as_ref().expect("a program file")));
    assert_eq!(
        program.len() as u64,
        count,
        "one recorded picture for every picture made, none dropped at the start"
    );
    assert!(program.iter().all(|f| (f.width, f.height) == (W, H)));
    assert!(program.first().is_some_and(|f| near(f.pixel(80, 45), RED)));
    let _ = recorded_from;
    // After the recording the preview is light again.
    let o = eng.tick(now).unwrap();
    assert!(o.lite);
    assert_eq!((o.live.width, o.live.height), (80, 45));
}
