//! A headless Studio for the guest end-to-end test: invites one guest, reads the answer code, and
//! reports the green room (the guest's name and a preview) and, after admitting them, whether the
//! program shows their picture and the mixer hears them.
//! Prints `OFFER=<code>`, `ACCEPTED`, `GREEN name=<name> thumb=<bool>`, then
//! `RESULT scene=<bool> program_varies=<bool> meter_db=<number> muted_ok=<bool>`.
use serde_json::{json, Value};
use std::io::BufRead;
use std::time::{Duration, Instant};
use studio_host::{handle, HostConfig, StudioState};

fn items(r: &Value) -> Vec<Value> {
    r["state"]["items"].as_array().cloned().unwrap_or_default()
}

fn guest(r: &Value) -> Option<Value> {
    items(r)
        .iter()
        .find(|i| i["kind"] == "guests")
        .and_then(|g| g["guests"][0].as_object().cloned())
        .map(Value::Object)
}

fn main() {
    let s = StudioState::new(HostConfig {
        phone_bind: "127.0.0.1:0".into(),
        ..HostConfig::default()
    });
    let st = handle(&s, &json!({"op": "state"}));
    if st["state"]["preview"]["video"].is_null() {
        println!("NO_ADAPTER");
        return;
    }
    let r = handle(&s, &json!({"op": "press", "id": "guest_invite"}));
    let offer = guest(&r)
        .and_then(|g| g["offerCode"].as_str().map(str::to_owned))
        .expect("an invite");
    println!("OFFER={offer}");
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .expect("answer");
    let r = handle(
        &s,
        &json!({"op": "press", "id": "guest_answer", "arg": {"id": "guest1", "code": line.trim()}}),
    );
    if r["ok"] != true {
        println!("ERR={r}");
        std::process::exit(2);
    }
    println!("ACCEPTED");
    let t = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let r = handle(&s, &json!({"op": "state"}));
        if let Some(g) = guest(&r) {
            if g["state"] == "green_room" && g["thumb"].is_string() {
                println!(
                    "GREEN name={} thumb=true",
                    g["name"].as_str().unwrap_or("").replace(' ', "_")
                );
                break;
            }
        }
        if t.elapsed() > Duration::from_secs(40) {
            println!("RESULT none");
            return;
        }
    }
    handle(
        &s,
        &json!({"op": "press", "id": "guest_admit", "arg": {"id": "guest1"}}),
    );
    let (mut scene, mut varies, mut meter) = (false, false, -100.0f64);
    let end = Instant::now() + Duration::from_secs(25);
    while Instant::now() < end && !(scene && varies && meter > -40.0) {
        std::thread::sleep(Duration::from_millis(250));
        let r = handle(&s, &json!({"op": "state"}));
        for i in items(&r) {
            if i["kind"] == "scene" && i["id"] == "guest1" {
                scene = true;
            }
            if i["kind"] == "channel" && i["id"] == "guest1" {
                meter = meter.max(i["peak_db"].as_f64().unwrap_or(-100.0));
            }
        }
        if scene && !varies {
            handle(
                &s,
                &json!({"op": "press", "id": "guest_preview", "arg": {"id": "guest1"}}),
            );
            handle(
                &s,
                &json!({"op": "press", "id": "guest_take", "arg": {"id": "guest1"}}),
            );
            std::thread::sleep(Duration::from_millis(400));
            if let Some(f) = s.program_frame() {
                let (mut lo, mut hi) = (255u8, 0u8);
                for p in f.rgba.as_chunks::<4>().0.iter().step_by(97) {
                    lo = lo.min(p[1]);
                    hi = hi.max(p[1]);
                }
                varies = hi.saturating_sub(lo) > 40;
            }
        }
    }
    // muted: the meter falls away
    handle(
        &s,
        &json!({"op": "press", "id": "guest_mute", "arg": {"id": "guest1", "on": true}}),
    );
    std::thread::sleep(Duration::from_millis(2500));
    let r = handle(&s, &json!({"op": "state"}));
    let muted_db = items(&r)
        .iter()
        .find(|i| i["kind"] == "channel" && i["id"] == "guest1")
        .and_then(|i| i["peak_db"].as_f64())
        .unwrap_or(-100.0);
    println!(
        "RESULT scene={scene} program_varies={varies} meter_db={meter:.1} muted_ok={}",
        muted_db < -50.0
    );
    handle(
        &s,
        &json!({"op": "press", "id": "guest_remove", "arg": {"id": "guest1"}}),
    );
}
