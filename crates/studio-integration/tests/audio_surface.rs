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
