//! Capture and monitoring against a real sound server, through the real host: a virtual
//! microphone playing a tone is bound to a mixer channel, unplugged and plugged back, and the
//! monitor is switched on and off while the output it plays to is recorded.
//!
//! Needs PulseAudio or PipeWire's interface to it, with `pactl`, `pacat` and `parec`, and makes
//! and removes its own virtual devices. Runs only with `SNAPEYE_REAL_PULSE=1`
//! (`scripts/ci/linux-studio-audio.sh`), so it never touches a developer's sound system by surprise.

#![cfg(target_os = "linux")]

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use studio_host::{handle, HostConfig, StudioState};

fn pactl(args: &[&str]) -> String {
    let o = Command::new("pactl")
        .args(args)
        .output()
        .expect("pactl runs");
    assert!(
        o.status.success(),
        "pactl {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A loaded module, unloaded when dropped.
struct Module(Option<String>);

impl Module {
    fn load(args: &[&str]) -> Module {
        let mut all = vec!["load-module"];
        all.extend_from_slice(args);
        Module(Some(pactl(&all)))
    }
    fn unload(&mut self) {
        if let Some(id) = self.0.take() {
            pactl(&["unload-module", &id]);
        }
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        if let Some(id) = self.0.take() {
            let _ = Command::new("pactl").args(["unload-module", &id]).status();
        }
    }
}

/// A 440 Hz tone played into a sink until dropped.
struct Tone {
    child: Child,
    stop: Arc<AtomicBool>,
}

impl Tone {
    fn into_sink(sink: &str) -> Tone {
        let mut child = Command::new("pacat")
            .args([
                "--playback",
                &format!("--device={sink}"),
                "--rate=48000",
                "--channels=1",
                "--format=float32le",
                "--raw",
                "--latency-msec=40",
            ])
            .stdin(Stdio::piped())
            .spawn()
            .expect("pacat runs");
        let mut stdin = child.stdin.take().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            let mut n = 0u64;
            while !flag.load(Ordering::SeqCst) {
                let block: Vec<u8> = (n..n + 480)
                    .flat_map(|i| {
                        let t = i as f32 / 48_000.0;
                        (0.25 * (std::f32::consts::TAU * 440.0 * t).sin()).to_le_bytes()
                    })
                    .collect();
                n += 480;
                if stdin.write_all(&block).is_err() {
                    break;
                }
            }
        });
        Tone { child, stop }
    }
}

impl Drop for Tone {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The level in dB of what a sink is playing, over `seconds`.
fn recorded_db(sink: &str, seconds: f32) -> f32 {
    let mut child = Command::new("parec")
        .args([
            &format!("--device={sink}.monitor"),
            "--rate=48000",
            "--channels=1",
            "--format=float32le",
            "--raw",
            "--latency-msec=40",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("parec runs");
    let mut out = child.stdout.take().unwrap();
    let mut data = vec![0u8; (48_000.0 * seconds) as usize * 4];
    // an idle sink's monitor still delivers silence
    out.read_exact(&mut data)
        .expect("the monitor delivers sound");
    let _ = child.kill();
    let _ = child.wait();
    let energy = data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b).powi(2))
        .sum::<f32>()
        / (data.len() / 4) as f32;
    10.0 * energy.max(1e-12).log10()
}

fn state(s: &StudioState) -> Value {
    handle(s, &json!({"op": "state"}))["state"].clone()
}

fn channel(s: &StudioState, id: &str) -> Value {
    state(s)["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "channel" && i["id"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

fn wait_for(what: &str, s: &StudioState, ok: impl Fn(&StudioState) -> bool) {
    let started = Instant::now();
    while !ok(s) {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "timed out waiting for {what}: {}",
            channel(s, "proof")
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("{what}: after {:.1} s", started.elapsed().as_secs_f32());
}

fn level(s: &StudioState) -> f64 {
    channel(s, "proof")["peak_db"].as_f64().unwrap_or(-100.0)
}

fn press(s: &StudioState, request: Value) {
    let r = handle(s, &request);
    assert_eq!(r["ok"], true, "{request} -> {}", r["error"]);
}

#[test]
fn a_bound_input_is_captured_survives_a_replug_and_can_be_monitored() {
    if std::env::var_os("SNAPEYE_REAL_PULSE").is_none() {
        eprintln!("skipped: set SNAPEYE_REAL_PULSE=1 to run against this machine's sound server");
        return;
    }
    let _feed = Module::load(&["module-null-sink", "sink_name=se_proof_feed"]);
    let _phones = Module::load(&["module-null-sink", "sink_name=se_proof_phones"]);
    let mic_args = [
        "module-remap-source",
        "source_name=se_proof_mic",
        "master=se_proof_feed.monitor",
    ];
    let mut mic = Module::load(&mic_args);
    let _tone = Tone::into_sink("se_proof_feed");

    let s = StudioState::new(HostConfig {
        capture_inputs: true,
        monitor_playback: true,
        ..HostConfig::default()
    });
    wait_for("the virtual microphone is listed", &s, |s| {
        state(s)["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "input_device" && i["id"] == "se_proof_mic")
    });
    press(
        &s,
        json!({"op": "press", "id": "channel_add", "arg": {"id": "proof", "name": "Proof",
            "input": {"device": "se_proof_mic", "channels": [1]}}}),
    );

    // 1. capture: the meter moves
    wait_for("the channel hears the tone", &s, |s| level(s) > -40.0);
    assert_eq!(channel(&s, "proof")["device_state"], "ok");

    // 3. unplugged, then plugged back, with nothing redone
    mic.unload();
    wait_for("the input reads missing and goes quiet", &s, |s| {
        channel(s, "proof")["device_state"] == "missing" && level(s) < -60.0
    });
    let _mic_again = Module::load(&mic_args);
    wait_for("the input is back by itself", &s, |s| {
        channel(s, "proof")["device_state"] == "ok" && level(s) > -40.0
    });

    // 2. monitor: silent until switched on, sound while on, silent again when off
    wait_for("the headphones are offered", &s, |s| {
        state(s)["options"].as_array().unwrap().iter().any(|o| {
            o["id"] == "monitor_output"
                && o["choices"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|c| c[0] == "se_proof_phones"))
        })
    });
    press(
        &s,
        json!({"op": "set_option", "id": "monitor_output", "value": "se_proof_phones"}),
    );
    let before = recorded_db("se_proof_phones", 1.0);
    println!("before monitoring: {before:.1} dB");
    assert!(before < -60.0, "monitoring starts off: {before}");
    press(
        &s,
        json!({"op": "set_option", "id": "monitor:proof", "value": true}),
    );
    std::thread::sleep(Duration::from_millis(1500));
    let on = recorded_db("se_proof_phones", 1.0);
    println!("monitoring: {on:.1} dB");
    assert!(on > -30.0, "the monitor is heard: {on}");
    press(
        &s,
        json!({"op": "set_option", "id": "monitor:proof", "value": false}),
    );
    std::thread::sleep(Duration::from_millis(1500));
    let off = recorded_db("se_proof_phones", 1.0);
    println!("monitoring off: {off:.1} dB");
    assert!(off < -60.0, "and silent again: {off}");
    s.stop();
}
