//! The door as a stranger and as a phone meets it: over real sockets.

use super::*;
use crate::test_client::Client;
use std::io::{Read, Write};
use std::time::Instant;

/// A controller that notes every call that reaches it, and leaks on purpose so scrubbing shows.
#[derive(Default)]
struct Door(Mutex<Vec<Value>>);

impl Controller for Door {
    fn state(&self) -> Value {
        json!({"title": "Door", "status": "Saved to /Users/me/Movies", "controls": []})
    }
    fn press(&self, id: &str) -> Result<(), String> {
        self.0.lock().unwrap().push(json!(id));
        match id {
            "record" => Ok(()),
            "boom" => panic!("press blew up"),
            _ => Err("cannot write /home/me/shot.png".into()),
        }
    }
    fn studio(&self, request: &Value) -> Value {
        self.0.lock().unwrap().push(request.clone());
        json!({"ok": true, "state": {"items": [{"offerCode": "1abc", "path": "/Users/me/a.mp4"}]}})
    }
}

struct Computer {
    remote: Remote,
    door: Arc<Door>,
    dir: PathBuf,
}

impl Computer {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("snapeye-remote-{}", devices::random_hex(8)));
        let door = Arc::new(Door::default());
        let remote = Self::open(&dir, door.clone());
        Self { remote, door, dir }
    }

    fn open(dir: &std::path::Path, door: Arc<Door>) -> Remote {
        Remote::start(
            Options {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
                devices_file: dir.join("devices.json"),
                identity: Arc::new(FileIdentity(dir.join("identity"))),
                computer_name: "Test computer".into(),
                local_name: None,
            },
            door,
        )
        .expect("the remote starts")
    }

    fn code(&self) -> (Client, String) {
        let code = self
            .remote
            .pair_code_for(Some(Ipv4Addr::LOCALHOST.into()))
            .unwrap();
        Client::from_link(&code.link).expect("a link a client reads")
    }

    fn phone(&self) -> Client {
        let (mut c, code) = self.code();
        c.pair(&code, "Pixel", |number| {
            let p = self.remote.pending().expect("the computer is asked");
            assert_eq!((p.name.as_str(), p.number.as_str()), ("Pixel", number));
            self.remote.answer(number, true);
        })
        .expect("allowed");
        c
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const TAKE: &str = r#"{"op":"press","id":"take"}"#;

#[test]
fn a_paired_phone_runs_the_show_and_replies_are_scrubbed() {
    let pc = Computer::new();
    let mut phone = pc.phone();
    let state = phone.request("GET", "/api/state", "").unwrap();
    assert_eq!(state.status, 200);
    assert!(!state.body.contains("/Users/"), "{}", state.body);
    assert_eq!(
        phone
            .request("POST", "/api/press", r#"{"id":"record"}"#)
            .unwrap()
            .status,
        200
    );
    let refused = phone
        .request("POST", "/api/press", r#"{"id":"shot"}"#)
        .unwrap();
    assert_eq!(refused.status, 422);
    assert!(!refused.body.contains("/home/"));
    let mut phone = pc.phone();
    let r = phone.request("POST", "/api/studio", TAKE).unwrap();
    assert_eq!(r.status, 200);
    assert!(
        !r.body.contains("1abc") && !r.body.contains("/Users/"),
        "{}",
        r.body
    );
    let boom = phone
        .request("POST", "/api/press", r#"{"id":"boom"}"#)
        .unwrap();
    assert_eq!(boom.status, 500);
    assert_eq!(
        pc.phone().request("GET", "/api/state", "").unwrap().status,
        200
    );
    // The allow-list still decides: nothing refused reaches the app.
    let before = pc.door.0.lock().unwrap().len();
    let mut phone = pc.phone();
    for body in [
        r#"{"op":"press","id":"source_add","arg":{"id":"s"}}"#,
        r#"{"op":"press","id":"bug_set","arg":{"image":"/tmp/a.png"}}"#,
        r#"{"op":"press","id":"stream_dest_save","arg":{}}"#,
        r#"{"op":"press","id":"plugin_add","arg":{}}"#,
        r#"{"op":"press","id":"keys_set"}"#,
        r#"{"op":"press","id":"guest_invite"}"#,
        r#"{"op":"export_settings"}"#,
    ] {
        let r = phone.request("POST", "/api/studio", body).unwrap();
        assert_eq!(r.status, 422, "{body}");
        assert_eq!(r.json()["code"], "computer_only", "{body}");
    }
    assert_eq!(pc.door.0.lock().unwrap().len(), before);
}

#[test]
fn an_unpaired_caller_learns_nothing() {
    let pc = Computer::new();
    let (probe, _) = pc.code();
    let pin = probe.pin_for_tests();
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, pc.remote.port()));
    let mut seen = Vec::new();
    for (method, path, body, credential) in [
        ("GET", "/api/state", "", None),
        ("POST", "/api/studio", TAKE, Some("nobody.nothing")),
        ("GET", "/", "", None),
        ("GET", "/studio/index.html", "", None),
    ] {
        let mut c = Client::new(addr, &pin);
        c.credential = credential.map(str::to_owned);
        let r = c.request(method, path, body).unwrap();
        seen.push((r.status, r.head, r.body));
    }
    assert!(
        seen.iter()
            .all(|r| r == &seen[0] && r.0 == 401 && r.2.is_empty()),
        "{seen:?}"
    );
    // The fifth failure starts the wait, on every path alike.
    let mut c = Client::new(addr, &pin);
    assert_eq!(c.request("GET", "/api/state", "").unwrap().status, 401);
    let mut c = Client::new(addr, &pin);
    let slowed = c.request("GET", "/api/state", "").unwrap();
    assert_eq!(slowed.status, 429);
    assert!(slowed.head.contains("Retry-After: "));
    assert!(pc.door.0.lock().unwrap().is_empty());
}

#[test]
fn a_good_credential_is_never_slowed_by_other_peoples_failures() {
    let pc = Computer::new();
    let mut phone = pc.phone();
    let (probe, _) = pc.code();
    for _ in 0..8 {
        let mut c = Client::new(
            SocketAddr::from((Ipv4Addr::LOCALHOST, pc.remote.port())),
            &probe.pin_for_tests(),
        );
        let _ = c.request("GET", "/api/state", "");
    }
    assert_eq!(phone.request("GET", "/api/state", "").unwrap().status, 200);
}

#[test]
fn a_phone_with_the_wrong_pin_never_sends_a_byte_of_its_request() {
    let pc = Computer::new();
    let mut phone = pc.phone();
    let credential = phone.credential.clone();
    let mut other = Client::new(
        SocketAddr::from((Ipv4Addr::LOCALHOST, pc.remote.port())),
        &pin_of(b"some other key"),
    );
    other.credential = credential;
    let e = other.request("POST", "/api/studio", TAKE).unwrap_err();
    assert!(e.to_string().contains("wrong pin"), "{e}");
    assert!(pc.door.0.lock().unwrap().is_empty());
    assert_eq!(phone.request("GET", "/api/state", "").unwrap().status, 200);
}

#[test]
fn plain_http_gets_no_service_and_a_browser_is_told_why() {
    let pc = Computer::new();
    let phone = pc.phone();
    let credential = phone.credential.unwrap();
    let send = |request: String| {
        let mut tcp = TcpStream::connect(("127.0.0.1", pc.remote.port())).unwrap();
        tcp.write_all(request.as_bytes()).unwrap();
        let mut out = Vec::new();
        let _ = tcp.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    };
    // Even with a good credential nothing is served.
    let page = send(format!(
        "GET /api/state HTTP/1.1\r\nAuthorization: SnapEye {credential}\r\n\r\n"
    ));
    assert!(page.starts_with("HTTP/1.1 410"), "{page}");
    assert!(
        page.contains("SnapEye app") && !page.contains("Saved to"),
        "{page}"
    );
    let old = send("GET /?t=0123 HTTP/1.1\r\nAccept-Language: ko\r\n\r\n".into());
    assert!(old.contains("브라우저 리모컨"), "{old}");
    let press = send(format!(
        "POST /api/press HTTP/1.1\r\nAuthorization: SnapEye {credential}\r\nContent-Length: 15\r\n\r\n{{\"id\":\"record\"}}"
    ));
    assert!(!press.contains("200") && !press.contains("ok"), "{press}");
    assert!(pc.door.0.lock().unwrap().is_empty());
}

#[test]
fn removing_a_phone_is_at_once_and_only_that_phone() {
    let pc = Computer::new();
    let (mut first, mut second) = (pc.phone(), pc.phone());
    assert_eq!(first.request("GET", "/api/state", "").unwrap().status, 200);
    let devices = pc.remote.devices();
    assert_eq!(devices.len(), 2);
    pc.remote.revoke(&devices[0].id).unwrap();
    // The kept-open connection is cut; a new one is refused.
    let again = first
        .request("GET", "/api/state", "")
        .or_else(|_| first.request("GET", "/api/state", ""))
        .unwrap();
    assert_eq!(again.status, 401);
    assert_eq!(second.request("GET", "/api/state", "").unwrap().status, 200);
    // A phone can also remove itself.
    assert_eq!(
        second.request("DELETE", "/api/device", "").unwrap().status,
        204
    );
    assert_eq!(second.request("GET", "/api/state", "").unwrap().status, 401);
    assert!(pc.remote.devices().is_empty());
}

#[test]
fn deny_a_used_code_and_a_new_code() {
    let pc = Computer::new();
    let (mut c, code) = pc.code();
    let denied = c
        .pair(&code, "Nope", |n| pc.remote.answer(n, false))
        .unwrap_err();
    assert_eq!(denied.json()["status"], "denied");
    let (mut again, _) = pc.code();
    let used = again.pair(&code, "Nope", |_| {}).unwrap_err();
    assert_eq!(used.status, 401);
    assert!(pc.remote.take_reused_warning());
    assert!(pc.remote.devices().is_empty());
    // A new code leaves the phones already paired alone.
    let mut phone = pc.phone();
    let _ = pc.code();
    assert_eq!(phone.request("GET", "/api/state", "").unwrap().status, 200);
}

#[test]
fn pairings_survive_a_restart_and_not_a_reset() {
    let pc = Computer::new();
    let phone = pc.phone();
    let (probe, _) = pc.code();
    let pin = probe.pin_for_tests();
    let door = pc.door.clone();
    let dir = pc.dir.clone();
    let reopened = Computer::open(&dir, door);
    let mut same = Client::new(
        SocketAddr::from((Ipv4Addr::LOCALHOST, reopened.port())),
        &pin,
    );
    same.credential = phone.credential.clone();
    assert_eq!(same.request("GET", "/api/state", "").unwrap().status, 200);
    reopened.reset().unwrap();
    let mut old = Client::new(
        SocketAddr::from((Ipv4Addr::LOCALHOST, reopened.port())),
        &pin,
    );
    old.credential = phone.credential.clone();
    assert!(old.request("GET", "/api/state", "").is_err(), "a new key");
    // A key that cannot be read is said, not replaced.
    std::fs::write(dir.join("identity"), "not a key").unwrap();
    let broken = identity::Identity::open(&FileIdentity(dir.join("identity")), false);
    assert!(broken.err().unwrap().contains("Reset pairing"));
}

#[test]
fn one_address_cannot_hold_the_door_shut() {
    let pc = Computer::new();
    let mut phone = pc.phone();
    assert_eq!(phone.request("GET", "/api/state", "").unwrap().status, 200);
    // Silent connections: past the limit, the oldest silent one is put out for the newest.
    let held: Vec<TcpStream> = (0..40)
        .map(|_| TcpStream::connect(("127.0.0.1", pc.remote.port())).unwrap())
        .collect();
    let started = Instant::now();
    assert_eq!(phone.request("GET", "/api/state", "").unwrap().status, 200);
    let mut another = pc.phone();
    assert_eq!(
        another.request("GET", "/api/state", "").unwrap().status,
        200
    );
    assert!(started.elapsed() < Duration::from_secs(4));
    drop(held);
}

#[test]
fn oversized_and_malformed_requests_close() {
    let pc = Computer::new();
    let mut phone = pc.phone();
    let big = "x".repeat(20_000);
    assert_eq!(
        phone.request("POST", "/api/studio", &big).unwrap().status,
        413
    );
    let chunked = format!(
        "POST /api/studio HTTP/1.1\r\nAuthorization: SnapEye {}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        phone.credential.clone().unwrap()
    );
    assert_eq!(phone.raw(chunked.as_bytes()).unwrap().status, 400);
    assert!(phone
        .raw(format!("GET /api/state HTTP/1.1\r\nX: {big}\r\n\r\n").as_bytes())
        .is_err());
    assert_eq!(phone.request("GET", "/api/state", "").unwrap().status, 200);
}

#[test]
fn a_removed_phone_that_keeps_knocking_can_be_paired_again_at_once() {
    let pc = Computer::new();
    let mut phone = pc.phone();
    pc.remote.revoke(&pc.remote.devices()[0].id).unwrap();
    for _ in 0..8 {
        let _ = phone.request("GET", "/api/state", "");
    }
    let mut again = pc.phone(); // a new code at the computer, from the same address
    assert_eq!(again.request("GET", "/api/state", "").unwrap().status, 200);
}

#[test]
fn a_key_that_has_gone_missing_is_not_quietly_replaced() {
    let pc = Computer::new();
    let _phone = pc.phone();
    std::fs::remove_file(pc.dir.join("identity")).unwrap();
    let again = Remote::start(
        Options {
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            devices_file: pc.dir.join("devices.json"),
            identity: Arc::new(FileIdentity(pc.dir.join("identity"))),
            computer_name: "x".into(),
            local_name: None,
        },
        pc.door.clone(),
    );
    assert!(again.err().unwrap().contains("Reset pairing"));
    assert!(!pc.dir.join("identity").exists());
}
