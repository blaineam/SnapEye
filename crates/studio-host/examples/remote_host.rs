//! A headless computer for the phone remote's tests: the real Studio engine with the demo studio,
//! behind the real phone remote server, answering the way the desktop app does (`/api/state` is the
//! computer's own capture buttons; Studio is at `/api/studio`). Prints `PORT=<n>`, then serves until
//! killed. Usage: remote_host <token> <demo-studio folder>
use serde_json::{json, Value};
use snapeye_remote::{Controller, Remote};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use studio_host::{demo, handle, HostConfig, StudioState};

struct Computer(StudioState);

impl Controller for Computer {
    fn state(&self) -> Value {
        json!({"title": "SnapEye", "status": "Ready", "controls": [
            {"id": "screen", "label": "Take a screenshot", "active": false},
            {"id": "record", "label": "Start recording", "active": false}
        ]})
    }
    fn press(&self, id: &str) -> Result<(), String> {
        match id {
            "screen" | "record" => Ok(()),
            other => Err(format!("there is no button called {other}")),
        }
    }
    fn studio(&self, request: &Value) -> Value {
        handle(&self.0, request)
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("a token");
    let dir = args.next().expect("the demo studio folder");
    let studio = StudioState::new(HostConfig::default());
    let pack = demo::Pack::load(Path::new(&dir)).expect("the demo studio");
    let skipped = demo::load(&studio, &pack, &Default::default()).expect("loading it");
    eprintln!("demo studio loaded; skipped: {skipped:?}");
    let remote = Remote::start_on(
        SocketAddr::from(([127, 0, 0, 1], 0)),
        &token,
        Arc::new(Computer(studio)),
    )
    .expect("the remote");
    println!("PORT={}", remote.port());
    loop {
        std::thread::park();
    }
}
