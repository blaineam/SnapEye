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

/// The whole chain the app is meant to have: a microphone's samples go through the real audio
/// engine, its meter feeds the autopilot at the *live* time (ahead of the program by the delay),
/// the director cuts, and the compositor shows the speaker's camera.
#[test]
fn a_microphone_through_the_audio_engine_cuts_the_picture() {
    use studio_audio::mixer::{Bus, Channel};
    use studio_audio_rt::engine::Engine as Audio;
    let Some(mut r) = rig() else { return };
    let mut audio = Audio::new(
        48_000,
        vec![
            Channel::new("m1", "Host", "program"),
            Channel::new("m2", "Guest", "program"),
        ],
        vec![Bus::new("program", "Program")],
        "program",
    );
    let delay = secs(6);
    r.pilot.set_auto(true);
    let tone: Vec<f32> = (0..1600).map(|i| 0.3 * (i as f32 * 0.2).sin()).collect();
    let quiet = vec![0.0f32; 1600];
    let mut t: Micros = 0;
    let mut seen_cam1_at = None;
    while t <= secs(14) {
        // 33 ms of audio per frame; the host speaks, the guest is silent.
        audio.process(&[("m1", &tone), ("m2", &quiet)], 1600);
        for m in ["m1", "m2"] {
            let db = audio
                .mixer()
                .channel_levels(m)
                .map_or(-100.0, |l| l.peak_db);
            r.pilot.mic_level(t + delay, m, db);
        }
        let px = centre(&mut r, t);
        if seen_cam1_at.is_none() && near(px, [200, 30, 30, 255]) {
            seen_cam1_at = Some(t);
        }
        t += ms(33);
    }
    let at = seen_cam1_at.expect("the picture never reached the speaker's camera");
    assert!(
        at <= secs(8),
        "camera 1 came up at {at} us, later than the minimum shot plus the pace allow"
    );
    assert!(
        near(centre(&mut r, t), [200, 30, 30, 255]),
        "and it stays there while they speak"
    );
}

/// Record a directed show and take the recording folder's own files to the exports: every source
/// the edit list credits must be a file in the manifest, so the EDL and FCPXML can name them.
#[test]
fn a_directed_recording_exports_with_the_files_it_wrote() {
    use std::collections::BTreeMap;
    use studio_core::edit::EditList;
    use studio_core::fcpxml::{to_fcpxml, FcpxmlOptions, MediaFile};
    use studio_video::record::{MemoryFactory, MemoryStore};
    let Some(mut r) = rig() else { return };
    let dir = std::env::temp_dir().join(format!("studio-int-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for k in 0..300 {
        r.pilot.mic_level(ms(k * 100), "m1", -20.0);
    }
    r.pilot.set_auto(true);
    r.engine.tick(0).unwrap();
    r.engine
        .start_recording(0, &dir, Box::new(MemoryFactory(MemoryStore::default())))
        .unwrap();
    let mut t = 0;
    while t <= secs(12) {
        r.pilot.tick(&mut r.engine.studio, t).unwrap();
        r.engine.tick(t).unwrap();
        t += ms(40);
    }
    let manifest = r.engine.stop_recording(t).unwrap();
    let list =
        EditList::from_json(&std::fs::read_to_string(dir.join(&manifest.edit_list)).unwrap())
            .unwrap();
    assert!(
        list.events
            .iter()
            .any(|e| e.origin == studio_core::Origin::Auto),
        "the director's cuts are in the saved edit list"
    );
    let files: BTreeMap<String, MediaFile> = manifest
        .sources
        .iter()
        .map(|f| {
            (
                f.source.clone(),
                MediaFile {
                    name: f.source.clone(),
                    uri: format!("file://{}/{}", dir.display(), f.file),
                },
            )
        })
        .collect();
    for e in &list.events {
        let s = e.source.as_ref().expect("every scene here has a source");
        assert!(
            files.contains_key(s),
            "the edit list credits '{s}' but the recording wrote no such file: {:?}",
            files.keys()
        );
    }
    let xml = to_fcpxml(
        &list,
        manifest.length_us,
        &FcpxmlOptions {
            name: "Directed".into(),
            width: W,
            height: H,
            media: files,
        },
    );
    assert!(
        xml.contains("<asset-clip") && !xml.contains("<gap"),
        "{xml}"
    );
    let edl = to_cmx3600(&list, manifest.length_us, &EdlOptions::default());
    assert!(edl.contains(" D ") || edl.contains(" C "), "{edl}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A layout switched through the protocol shows up on the real compositor's picture: the content
/// fills the frame, the camera sits in the corner, and the move in between is visible.
#[test]
fn a_layout_switched_over_the_wire_is_drawn_by_the_compositor() {
    use studio_core::layout::LayoutUse;
    let Some(gpu) = gpu_for_tests() else {
        eprintln!("SKIPPED: no GPU adapter on this machine, so the compositor half of this test did not run");
        return;
    };
    let mut p = common::project();
    p.sources.push(studio_core::scene::Source {
        id: "deck".into(),
        name: "deck".into(),
        kind: studio_core::scene::SourceKind::Camera {
            device: "deck".into(),
        },
    });
    p.scenes.push(studio_core::scene::Scene {
        id: "talk".into(),
        name: "Talk".into(),
        layers: vec![studio_core::scene::Layer::full("deck")],
    });
    let slots = [("content", "deck"), ("cam1", "c1")]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    p.scene_layouts.insert(
        "talk".into(),
        LayoutUse {
            layout: "full-content".into(),
            slots,
        },
    );
    let mut engine = Engine::new(Studio::new(p), Program::new(gpu, W, H));
    for (id, rgba) in [
        ("c1", [200, 30, 30, 255]),
        ("deck", [30, 200, 30, 255]),
        ("c2", [30, 30, 200, 255]),
        ("cw", [90, 90, 90, 255]),
        ("cs", [0, 0, 0, 255]),
    ] {
        engine.add_source(id, Box::new(ColorSource::new(W, H, rgba)));
    }
    engine
        .studio
        .switch(0, "talk", None, studio_core::Origin::Manual)
        .unwrap();
    let at = |e: &mut Engine, t: Micros, fx: f32, fy: f32| {
        e.tick(t)
            .unwrap()
            .live
            .pixel((W as f32 * fx) as u32, (H as f32 * fy) as u32)
    };
    assert!(
        near(at(&mut engine, 0, 0.85, 0.91), [30, 200, 30, 255]),
        "content only, the corner is content too"
    );
    let shared = Arc::new(Mutex::new(engine));
    let mut surface = studio_core::Projected::new(
        shared.clone(),
        |e: &Engine| &e.studio,
        |e: &mut Engine| &mut e.studio,
    );
    assert_eq!(
        dispatch(
            &mut surface,
            ms(100),
            &json!({"op": "set_option", "id": "layout_ms", "value": 1000})
        )["ok"],
        true
    );
    assert_eq!(
        dispatch(
            &mut surface,
            ms(100),
            &json!({"op": "press", "id": "layout:pip-br"})
        )["ok"],
        true
    );
    let mut e = shared.lock().unwrap();
    let mid = at(&mut e, ms(600), 0.85, 0.91);
    assert!(
        !near(mid, [30, 200, 30, 255]) && !near(mid, [200, 30, 30, 255]),
        "half way the camera is fading in over the content: {mid:?}"
    );
    assert!(
        near(at(&mut e, secs(2), 0.85, 0.91), [200, 30, 30, 255]),
        "the camera sits in the corner"
    );
    assert!(
        near(at(&mut e, secs(2), 0.4, 0.4), [30, 200, 30, 255]),
        "the content still fills the rest"
    );
}
