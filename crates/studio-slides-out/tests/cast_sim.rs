//! A simulated Cast receiver (CASTV2 over TLS) and the exact message flow the sender must produce.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use studio_slides::output::PresentationOutput;
use studio_slides::{Color, Frame};
use studio_slides_out::browser::BrowserServer;
use studio_slides_out::cast::*;
use studio_slides_out::mdns;

#[derive(Default, Clone)]
struct Log {
    /// (namespace, destination, type)
    messages: Arc<Mutex<Vec<(String, String, String)>>>,
    fetched: Arc<Mutex<Vec<Vec<u8>>>>,
    urls: Arc<Mutex<Vec<String>>>,
}

fn http_fetch(url: &str) -> Vec<u8> {
    let rest = url.strip_prefix("http://").unwrap();
    let (hp, path) = rest.split_once('/').unwrap();
    let mut s = TcpStream::connect(hp).unwrap();
    write!(
        s,
        "GET /{path} HTTP/1.1\r\nHost: {hp}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    buf[split..].to_vec()
}

fn tls_server_config() -> Arc<rustls::ServerConfig> {
    let ck = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let cert = ck.cert.der().clone();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(ck.signing_key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Arc::new(
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap(),
    )
}

/// Serve one sender. `reply_load` false makes LOAD fail, for the error path.
fn spawn_receiver(log: Log, reply_load: bool) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let cfg = tls_server_config();
    std::thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(cfg).unwrap(), tcp);
        #[allow(clippy::while_let_loop)]
        loop {
            let Ok(m) = read_message(&mut tls) else { break };
            let Payload::Text(t) = &m.payload else {
                continue;
            };
            let v: Value = serde_json::from_str(t).unwrap();
            let ty = v["type"].as_str().unwrap().to_owned();
            log.messages.lock().unwrap().push((
                m.namespace.clone(),
                m.destination.clone(),
                ty.clone(),
            ));
            let reply =
                |ns: &str, src: &str, body: Value| CastMessage::text(src, &m.source, ns, &body);
            match (m.namespace.as_str(), ty.as_str()) {
                (NS_HEARTBEAT, "PING") => write_message(
                    &mut tls,
                    &reply(NS_HEARTBEAT, "receiver-0", json!({"type": "PONG"})),
                )
                .unwrap(),
                (NS_RECEIVER, "LAUNCH") => {
                    assert_eq!(v["appId"], DEFAULT_MEDIA_RECEIVER);
                    // an unrelated status first (home screen), then the app
                    write_message(&mut tls, &reply(NS_RECEIVER, "receiver-0", json!({"type":"RECEIVER_STATUS","requestId":0,"status":{"applications":[]}}))).unwrap();
                    write_message(
                        &mut tls,
                        &reply(NS_HEARTBEAT, "receiver-0", json!({"type": "PING"})),
                    )
                    .unwrap();
                    write_message(&mut tls, &reply(NS_RECEIVER, "receiver-0", json!({"type":"RECEIVER_STATUS","requestId":v["requestId"],"status":{"applications":[{"appId":DEFAULT_MEDIA_RECEIVER,"transportId":"web-7","sessionId":"sess-9"}]}}))).unwrap();
                }
                (NS_MEDIA, "LOAD") => {
                    assert_eq!(v["sessionId"], "sess-9");
                    assert_eq!(v["media"]["contentType"], "image/png");
                    let url = v["media"]["contentId"].as_str().unwrap().to_owned();
                    if reply_load {
                        log.fetched.lock().unwrap().push(http_fetch(&url));
                        log.urls.lock().unwrap().push(url);
                        write_message(&mut tls, &reply(NS_MEDIA, "web-7", json!({"type":"MEDIA_STATUS","requestId":v["requestId"],"status":[{"playerState":"PLAYING"}]}))).unwrap();
                    } else {
                        write_message(&mut tls, &reply(NS_MEDIA, "web-7", json!({"type":"LOAD_FAILED","requestId":v["requestId"],"reason":"MEDIA_UNSUPPORTED"}))).unwrap();
                    }
                }
                (NS_CONNECTION, "CLOSE") if m.destination == "receiver-0" => break,
                _ => {}
            }
        }
    });
    addr
}

#[test]
fn protobuf_messages_round_trip_and_reject_garbage() {
    let m = CastMessage::text(
        "sender-0",
        "receiver-0",
        NS_CONNECTION,
        &json!({"type": "CONNECT"}),
    );
    assert_eq!(CastMessage::decode(&m.encode()).unwrap(), m);
    // known-good bytes: field 1 = 0, 2 = "a", 3 = "b", 4 = "c", 5 = 0, 6 = "{}"
    let bytes = [
        0x08, 0, 0x12, 1, b'a', 0x1A, 1, b'b', 0x22, 1, b'c', 0x28, 0, 0x32, 2, b'{', b'}',
    ];
    assert!(m.encode().len() > 20);
    let d = CastMessage::decode(&bytes).unwrap();
    assert_eq!(
        (
            d.source.as_str(),
            d.destination.as_str(),
            d.namespace.as_str(),
            d.payload
        ),
        ("a", "b", "c", Payload::Text("{}".into()))
    );
    let bin = CastMessage {
        source: "a".into(),
        destination: "b".into(),
        namespace: "c".into(),
        payload: Payload::Binary(vec![0, 255, 7]),
    };
    assert_eq!(CastMessage::decode(&bin.encode()).unwrap(), bin);
    assert!(
        CastMessage::decode(&[0x12, 50, 1]).is_err(),
        "length beyond the message"
    );
    assert!(CastMessage::decode(&[0x80]).is_err(), "truncated varint");
    let mut framed = Vec::new();
    write_message(&mut framed, &m).unwrap();
    assert_eq!(&framed[..4], &(framed.len() as u32 - 4).to_be_bytes());
    assert_eq!(read_message(&mut std::io::Cursor::new(framed)).unwrap(), m);
    assert!(
        read_message(&mut std::io::Cursor::new(vec![0xFF, 0xFF, 0xFF, 0xFF])).is_err(),
        "huge frame refused"
    );
}

#[test]
fn exact_message_flow_and_image_delivery_over_tls() {
    let log = Log::default();
    let addr = spawn_receiver(log.clone(), true);
    let pics = BrowserServer::start_on("127.0.0.1:0".parse().unwrap(), "tok").unwrap();
    let mut pic = pics.output("cast", (64, 36));
    let frame = Frame::solid(64, 36, Color::rgb(9, 99, 199));
    // the picture exists before the TV asks for it
    studio_slides::output::PresentationOutput::present(&mut pic, &frame, 1).unwrap();

    let tls = connect_tls(addr, Duration::from_secs(10)).unwrap();
    let mut session = CastSession::open(tls).unwrap();
    assert_eq!(
        (session.transport_id.as_str(), session.session_id.as_str()),
        ("web-7", "sess-9")
    );
    session.heartbeat().unwrap();
    session
        .load_image(&pics.frame_url("127.0.0.1", "cast"), "image/png")
        .unwrap();
    session.close();
    std::thread::sleep(Duration::from_millis(300));

    let got: Vec<(String, String, String)> = log.messages.lock().unwrap().clone();
    let want: Vec<(&str, &str, &str)> = vec![
        (NS_CONNECTION, "receiver-0", "CONNECT"),
        (NS_RECEIVER, "receiver-0", "LAUNCH"),
        // the receiver's own PING during launch is answered with a PONG, which it records too
        (NS_HEARTBEAT, "receiver-0", "PONG"),
        (NS_CONNECTION, "web-7", "CONNECT"),
        (NS_HEARTBEAT, "receiver-0", "PING"),
        (NS_MEDIA, "web-7", "LOAD"),
        (NS_CONNECTION, "web-7", "CLOSE"),
        (NS_CONNECTION, "receiver-0", "CLOSE"),
    ];
    let want: Vec<(String, String, String)> = want
        .into_iter()
        .map(|(a, b, c)| (a.into(), b.into(), c.into()))
        .collect();
    assert_eq!(got, want, "the sender's exact CASTV2 conversation");
    let fetched = log.fetched.lock().unwrap();
    assert_eq!(fetched.len(), 1);
    assert_eq!(
        Frame::from_png(&fetched[0]).unwrap(),
        frame,
        "the TV received exactly the slide picture"
    );
}

#[test]
fn cast_output_sends_the_newest_slide_and_reports_a_refusing_tv() {
    let log = Log::default();
    let addr = spawn_receiver(log.clone(), true);
    let pics = BrowserServer::start_on("127.0.0.1:0".parse().unwrap(), "tok").unwrap();
    let session = CastSession::open(connect_tls(addr, Duration::from_secs(10)).unwrap()).unwrap();
    let mut out = CastOutput::start(
        "Living room",
        session,
        pics.output("cast", (64, 36)),
        pics.frame_url("127.0.0.1", "cast"),
    );
    assert_eq!(out.label(), "Chromecast Living room");
    let a = Frame::solid(64, 36, Color::rgb(200, 0, 0));
    let b = Frame::solid(64, 36, Color::rgb(0, 200, 0));
    out.present(&a, 1).unwrap();
    out.present(&b, 2).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while log
        .fetched
        .lock()
        .unwrap()
        .last()
        .map(|f| Frame::from_png(f))
        != Some(Some(b.clone()))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "TV never showed the newest slide"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // the TV fetches the picture before the sender has read the LOAD reply and counted it
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while out.loaded() < 1 {
        assert!(
            std::time::Instant::now() < deadline,
            "sender never counted a loaded slide"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        log.urls.lock().unwrap().iter().all(|u| u.contains("&n=")),
        "cache-busting number on every URL"
    );
    drop(out);

    // a TV that refuses the picture is reported on the next change, not hidden
    let log2 = Log::default();
    let addr2 = spawn_receiver(log2, false);
    let session = CastSession::open(connect_tls(addr2, Duration::from_secs(10)).unwrap()).unwrap();
    let mut bad = CastOutput::start(
        "Den",
        session,
        pics.output("cast2", (64, 36)),
        pics.frame_url("127.0.0.1", "cast2"),
    );
    bad.present(&a, 1).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match bad.present(&a, 2) {
            Err(e) => {
                assert!(e.to_string().contains("MEDIA_UNSUPPORTED"), "{e}");
                break;
            }
            Ok(()) => {
                assert!(std::time::Instant::now() < deadline, "error never surfaced");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[test]
fn mdns_query_and_responses_find_chromecasts() {
    let q = mdns::build_query();
    assert_eq!(&q[4..6], &[0, 1], "one question");
    assert!(q.windows(11).any(|w| w == b"_googlecast"));
    let r = mdns::build_response(
        "Chromecast-abc",
        "abc-host.local",
        "192.168.1.50".parse().unwrap(),
        8009,
        &[
            ("fn", "Living Room TV"),
            ("md", "Chromecast"),
            ("id", "abc123"),
        ],
    );
    let devs = mdns::parse_responses(&[r.clone(), r.clone(), vec![1, 2, 3]]);
    assert_eq!(devs.len(), 1, "duplicates and garbage are ignored");
    assert_eq!(
        (devs[0].name.as_str(), devs[0].model.as_str(), devs[0].port),
        ("Living Room TV", "Chromecast", 8009)
    );
    assert_eq!(devs[0].addr.to_string(), "192.168.1.50");

    // over a real UDP socket: a responder on loopback that answers the query
    let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let target = sock.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        let (n, from) = sock.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], &mdns::build_query()[..]);
        sock.send_to(&r, from).unwrap();
    });
    let found = mdns::discover(target, Duration::from_millis(800)).unwrap();
    assert_eq!(found.len(), 1);
}
