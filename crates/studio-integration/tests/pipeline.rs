//! The auto-director, the switcher and the real compositor together: the director cuts the studio
//! the video engine renders, and the picture follows. Needs a GPU adapter (the test says so and
//! returns when there is none, as the video crate's own tests do).

mod common;

use std::sync::{Arc, Mutex};

use common::{H, W};
use serde_json::json;
use studio_auto::{Autopilot, Grammar, PilotSurface};
use studio_core::edl::{to_cmx3600, EdlOptions};
use studio_core::time::{ms, secs, Micros};
use studio_core::ui::dispatch;
use studio_core::Studio;
use studio_io::surface::CompositeSurface;
use studio_video::engine::Engine;
use studio_video::gpu_for_tests;
use studio_video::program::Program;
use studio_video::sources::ColorSource;

struct Rig {
    engine: Engine,
    pilot: Autopilot,
}

fn rig() -> Option<Rig> {
    let Some(gpu) = gpu_for_tests() else {
        eprintln!("SKIPPED: no GPU adapter on this machine, so the compositor half of this test did not run");
        return None;
    };
    let mut engine = Engine::new(Studio::new(common::project()), Program::new(gpu, W, H));
    for (id, rgba) in [
        ("c1", [200, 30, 30, 255]),
        ("c2", [30, 30, 200, 255]),
        ("cw", [30, 200, 30, 255]),
        ("cs", [90, 90, 90, 255]),
    ] {
        engine.add_source(id, Box::new(ColorSource::new(W, H, rgba)));
    }
    Some(Rig {
        engine,
        pilot: Autopilot::new(common::director(), Grammar::default(), secs(8)),
    })
}

fn centre(r: &mut Rig, t: Micros) -> [u8; 4] {
    r.pilot.tick(&mut r.engine.studio, t).unwrap();
    r.engine.tick(t).unwrap().live.pixel(W / 2, H / 2)
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) < 12)
}

#[test]
fn the_director_cuts_what_the_compositor_renders() {
    let Some(mut r) = rig() else { return };
    // Person 1 speaks for 0 to 25 s (stamped on the program timeline, as a replay would be).
    for k in 0..250 {
        r.pilot.mic_level(ms(k * 100), "m1", -20.0);
    }
    for k in 250..300 {
        r.pilot.mic_level(ms(k * 100), "m1", -80.0);
    }
    r.pilot.set_auto(true);
    r.engine.studio.start_recording(0).unwrap();
    assert!(
        near(centre(&mut r, 0), [30, 200, 30, 255]),
        "opens on the wide shot"
    );
    let mut t = 0;
    while t < secs(12) {
        t += ms(100);
        centre(&mut r, t);
    }
    assert!(
        near(centre(&mut r, t), [200, 30, 30, 255]),
        "then follows the speaker to camera 1"
    );
    let (edit, len) = r.engine.studio.stop_recording(t).unwrap();
    assert!(edit
        .events
        .iter()
        .any(|e| e.scene == "cam1" && e.origin == studio_core::Origin::Auto));
    let edl = to_cmx3600(&edit, len, &EdlOptions::default());
    assert!(edl.contains("C1") || edl.contains("c1"), "{edl}");
}

#[test]
fn an_operator_press_over_the_wire_overrides_the_director_on_screen() {
    let Some(r) = rig() else { return };
    let shared = Arc::new(Mutex::new(r));
    let surface = PilotSurface::new(
        shared.clone(),
        |r: &Rig| (&r.pilot, &r.engine.studio),
        |r: &mut Rig| (&mut r.pilot, &mut r.engine.studio),
    );
    let mut composite = CompositeSurface::new().with(surface);
    {
        let mut g = shared.lock().unwrap();
        g.pilot.set_auto(true);
        for k in 0..600 {
            g.pilot.mic_level(ms(k * 100), "m1", -20.0);
        }
        centre(&mut g, 0);
    }
    assert_eq!(
        dispatch(
            &mut composite,
            1,
            &json!({"op": "press", "id": "preview:cam2"})
        )["ok"],
        true
    );
    assert_eq!(
        dispatch(&mut composite, 1, &json!({"op": "press", "id": "cut"}))["ok"],
        true
    );
    let mut g = shared.lock().unwrap();
    assert!(
        near(centre(&mut g, ms(100)), [30, 30, 200, 255]),
        "camera 2 is on the screen"
    );
    let mut t = ms(100);
    while t < secs(10) {
        t += ms(100);
        centre(&mut g, t);
    }
    assert!(
        near(centre(&mut g, t), [30, 30, 200, 255]),
        "the director held off although person 1 is speaking"
    );
}
