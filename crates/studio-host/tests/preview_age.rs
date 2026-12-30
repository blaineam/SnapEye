//! The operator's own view (the self-view of the front camera, the light preview) shows the newest
//! picture the camera made, however long the recording's pictures are held to meet the sound.
//!
//! A virtual clock feeds the engine camera pictures that carry the moment they were captured in
//! their pixels, ticks it the way the host does, and reads what the operator's view and the
//! program (what the recording gets) show: the age of a picture is the tick's time less the time
//! it was captured. The program keeps the hold (the recording needs the sound and picture
//! aligned: `sync_recorded.rs`); the view must not.
//!
//! Needs a graphics adapter (the engine draws): without one it fails, loudly, unless
//! `STUDIO_ALLOW_NO_GPU=1` is set on purpose.

#![cfg(not(windows))]

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::{gpu_required_for_tests, Frame};

const CANVAS: (u32, u32) = (320, 180);
const VIEW: (u32, u32) = (160, 90);
const PERIOD: u64 = 33_333;
/// The camera's picture reaches the host this long after it was captured.
const CAM_US: u64 = 60_000;

fn project(with_clip: bool) -> Project {
    let mut p = Project::new("t");
    p.canvas.width = CANVAS.0;
    p.canvas.height = CANVAS.1;
    p.fps = Fps::F30;
    let mut layers = vec![Layer::full("cam")];
    p.sources.push(Source {
        id: "cam".into(),
        name: "Camera".into(),
        kind: SourceKind::Camera {
            device: "front".into(),
        },
    });
    if with_clip {
        p.sources.push(Source {
            id: "big".into(),
            name: "Big".into(),
            kind: SourceKind::Camera {
                device: "back".into(),
            },
        });
        // behind the camera: the big picture is on air and uploaded, the camera is on top
        layers.insert(0, Layer::full("big"));
    }
    p.scenes.push(Scene {
        id: "cam".into(),
        name: "cam".into(),
        layers,
    });
    p
}

/// A picture that says when it was captured: red is the picture's number times four.
fn picture(n: u64, arrive: u64) -> Frame {
    Frame::solid(CANVAS.0, CANVAS.1, [(n * 4) as u8, 0, 0, 255], arrive)
}

fn number_at_center(f: &Frame) -> u64 {
    let i = (((f.height / 2) * f.width + f.width / 2) * 4) as usize;
    (f.rgba[i] as f64 / 4.0).round() as u64
}

struct Ages {
    view: Vec<u64>,
    program: Vec<u64>,
}

/// Run `ticks` ticks of 30 a second. `hold_us` is the program's hold (what the host sets while a
/// recording runs), `fresh` whether the operator's view is asked for, `stall` a stretch of the
/// show clock (µs) in which no tick runs, `big` a 1080p picture on air behind the camera.
fn run(hold_us: u64, fresh: bool, stall: Option<(u64, u64)>, big: bool) -> Option<Ages> {
    let gpu = gpu_required_for_tests()?;
    let mut eng = Engine::new(
        Studio::new(project(big)),
        Program::new(gpu, CANVAS.0, CANVAS.1),
    );
    let cam = eng.add_push_source("cam", "Camera");
    let bigh = big.then(|| eng.add_push_source("big", "Big"));
    eng.studio.switch(0, "cam", None, Origin::Manual).unwrap();
    // what the host does every tick (lib.rs, phase 1)
    let set = |e: &mut Engine| {
        e.set_picture_latency(hold_us);
        e.set_fresh_view(fresh.then_some(VIEW));
    };
    set(&mut eng);

    let mut ages = Ages {
        view: vec![],
        program: vec![],
    };
    let mut sent = 0u64;
    let mut t = 0u64;
    while t < 3_000_000 {
        t += PERIOD;
        if stall.is_some_and(|(a, b)| t >= a && t < b) {
            continue;
        }
        // every picture that has reached the host by now arrives (in order, as a camera's do)
        while sent * PERIOD + CAM_US <= t {
            let arrive = sent * PERIOD + CAM_US;
            cam.set_frame_captured(picture(sent % 64, arrive), sent * PERIOD);
            if let Some(b) = &bigh {
                let mut f = Frame::solid(1920, 1080, [40, 40, 40, 255], arrive);
                f.pts = arrive;
                b.set_frame_captured(f, sent * PERIOD);
            }
            sent += 1;
        }
        set(&mut eng);
        let out = eng.tick(t).unwrap();
        // the number is modulo 64; the newest picture's number is known from `sent`
        let age_of = |f: &Frame| {
            let n = number_at_center(f);
            let newest = sent - 1;
            let mut k = newest - newest % 64 + n;
            if k > newest {
                k = k.saturating_sub(64);
            }
            t - k * PERIOD
        };
        if t > 1_000_000 {
            ages.view.push(age_of(out.operator_view()));
            ages.program.push(age_of(&out.live));
        }
    }
    Some(ages)
}

fn worst(v: &[u64]) -> u64 {
    v.iter().copied().max().unwrap_or(0)
}

/// What the view may show at most: the camera's own delay, a tick's wait for the next, one more
/// picture for the tick that was not on time.
const BOUND: u64 = CAM_US + 3 * PERIOD;

#[test]
fn the_self_view_is_the_newest_picture_whatever_the_recording_holds() {
    for hold in [0u64, 150_000, 400_000, 700_000] {
        let Some(a) = run(hold, true, None, false) else {
            return;
        };
        eprintln!(
            "hold {hold} us: view worst {} us, program worst {} us",
            worst(&a.view),
            worst(&a.program)
        );
        assert!(
            worst(&a.view) <= BOUND,
            "hold {hold}: the view showed a picture {} us old",
            worst(&a.view)
        );
        if hold > 0 {
            // the recording keeps its alignment: the program shows pictures `hold` after capture
            let best = a.program.iter().copied().min().unwrap();
            assert!(
                best + PERIOD >= hold,
                "hold {hold}: the program stopped being held ({best} us)"
            );
        }
    }
}

#[test]
fn without_the_fresh_view_the_picture_is_late_by_the_hold() {
    // What the owner saw: the view was made of the held program.
    let Some(a) = run(400_000, false, None, false) else {
        return;
    };
    assert!(
        worst(&a.view) > 400_000 - PERIOD,
        "expected the held picture, got {} us",
        worst(&a.view)
    );
}

#[test]
fn a_stalled_tick_does_not_leave_the_view_behind_the_pictures_that_arrived() {
    let Some(a) = run(400_000, true, Some((1_500_000, 2_000_000)), false) else {
        return;
    };
    assert!(
        worst(&a.view) <= BOUND,
        "after a stall the view showed a picture {} us old",
        worst(&a.view)
    );
}

#[test]
fn a_big_picture_on_air_does_not_delay_the_camera_in_the_view() {
    let Some(a) = run(400_000, true, None, true) else {
        return;
    };
    assert!(
        worst(&a.view) <= BOUND,
        "with a big picture on air the view showed a picture {} us old",
        worst(&a.view)
    );
}
