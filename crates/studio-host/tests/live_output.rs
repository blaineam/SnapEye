//! The program's size and rate change while Studio runs (no relaunch); a change during a recording waits and applies when it ends;
//! a size and rate that give no picture fall back to the next lighter one by themselves. One test: the choice is process-wide.

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use studio_host::{handle, HostConfig, StudioState};

fn output(s: &StudioState) -> Value {
    let r = handle(s, &json!({"op": "state"}));
    r["state"]["items"]
        .as_array()
        .and_then(|a| a.iter().find(|i| i["kind"] == "output"))
        .cloned()
        .unwrap_or(Value::Null)
}

fn wait_for(s: &StudioState, what: &str, secs: u64, ok: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let o = output(s);
        if ok(&o) {
            return o;
        }
        assert!(Instant::now() < end, "{what}: last output item {o}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_phase(s: &StudioState, phase: &str) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let r = handle(s, &json!({"op": "state"}));
        if r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "recording" && i["phase"] == phase)
        {
            return;
        }
        assert!(Instant::now() < end, "recording phase {phase}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn size_and_rate_apply_live_wait_for_a_recording_and_fall_back_without_a_picture() {
    let dir = std::env::temp_dir().join(format!("snapeye-live-output-{}", std::process::id()));
    let d2 = dir.clone();
    let s = StudioState::new(HostConfig {
        recordings: Arc::new(move || Ok(d2.clone())),
        ..HostConfig::default()
    });
    let st = handle(&s, &json!({"op": "state"}));
    if st["state"]["preview"]["video"].is_null() {
        eprintln!("skipped: no graphics adapter on this machine");
        return;
    }
    let first = output(&s);
    assert_eq!(
        (
            first["width"].clone(),
            first["height"].clone(),
            first["fps"].clone()
        ),
        (1920.into(), 1080.into(), 30.into())
    );

    // 1. Live: no relaunch, the next turns are at the new size and rate.
    studio_host::set_canvas_override(1280, 720);
    studio_host::set_program_fps(60);
    wait_for(&s, "the new size and rate are taken", 10, |o| {
        o["width"] == 1280 && o["height"] == 720 && o["fps"] == 60
    });

    // 2. A recording started now is made at the new size and rate.
    let r = handle(&s, &json!({"op": "press", "id": "record"}));
    if r["ok"] == false {
        eprintln!("skipped (no encoder): {}", r["error"]);
        return;
    }
    wait_phase(&s, "recording");

    // 3. A change during the recording waits, says why, and the recording is not touched.
    studio_host::set_canvas_override(960, 540);
    std::thread::sleep(Duration::from_millis(500));
    let o = output(&s);
    assert_eq!(
        (o["width"].clone(), o["waiting"].clone()),
        (1280.into(), "a recording is running".into()),
        "{o}"
    );
    let r = handle(&s, &json!({"op": "press", "id": "record"}));
    assert_eq!(r["ok"], true, "{r}");
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("iso.json")).unwrap()).unwrap();
    assert_eq!(
        (
            manifest["canvas_width"].clone(),
            manifest["canvas_height"].clone()
        ),
        (1280.into(), 720.into()),
        "the file has the new size, not the old one"
    );
    assert_eq!(manifest["fps"]["num"], 60, "and the new rate");
    // ... and when it ends the waiting choice is applied by itself.
    wait_for(
        &s,
        "the waiting size is applied when the recording ends",
        15,
        |o| o["width"] == 960 && o["waiting"].is_null(),
    );

    // 4. No picture for three seconds: fall back by itself, say why, and a later choice clears the note.
    studio_host::set_canvas_override(1920, 1080);
    studio_host::set_program_fps(60);
    wait_for(&s, "1080p 60 is taken", 10, |o| {
        o["width"] == 1920 && o["fps"] == 60
    });
    studio_host::test_withhold_pictures(true);
    let o = wait_for(&s, "the watchdog falls back", 8, |o| {
        !o["fallback"].is_null()
    });
    studio_host::test_withhold_pictures(false);
    assert_eq!(
        (
            o["fallback"]["to"]["fps"].clone(),
            o["fallback"]["to"]["width"].clone()
        ),
        (30.into(), 1920.into()),
        "{o}"
    );
    assert!(
        o["fallback"]["reason"]
            .as_str()
            .unwrap()
            .contains("No picture"),
        "{o}"
    );
    assert_eq!(
        studio_host::canvas_override(),
        Some((1920, 1080)),
        "the person's choice is kept, only the engine went lower"
    );
    assert_eq!(studio_host::program_fps(), Some(60));
    // choosing again is a new try
    studio_host::set_program_fps(60);
    wait_for(&s, "a new choice is tried again", 10, |o| {
        o["fallback"].is_null() && o["fps"] == 60
    });

    studio_host::set_canvas_override(0, 0);
    studio_host::set_program_fps(0);
    let _ = std::fs::remove_dir_all(&dir);
}
