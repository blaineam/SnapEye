//! A headless computer for the phone remote's tests: the real Studio engine with the demo studio,
//! behind the real phone remote server, answering the way the desktop app does (`/api/state` is the
//! computer's own capture buttons; Studio is at `/api/studio`).
//!
//! Usage: `remote_host <demo-studio folder> [state folder]`. It listens on this computer only and
//! prints `PORT=<n>` and `LINK=snapeye://pair?…` (host 127.0.0.1). A waiting phone is allowed at once
//! unless `SNAPEYE_REMOTE_ASK=1`. `SNAPEYE_REMOTE_CODE_SECS=n` makes the codes work for n seconds
//! instead of two minutes (a test that builds for a long time first). Then it takes commands on standard input, one per line:
//! `code` (prints a new `LINK=`), `allow`, `deny`, `pending`, `devices`, `revoke <id>`,
//! `remove-all`, `reset`. Each prints one line.
use serde_json::{json, Value};
use snapeye_remote::{Controller, FileIdentity, Options, Remote};
use std::io::BufRead;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use studio_host::{demo, handle, HostConfig, StudioState};

/// The engine keeps its new project's name ("My show") when the demo studio loads and has no press
/// to rename it, so this host puts the demo production's name on the state it hands out.
struct Computer(StudioState, String);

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
        let mut reply = handle(&self.0, request);
        if let Some(title) = reply.pointer_mut("/state/title") {
            *title = json!(self.1);
        }
        reply
    }
}

fn link(remote: &Remote) {
    let here = Ipv4Addr::LOCALHOST.into();
    let seconds = std::env::var("SNAPEYE_REMOTE_CODE_SECS")
        .ok()
        .and_then(|s| s.parse().ok());
    let code = match seconds {
        Some(s) => remote.pair_code_lasting(here, std::time::Duration::from_secs(s)),
        None => remote.pair_code_for(Some(here)),
    };
    match code {
        Ok(c) => println!("LINK={}", c.link),
        Err(e) => println!("ERROR={e}"),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("the demo studio folder");
    let keep = args.next().map_or_else(
        || std::env::temp_dir().join(format!("snapeye-remote-host-{}", std::process::id())),
        PathBuf::from,
    );
    let studio = StudioState::new(HostConfig::default());
    let pack = demo::Pack::load(Path::new(&dir)).expect("the demo studio");
    let skipped = demo::load(&studio, &pack, &Default::default()).expect("loading it");
    eprintln!("demo studio loaded; skipped: {skipped:?}");
    let name = pack.manifest["name"].as_str().unwrap_or("Open Desk");
    // the pack calls itself "Open Desk (sample production)"
    let name = name.split(" (").next().unwrap_or(name).to_owned();
    let remote = Remote::start(
        Options {
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            devices_file: keep.join("devices.json"),
            identity: Arc::new(FileIdentity(keep.join("identity"))),
            computer_name: "Test computer".into(),
            local_name: None,
        },
        Arc::new(Computer(studio, name)),
    )
    .expect("the remote");
    println!("PORT={}", remote.port());
    link(&remote);
    let remote = Arc::new(remote);
    if std::env::var("SNAPEYE_REMOTE_ASK").as_deref() != Ok("1") {
        let remote = remote.clone();
        std::thread::spawn(move || loop {
            if let Some(p) = remote.pending() {
                remote.answer(&p.number, true);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        });
    }
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        match word {
            "code" => link(&remote),
            "allow" | "deny" => {
                if let Some(p) = remote.pending() {
                    remote.answer(&p.number, word == "allow");
                }
                println!("OK");
            }
            "pending" => println!("PENDING={}", json!(remote.pending())),
            "devices" => println!("DEVICES={}", json!(remote.devices())),
            "revoke" => println!("{:?}", remote.revoke(rest)),
            "remove-all" => println!("{:?}", remote.remove_all()),
            "reset" => println!("{:?}", remote.reset()),
            _ => println!("ERROR=unknown command"),
        }
    }
    // Standard input closed (started in the background): serve until killed.
    loop {
        std::thread::park();
    }
}
