//! A headless Studio for browser end-to-end tests: pairs one phone, then reports what the show
//! got from it. Prints `OFFER=<code>`; reads the answer code from stdin; prints
//! `RESULT picture=<bool> scene=<bool> program_varies=<bool> meter_db=<number>` (or `RESULT none`
//! when nothing arrived in time). Needs a graphics adapter (a software one is fine).
//! Usage: phone_host [seconds to wait, default 20]
use serde_json::{json, Value};
use std::io::BufRead;
use std::time::{Duration, Instant};
use studio_host::{handle, HostConfig, StudioState};

fn items(r: &Value) -> Vec<Value> {
    r["state"]["items"].as_array().cloned().unwrap_or_default()
}

fn main() {
    let secs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let s = StudioState::new(HostConfig {
        phone_bind: "127.0.0.1:0".into(),
        ..HostConfig::default()
    });
    let st = handle(&s, &json!({"op": "state"}));
    if st["state"]["preview"]["video"].is_null() {
        println!("NO_ADAPTER");
        return;
    }
    let r = handle(&s, &json!({"op": "press", "id": "phone_offer"}));
    let offer = items(&r)
        .iter()
        .find(|i| i["kind"] == "phone")
        .and_then(|i| i["offerCode"].as_str().map(str::to_owned))
        .expect("an offer");
    println!("OFFER={offer}");
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .expect("answer");
    let r = handle(
        &s,
        &json!({"op": "press", "id": "phone_answer", "arg": {"code": line.trim()}}),
    );
    if r["ok"] != true {
        println!("ERR={r}");
        std::process::exit(2);
    }
    println!("ACCEPTED");
    let (mut picture, mut scene, mut meter) = (false, false, -100.0f64);
    let mut varies = false;
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end && !(picture && scene && varies && meter > -40.0) {
        std::thread::sleep(Duration::from_millis(250));
        let r = handle(&s, &json!({"op": "state"}));
        for i in items(&r) {
            if i["kind"] == "phone" && i["pictureAgeMs"].is_number() {
                picture = true;
            }
            if i["kind"] == "scene" && i["id"] == "phone" {
                scene = true;
            }
            if i["kind"] == "channel" && i["id"] == "phone" {
                meter = meter.max(i["peak_db"].as_f64().unwrap_or(-100.0));
            }
        }
        if picture && scene && !varies {
            // Put the phone on air and look at the program picture itself.
            handle(&s, &json!({"op": "press", "id": "preview:phone"}));
            handle(&s, &json!({"op": "press", "id": "cut"}));
            std::thread::sleep(Duration::from_millis(400));
            if let Some(f) = s.program_frame() {
                let px = f.rgba.as_chunks::<4>().0.iter();
                let (mut lo, mut hi) = (255u8, 0u8);
                for p in px.step_by(97) {
                    lo = lo.min(p[1]);
                    hi = hi.max(p[1]);
                }
                varies = hi.saturating_sub(lo) > 40;
            }
        }
    }
    if picture || scene || meter > -100.0 {
        println!(
            "RESULT picture={picture} scene={scene} program_varies={varies} meter_db={meter:.1}"
        );
    } else {
        println!("RESULT none");
    }
    handle(&s, &json!({"op": "press", "id": "phone_close"}));
}
