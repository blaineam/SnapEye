//! WASAPI on a real (or virtual) Windows device, through the real host: the inputs are listed, a
//! channel bound to a microphone is opened and its capture callback delivers frames, and the monitor
//! opens an output whose callback asks for sound, then closes cleanly.
//!
//! **Signal is not proven here**: silence from the microphone is accepted, and nothing listens to
//! what the output plays. It catches a device that cannot be opened or a sample format that is not
//! handled. Runs only with `SNAPEYE_REAL_WASAPI=1` (the virtual-audio job of `vcam.yml`).

#![cfg(windows)]

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use studio_host::{handle, HostConfig, StudioState};

fn state(s: &StudioState) -> Value {
    handle(s, &json!({"op": "state"}))["state"].clone()
}

fn inputs(s: &StudioState) -> Vec<Value> {
    state(s)["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "input_device" && i["present"] == true)
        .cloned()
        .collect()
}

fn wait_for(what: &str, s: &StudioState, ok: impl Fn(&StudioState) -> bool) {
    let started = Instant::now();
    while !ok(s) {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "timed out waiting for {what}: {:?} {:?}",
            s.audio_io(),
            inputs(s)
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    println!(
        "{what}: after {:.1} s, {:?}",
        started.elapsed().as_secs_f32(),
        s.audio_io()
    );
}

fn press(s: &StudioState, request: Value) {
    let r = handle(s, &request);
    assert_eq!(r["ok"], true, "{request} -> {}", r["error"]);
}

#[test]
fn wasapi_opens_a_bound_input_and_a_monitor_output() {
    if std::env::var_os("SNAPEYE_REAL_WASAPI").is_none() {
        eprintln!("skipped: set SNAPEYE_REAL_WASAPI=1 to open this machine's devices");
        return;
    }
    let s = StudioState::new(HostConfig {
        capture_inputs: true,
        monitor_playback: true,
        ..HostConfig::default()
    });
    wait_for("an input is listed", &s, |s| !inputs(s).is_empty());
    let list = inputs(&s);
    for d in &list {
        println!("input: {} ({} ch)", d["name"], d["channels"]);
    }
    // the virtual driver's microphone if it is there, else whatever the system calls default
    let mic = list
        .iter()
        .find(|d| d["name"].as_str().is_some_and(|n| n.contains("Virtual")))
        .or_else(|| list.iter().find(|d| d["default"] == true))
        .unwrap_or(&list[0]);
    println!("binding to {}", mic["name"]);
    press(
        &s,
        json!({"op": "press", "id": "channel_add", "arg": {"id": "proof", "name": "Proof",
            "input": {"device": mic["id"], "channels": [1]}}}),
    );
    wait_for("capture delivers a second of frames", &s, |s| {
        s.audio_io().captured_samples >= 48_000
    });

    // the monitor opens only for sound, and a silent microphone has none: a sample channel does
    press(
        &s,
        json!({"op": "press", "id": "channel_add", "arg": {"id": "sample", "name": "Sample", "demo": "music"}}),
    );
    press(
        &s,
        json!({"op": "set_option", "id": "monitor:sample", "value": true}),
    );
    wait_for("the monitor output asks for sound", &s, |s| {
        let io = s.audio_io();
        io.outputs_opened >= 1 && io.output_callbacks >= 10
    });
    press(
        &s,
        json!({"op": "set_option", "id": "monitor:sample", "value": false}),
    );
    wait_for("the monitor output closes", &s, |s| {
        let io = s.audio_io();
        io.outputs_closed == io.outputs_opened
    });
    s.stop();
    println!("NOT PROVEN: that sound is captured from the microphone or heard from the output.");
}
