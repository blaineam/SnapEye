//! A tiny stand-in for the SnapEye app, used by the browser client's tests (web-tests/remote.test.mjs)
//! to check docs/app/engine.js against the real server. Prints `PORT=<n>` once it is listening.
//!
//! usage: fake_controller [TOKEN]   (listens on 127.0.0.1, any free port)
//! Buttons: "record" toggles recording, "fail" always refuses with a message.

use serde_json::{json, Value};
use snapeye_remote::Remote;
use std::net::SocketAddr;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

struct Fake(AtomicBool);

impl snapeye_remote::Controller for Fake {
    fn state(&self) -> Value {
        let live = self.0.load(Ordering::SeqCst);
        json!({
            "title": "SnapEye",
            "status": if live { "Recording 0:01" } else { "Ready" },
            "live": live,
            "controls": [
                {"id": "record", "label": if live { "Stop recording" } else { "Start recording" }, "active": live},
                {"id": "fail", "label": "Always refused", "active": false}
            ]
        })
    }
    fn press(&self, id: &str) -> Result<(), String> {
        match id {
            "record" => {
                self.0.fetch_xor(true, Ordering::SeqCst);
                Ok(())
            }
            _ => Err("That is not available right now.".into()),
        }
    }
}

fn main() {
    let token = std::env::args()
        .nth(1)
        .unwrap_or_else(snapeye_remote::new_token);
    let remote = Remote::start_on(
        SocketAddr::from(([127, 0, 0, 1], 0)),
        &token,
        Arc::new(Fake(AtomicBool::new(false))),
    )
    .expect("listen");
    println!("PORT={}", remote.port());
    // Stay up until the test kills us.
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
