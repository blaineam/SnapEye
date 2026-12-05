//! Adding an IP camera from the Studio page's side: discover, test, add, trust, remove, with a
//! pretend camera (ONVIF and RTSP) and a credential store that can be inspected.
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use studio_core::ui::Surface;
use studio_io::cameras::*;
use studio_io::onvif_server::*;
use studio_io::rtsp_server::*;
use studio_io::secrets::{MemoryStore, SecretStore};

const SPS: [u8; 25] = [
    0x67, 0x42, 0xc0, 0x1f, 0xd9, 0x00, 0x50, 0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10,
    0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83, 0x24, 0x80,
];
const PPS: [u8; 5] = [0x68, 0xcb, 0x83, 0xcb, 0x20];
const PW: &str = "correct-horse-battery";

fn rtsp_camera() -> RtspTestServer {
    let aus = (0..60usize)
        .map(|i| {
            let key = i % 30 == 0;
            let mut au = vec![];
            if key {
                for ps in [&SPS[..], &PPS[..]] {
                    au.extend_from_slice(&[0, 0, 0, 1]);
                    au.extend_from_slice(ps);
                }
            }
            au.extend_from_slice(&[0, 0, 0, 1, if key { 0x65 } else { 0x41 }, 1, 2, 3]);
            (au, key)
        })
        .collect();
    RtspTestServer::start(ServerConfig {
        source: Source::H264 {
            sps: SPS.to_vec(),
            pps: PPS.to_vec(),
            aus,
        },
        fps: 30,
        auth: Some(ServerAuth {
            user: "admin".into(),
            pass: PW.into(),
            digest: true,
        }),
        drop_after: None,
        refuse_tcp: false,
    })
    .unwrap()
}

fn onvif_cfg(rtsp_uri: &str) -> OnvifConfig {
    OnvifConfig {
        user: "admin".into(),
        pass: PW.into(),
        open: false,
        manufacturer: "Acme".into(),
        model: "IPC-9000".into(),
        firmware: "V5.7.1".into(),
        serial: "SN1".into(),
        http_digest: false,
        rtsp_uri: rtsp_uri.into(),
    }
}

fn manager(store: Arc<MemoryStore>) -> CameraManager {
    let mut m = CameraManager::new(store);
    m.options.timeout = Duration::from_secs(3);
    m.options.first_picture = Duration::from_secs(5);
    m.discover_window = Duration::from_millis(400);
    m.background = false; // most tests want the answer when the press returns
    m
}

fn press(m: &mut CameraManager, id: &str, arg: Value) -> Result<(), String> {
    m.press(0, id, Some(&arg)).map_err(|e| e.to_string())
}

fn item(m: &CameraManager, kind: &str) -> Option<Value> {
    m.state().items.into_iter().find(|i| i["kind"] == kind)
}

fn port_of(url: &str) -> String {
    url.split(':')
        .nth(2)
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_owned()
}

#[test]
fn test_then_add_saves_the_login_in_the_store_and_nowhere_else() {
    let rtsp = rtsp_camera();
    let onvif = OnvifTestServer::start(onvif_cfg(&rtsp.url("live")), None).unwrap();
    let store = Arc::new(MemoryStore::default());
    let mut m = manager(store.clone());
    let address = format!("127.0.0.1:{}", port_of(&onvif.url("http")));
    let arg =
        |pw: &str| json!({"address": address, "user": "admin", "password": pw, "name": "Lobby"});

    // Adding before a passing test is refused, and so is adding with a different login.
    assert!(press(&mut m, "ip_add", arg(PW))
        .unwrap_err()
        .contains("Test the connection first"));
    press(&mut m, "ip_test", arg(PW)).unwrap();
    let t = item(&m, "iptest").unwrap();
    assert_eq!(
        (
            t["ok"].clone(),
            t["model"].clone(),
            t["firmware"].clone(),
            t["tls"].clone()
        ),
        (
            json!(true),
            json!("IPC-9000"),
            json!("V5.7.1"),
            json!("none")
        )
    );
    assert!(
        t["latencyMs"].as_u64().is_some(),
        "a whole number of milliseconds (loopback can be 0)"
    );
    assert!(press(&mut m, "ip_add", arg("some-other-password"))
        .unwrap_err()
        .contains("same address and login"));

    press(&mut m, "ip_add", arg(PW)).unwrap();
    let cam = item(&m, "camera").unwrap();
    assert_eq!(
        (
            cam["name"].clone(),
            cam["source"].clone(),
            cam["ip"]["credentialsSaved"].clone(),
            cam["ip"]["model"].clone()
        ),
        (json!("Lobby"), json!("ip"), json!(true), json!("IPC-9000"))
    );
    assert_eq!(cam["ip"]["tls"]["state"], "none");
    assert!(
        item(&m, "iptest").is_none(),
        "the test result is cleared once it was used"
    );

    // The login is in the credential store, under the camera's account...
    let id = cam["id"].as_str().unwrap();
    assert_eq!(
        store.get(&format!("camera/{id}")).unwrap().as_deref(),
        Some(format!("admin:{PW}").as_str())
    );
    assert_eq!(
        m.credentials(id).unwrap().to_stored(),
        format!("admin:{PW}")
    );
    // ... and in no state, saved descriptor, debug output, or error text.
    let everything = format!(
        "{} {:?} {}",
        serde_json::to_string(&m.state()).unwrap(),
        m.descriptors(),
        serde_json::to_string(&m.descriptors()).unwrap()
    );
    assert!(
        !everything.contains(PW),
        "the password leaked: {everything}"
    );

    // Camera control is told where the camera is and which stored login to use, not the password.
    let args = m.cam_add_args(id).unwrap();
    assert_eq!(
        (args["type"].clone(), args["credential_account"].clone()),
        (json!("onvif"), json!(format!("camera/{id}")))
    );
    assert!(
        args["xaddr"]
            .as_str()
            .unwrap()
            .ends_with("/onvif/device_service")
            && !args.to_string().contains(PW)
    );
    assert!(m.cam_add_args("nope").is_none());

    // Removing the camera removes the saved login.
    press(&mut m, "ip_remove", json!({"id": id})).unwrap();
    assert!(item(&m, "camera").is_none());
    assert_eq!(store.get(&format!("camera/{id}")).unwrap(), None);
}

#[test]
fn failures_are_in_words_and_never_contain_the_password() {
    let rtsp = rtsp_camera();
    let onvif = OnvifTestServer::start(onvif_cfg(&rtsp.url("live")), None).unwrap();
    let mut m = manager(Arc::default());
    let address = format!("127.0.0.1:{}", port_of(&onvif.url("http")));

    press(
        &mut m,
        "ip_test",
        json!({"address": address, "user": "admin", "password": "wrong-pw-9999"}),
    )
    .unwrap();
    let t = item(&m, "iptest").unwrap();
    assert_eq!(t["ok"], false);
    let err = t["error"].as_str().unwrap();
    assert!(
        err.contains("user name or password") && !err.contains("wrong-pw-9999"),
        "{err}"
    );

    // Nothing there.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let p = closed.local_addr().unwrap().port();
    drop(closed);
    press(
        &mut m,
        "ip_test",
        json!({"address": format!("127.0.0.1:{p}"), "user": "", "password": ""}),
    )
    .unwrap();
    let err = item(&m, "iptest").unwrap()["error"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(err.contains("Nothing answered"), "{err}");

    // Not an address at all.
    for bad in ["", "not an address!", "ftp://x", "http://", "rtsp://"] {
        press(
            &mut m,
            "ip_test",
            json!({"address": bad, "user": "", "password": ""}),
        )
        .unwrap();
        let err = item(&m, "iptest").unwrap()["error"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(err.contains("not an address I can use"), "{bad}: {err}");
    }
    // A stream address works without ONVIF at all.
    press(
        &mut m,
        "ip_test",
        json!({"address": rtsp.url("live"), "user": "admin", "password": PW}),
    )
    .unwrap();
    let t = item(&m, "iptest").unwrap();
    assert_eq!(t["ok"], true, "{t}");
}

#[test]
fn a_self_signed_camera_must_be_trusted_before_it_is_pinned() {
    let rtsp = rtsp_camera();
    let ck = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).unwrap();
    let der = ck.cert.der().clone();
    let key = rustls::pki_types::PrivateKeyDer::try_from(ck.signing_key.serialize_der()).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der.clone()], key)
        .unwrap();
    let onvif = OnvifTestServer::start(onvif_cfg(&rtsp.url("live")), Some(Arc::new(tls))).unwrap();
    let mut m = manager(Arc::default());
    let address = onvif.url("https");
    let arg = json!({"address": address, "user": "admin", "password": PW, "name": "Chapel"});
    press(&mut m, "ip_test", arg.clone()).unwrap();
    let t = item(&m, "iptest").unwrap();
    assert_eq!(
        (t["ok"].clone(), t["tls"].clone()),
        (json!(true), json!("untrusted")),
        "{t}"
    );
    press(&mut m, "ip_add", arg).unwrap();
    let cam = item(&m, "camera").unwrap();
    let fp = studio_io::tls::fingerprint(&der);
    assert_eq!(
        (
            cam["ip"]["tls"]["state"].clone(),
            cam["ip"]["tls"]["fingerprint"].clone()
        ),
        (json!("needs-trust"), json!(fp))
    );
    assert!(
        m.descriptors()[0].tls_pin.is_none(),
        "nothing is pinned until the user says so"
    );

    let id = cam["id"].as_str().unwrap().to_owned();
    press(&mut m, "ip_trust", json!({"id": id})).unwrap();
    let cam = item(&m, "camera").unwrap();
    assert_eq!(
        (
            cam["ip"]["tls"]["state"].clone(),
            cam["ip"]["tls"]["fingerprint"].clone()
        ),
        (json!("pinned"), json!(fp))
    );
    assert_eq!(m.descriptors()[0].tls_pin.as_deref(), Some(fp.as_str()));
    assert!(press(&mut m, "ip_trust", json!({"id": id}))
        .unwrap_err()
        .contains("already trusted"));
    assert!(press(&mut m, "ip_trust", json!({"id": "nope"})).is_err());
}

#[test]
fn discovery_lists_what_answers_and_hides_cameras_already_added() {
    use std::net::UdpSocket;
    let rtsp = rtsp_camera();
    let onvif = OnvifTestServer::start(onvif_cfg(&rtsp.url("live")), None).unwrap();
    let xaddr = onvif.url("http");
    let s = UdpSocket::bind("127.0.0.1:0").unwrap();
    s.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let ws = s.local_addr().unwrap().to_string();
    let reply = format!("<s:Envelope><s:Body><d:ProbeMatches><d:ProbeMatch><a:EndpointReference><a:Address>urn:uuid:bbbb</a:Address></a:EndpointReference><d:Scopes>onvif://www.onvif.org/name/Hall_Cam</d:Scopes><d:XAddrs>{xaddr}</d:XAddrs></d:ProbeMatch></d:ProbeMatches></s:Body></s:Envelope>");
    std::thread::spawn(move || {
        let mut b = vec![0u8; 65536];
        for _ in 0..100 {
            if let Ok((_, from)) = s.recv_from(&mut b) {
                let _ = s.send_to(reply.as_bytes(), from);
            }
        }
    });
    let silent = || {
        UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string()
    };
    let mut m = manager(Arc::default());
    m.targets = studio_io::discovery::Targets {
        ws,
        ssdp: silent(),
        mdns: silent(),
    };
    press(&mut m, "ip_discover", json!({})).unwrap();
    let d = item(&m, "discovered").unwrap();
    assert_eq!(
        (
            d["name"].clone(),
            d["address"].clone(),
            d["protocol"].clone()
        ),
        (json!("Hall Cam"), json!("127.0.0.1"), json!("onvif"))
    );
    // Adding that camera (by the address the page fills in) removes it from the discovered list.
    let address = format!("127.0.0.1:{}", port_of(&xaddr));
    let arg = json!({"address": address, "user": "admin", "password": PW, "name": "Hall"});
    press(&mut m, "ip_test", arg.clone()).unwrap();
    press(&mut m, "ip_add", arg).unwrap();
    assert!(item(&m, "discovered").is_none(), "{:?}", m.state().items);
}

#[test]
fn in_the_background_the_press_returns_at_once_and_the_page_sees_the_work_and_the_result() {
    let rtsp = rtsp_camera();
    let onvif = OnvifTestServer::start(onvif_cfg(&rtsp.url("live")), None).unwrap();
    let mut m = manager(Arc::default());
    m.background = true;
    let address = format!("127.0.0.1:{}", port_of(&onvif.url("http")));
    let health = m.health_handle();
    let t = std::time::Instant::now();
    press(
        &mut m,
        "ip_test",
        json!({"address": address, "user": "admin", "password": PW}),
    )
    .unwrap();
    assert!(
        t.elapsed() < Duration::from_millis(300),
        "the press must not wait for the test"
    );
    // While it runs: a busy marker, a status line, and a second request is refused politely.
    let s = m.state();
    if s.items.iter().any(|i| i["kind"] == "busy") {
        assert!(s.status.contains("Testing"));
        assert!(press(&mut m, "ip_discover", json!({}))
            .unwrap_err()
            .contains("still working"));
    }
    assert!(m.wait_idle(Duration::from_secs(10)));
    assert_eq!(item(&m, "iptest").unwrap()["ok"], true);
    assert!(item(&m, "busy").is_none());
    // Health reported from another thread shows on the camera item.
    press(
        &mut m,
        "ip_add",
        json!({"address": address, "user": "admin", "password": PW, "name": "X"}),
    )
    .unwrap();
    let id = item(&m, "camera").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(item(&m, "camera").unwrap()["health"]["level"], "offline");
    let h2 = health.clone();
    let id2 = id.clone();
    std::thread::spawn(move || {
        h2.set(
            &id2,
            studio_io::camera_source::Health {
                level: studio_io::camera_source::Level::Good,
                summary: "Steady".into(),
                fps: 29.97,
                kbps: 4000.0,
                loss_percent: 0.0,
                jitter_ms: 1.0,
                added_latency_ms: 2.0,
            },
        );
    })
    .join()
    .unwrap();
    let cam = item(&m, "camera").unwrap();
    assert_eq!(
        (cam["health"]["level"].clone(), cam["online"].clone()),
        (json!("good"), json!(true))
    );
}
