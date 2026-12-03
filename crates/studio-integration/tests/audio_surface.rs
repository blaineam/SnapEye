//! The mixer inside the real-time audio engine, driven through the protocol.

use serde_json::json;
use studio_audio::mixer::{Bus, Channel};
use studio_audio_rt::engine::Engine;
use studio_core::ui::{dispatch, Surface};

#[test]
fn a_mute_pressed_over_the_wire_silences_the_engines_program_bus() {
    let mut e = Engine::new(
        48_000,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    );
    let x = vec![0.5f32; 480];
    let peak = |e: &mut Engine| {
        for _ in 0..4 {
            e.process(&[("mic1", &x)], 480);
        }
        let o = e.process(&[("mic1", &x)], 480);
        o.program
            .l
            .iter()
            .chain(&o.program.r)
            .fold(0.0f32, |m, v| m.max(v.abs()))
    };
    assert!(peak(&mut e) > 0.3, "the program bus carries the microphone");
    let r = dispatch(e.mixer(), 0, &json!({"op": "press", "id": "mute:mic1"}));
    assert_eq!(r["ok"], true);
    assert_eq!(
        peak(&mut e),
        0.0,
        "and is silent once muted, through the engine's own mixer"
    );
    assert!(e
        .mixer()
        .state()
        .controls
        .iter()
        .any(|c| c.id == "mute:mic1" && c.active));
}

#[test]
fn the_engine_behind_a_lock_is_reachable_through_the_control_door() {
    use std::sync::{Arc, Mutex};
    use studio_core::Projected;
    let engine = Arc::new(Mutex::new(Engine::new(
        48_000,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    )));
    let mut door = Projected::new(
        engine.clone(),
        |e: &Engine| e.mixer_ref(),
        |e: &mut Engine| e.mixer(),
    );
    assert_eq!(
        dispatch(
            &mut door,
            0,
            &json!({"op": "set_option", "id": "gain:mic1", "value": -12})
        )["ok"],
        true
    );
    assert_eq!(
        engine
            .lock()
            .unwrap()
            .mixer()
            .channels()
            .next()
            .unwrap()
            .gain_db,
        -12.0,
        "the engine's own mixer changed"
    );
    assert!(door
        .state()
        .options
        .iter()
        .any(|o| o.id == "gain:mic1" && o.value == json!(-12.0)));
}
