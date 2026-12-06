//! The real remote server answering with a prepared state, for store pictures and demos of the phone app.
//! The state is a JSON file in the shape of `design/STUDIO-PROTOCOL.md` (title, status, live, controls, items).
//! Prints `PORT=<n>` once listening. Listens on 127.0.0.1 (an Android emulator reaches it as 10.0.2.2).
//!
//! usage: demo_host TOKEN STATE.json

use serde_json::Value;
use snapeye_remote::Remote;
use std::net::SocketAddr;
use std::sync::Arc;

struct Demo(Value);

impl snapeye_remote::Controller for Demo {
    fn state(&self) -> Value {
        self.0.clone()
    }
    fn press(&self, _id: &str) -> Result<(), String> {
        Ok(())
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("TOKEN");
    let path = args.next().expect("STATE.json");
    let text = std::fs::read_to_string(&path).expect("read the state file");
    let state: Value = serde_json::from_str(&text).expect("the state file is JSON");
    let remote = Remote::start_on(
        SocketAddr::from(([127, 0, 0, 1], 0)),
        &token,
        Arc::new(Demo(state)),
    )
    .expect("listen");
    println!("PORT={}", remote.port());
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
