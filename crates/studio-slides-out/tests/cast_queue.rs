//! Low-latency slide changes on Cast: the next slide is queued ahead (the TV fetches it), and the
//! change is one jump message. A simulated receiver that mirrors the documented queue messages; a TV
//! that refuses them gets plain loads. Real TV timing is a manual check.
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use studio_slides::output::{Feed, OutputHub};
use studio_slides::show::{Action, Show};
use studio_slides::*;
use studio_slides_out::browser::BrowserServer;
use studio_slides_out::cast::*;

/// A picture the TV downloaded, and the message that made it.
type Fetch = (String, Vec<u8>);

#[derive(Default, Clone)]
struct Tv {
    /// the pictures on screen, in order (decoded after each change)
    shown: Arc<Mutex<Vec<Vec<u8>>>>,
    /// every picture the TV downloaded, with the type of message that made it
    fetched: Arc<Mutex<Vec<Fetch>>>,
    messages: Arc<Mutex<Vec<String>>>,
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

fn tls_cfg() -> Arc<rustls::ServerConfig> {
    let ck = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(ck.signing_key.serialize_der().into());
    Arc::new(
        rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![ck.cert.der().clone()], key)
        .unwrap(),
    )
}

fn spawn_tv(tv: Tv, refuse_queue: bool) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let cfg = tls_cfg();
    std::thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(cfg).unwrap(), tcp);
        // the queue: (item id, picture the TV already fetched)
        let mut queue: Vec<(u64, Vec<u8>)> = Vec::new();
        let mut next_id = 1u64;
        while let Ok(m) = read_message(&mut tls) {
            let Payload::Text(t) = &m.payload else {
                continue;
            };
            let v: Value = serde_json::from_str(t).unwrap();
            let ty = v["type"].as_str().unwrap_or("").to_owned();
            tv.messages.lock().unwrap().push(ty.clone());
            let say = |tls: &mut rustls::StreamOwned<rustls::ServerConnection, TcpStream>,
                       ns: &str,
                       src: &str,
                       body: Value| {
                write_message(tls, &CastMessage::text(src, &m.source, ns, &body)).unwrap();
            };
            let status = |current: u64| json!({"type":"MEDIA_STATUS","requestId":v["requestId"],"status":[{"mediaSessionId":7,"currentItemId":current,"playerState":"PLAYING"}]});
            match (m.namespace.as_str(), ty.as_str()) {
                (NS_HEARTBEAT, "PING") => {
                    say(&mut tls, NS_HEARTBEAT, "receiver-0", json!({"type":"PONG"}))
                }
                (NS_RECEIVER, "LAUNCH") => say(
                    &mut tls,
                    NS_RECEIVER,
                    "receiver-0",
                    json!({"type":"RECEIVER_STATUS","requestId":v["requestId"],"status":{"applications":[{"appId":DEFAULT_MEDIA_RECEIVER,"transportId":"web-7","sessionId":"sess-9"}]}}),
                ),
                (NS_MEDIA, "LOAD") => {
                    let png = http_fetch(v["media"]["contentId"].as_str().unwrap());
                    tv.fetched
                        .lock()
                        .unwrap()
                        .push(("LOAD".into(), png.clone()));
                    tv.shown.lock().unwrap().push(png);
                    say(
                        &mut tls,
                        NS_MEDIA,
                        "web-7",
                        json!({"type":"MEDIA_STATUS","requestId":v["requestId"],"status":[{"mediaSessionId":7,"playerState":"PLAYING"}]}),
                    );
                }
                (NS_MEDIA, ty) if ty.starts_with("QUEUE_") && refuse_queue => {
                    say(
                        &mut tls,
                        NS_MEDIA,
                        "web-7",
                        json!({"type":"INVALID_REQUEST","requestId":v["requestId"],"reason":"INVALID_COMMAND"}),
                    );
                }
                (NS_MEDIA, "QUEUE_LOAD") => {
                    queue.clear();
                    for it in v["items"].as_array().unwrap() {
                        let png = http_fetch(it["media"]["contentId"].as_str().unwrap());
                        tv.fetched
                            .lock()
                            .unwrap()
                            .push(("QUEUE_LOAD".into(), png.clone()));
                        queue.push((next_id, png));
                        next_id += 1;
                    }
                    tv.shown.lock().unwrap().push(queue[0].1.clone());
                    say(&mut tls, NS_MEDIA, "web-7", status(queue[0].0));
                }
                (NS_MEDIA, "QUEUE_INSERT") => {
                    for it in v["items"].as_array().unwrap() {
                        // the TV downloads it now, without showing it
                        let png = http_fetch(it["media"]["contentId"].as_str().unwrap());
                        tv.fetched
                            .lock()
                            .unwrap()
                            .push(("QUEUE_INSERT".into(), png.clone()));
                        queue.push((next_id, png));
                        next_id += 1;
                    }
                    say(&mut tls, NS_MEDIA, "web-7", status(queue[0].0));
                }
                (NS_MEDIA, "QUEUE_GET_ITEM_IDS") => {
                    let ids: Vec<u64> = queue.iter().map(|q| q.0).collect();
                    say(
                        &mut tls,
                        NS_MEDIA,
                        "web-7",
                        json!({"type":"QUEUE_ITEM_IDS","requestId":v["requestId"],"itemIds":ids}),
                    );
                }
                (NS_MEDIA, "QUEUE_UPDATE") => {
                    let id = v["currentItemId"].as_u64().unwrap();
                    let pic = queue
                        .iter()
                        .find(|q| q.0 == id)
                        .expect("a queued item")
                        .1
                        .clone();
                    tv.shown.lock().unwrap().push(pic);
                    say(&mut tls, NS_MEDIA, "web-7", status(id));
                }
                (NS_MEDIA, "QUEUE_REMOVE") => {
                    let gone: Vec<u64> = v["itemIds"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|x| x.as_u64())
                        .collect();
                    queue.retain(|q| !gone.contains(&q.0));
                    say(
                        &mut tls,
                        NS_MEDIA,
                        "web-7",
                        status(queue.first().map(|q| q.0).unwrap_or(0)),
                    );
                }
                (NS_CONNECTION, "CLOSE") if m.destination == "receiver-0" => break,
                _ => {}
            }
        }
    });
    addr
}

fn wait(mut cond: impl FnMut() -> bool, what: &str) {
    let end = Instant::now() + Duration::from_secs(15);
    while !cond() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn solid_slide(id: &str, c: Color) -> Slide {
    let mut s = Slide::new(id);
    s.background = Background::Solid { color: c };
    s
}

const RED: Color = Color(220, 0, 0, 255);
const GREEN: Color = Color(0, 200, 0, 255);
const BLUE: Color = Color(0, 0, 220, 255);

struct Rig {
    show: Show,
    hub: OutputHub,
    tv: Tv,
    _server: BrowserServer,
}

fn rig(refuse_queue: bool) -> Rig {
    let tv = Tv::default();
    let addr = spawn_tv(tv.clone(), refuse_queue);
    let server = BrowserServer::start_on("127.0.0.1:0".parse().unwrap(), "tok").unwrap();
    let session = CastSession::open(connect_tls(addr, Duration::from_secs(10)).unwrap()).unwrap();
    let out = CastOutput::start_preloading(
        "Hall",
        session,
        server.output("cast", (64, 36)),
        server.frame_url("127.0.0.1", "cast"),
        server.output("cast-next", (64, 36)),
        server.frame_url("127.0.0.1", "cast-next"),
    );
    let mut hub = OutputHub::default();
    hub.add("tv", Feed::Main, Box::new(out));
    let show = Show::from_slides(vec![
        solid_slide("a", RED),
        solid_slide("b", GREEN),
        solid_slide("c", BLUE),
    ]);
    Rig {
        show,
        hub,
        tv,
        _server: server,
    }
}

fn is_colour(png: &[u8], c: Color) -> bool {
    Frame::from_png(png)
        .map(|f| f.px(5, 5) == [c.0, c.1, c.2, 255])
        .unwrap_or(false)
}

#[test]
fn the_next_slide_is_loaded_ahead_and_the_change_is_a_jump() {
    let mut r = rig(false);
    r.show.apply(&Action::Next);
    r.hub.publish(&r.show.snapshot(), 0);
    // slide 1 is up, and the TV downloaded slide 2 before anyone asked for it
    wait(|| r.tv.shown.lock().unwrap().len() == 1, "slide 1 shown");
    wait(
        || {
            r.tv.fetched
                .lock()
                .unwrap()
                .iter()
                .any(|(k, p)| k == "QUEUE_INSERT" && is_colour(p, GREEN))
        },
        "slide 2 downloaded ahead",
    );
    assert!(is_colour(&r.tv.shown.lock().unwrap()[0], RED));
    let fetched_before = r.tv.fetched.lock().unwrap().len();

    r.show.apply(&Action::Next);
    r.hub.publish(&r.show.snapshot(), 0);
    wait(|| r.tv.shown.lock().unwrap().len() == 2, "slide 2 shown");
    assert!(is_colour(&r.tv.shown.lock().unwrap()[1], GREEN));
    let msgs = r.tv.messages.lock().unwrap().clone();
    assert!(
        msgs.contains(&"QUEUE_UPDATE".to_string()),
        "a jump, not a load: {msgs:?}"
    );
    assert_eq!(
        msgs.iter().filter(|m| *m == "LOAD").count(),
        0,
        "no plain loads at all"
    );
    // the change itself downloaded nothing (slide 3 is staged next, which is the only new fetch)
    wait(
        || {
            r.tv.fetched
                .lock()
                .unwrap()
                .iter()
                .any(|(k, p)| k == "QUEUE_INSERT" && is_colour(p, BLUE))
        },
        "slide 3 staged",
    );
    let fetched = r.tv.fetched.lock().unwrap().clone();
    assert_eq!(
        fetched
            .iter()
            .skip(fetched_before)
            .filter(|(_, p)| is_colour(p, GREEN))
            .count(),
        0,
        "slide 2 was not downloaded again when it was shown"
    );
}

#[test]
fn going_somewhere_unexpected_loads_it_fresh_and_a_whole_show_stays_correct() {
    let mut r = rig(false);
    r.show.apply(&Action::Next);
    r.hub.publish(&r.show.snapshot(), 0);
    wait(|| r.tv.shown.lock().unwrap().len() == 1, "first");
    wait(
        || {
            r.tv.fetched
                .lock()
                .unwrap()
                .iter()
                .any(|(k, _)| k == "QUEUE_INSERT")
        },
        "staged",
    );
    // jump straight to the third slide: not what was staged
    r.show.apply(&Action::Goto { index: 2 });
    r.hub.publish(&r.show.snapshot(), 0);
    wait(|| r.tv.shown.lock().unwrap().len() == 2, "third");
    assert!(is_colour(&r.tv.shown.lock().unwrap()[1], BLUE));
    // and back one: the picture is right
    r.show.apply(&Action::Prev);
    r.hub.publish(&r.show.snapshot(), 0);
    wait(|| r.tv.shown.lock().unwrap().len() == 3, "back");
    assert!(is_colour(&r.tv.shown.lock().unwrap()[2], GREEN));
}

#[test]
fn a_tv_that_refuses_the_queue_gets_plain_loads() {
    let mut r = rig(true);
    r.show.apply(&Action::Next);
    r.hub.publish(&r.show.snapshot(), 0);
    wait(|| r.tv.shown.lock().unwrap().len() == 1, "first via LOAD");
    assert!(is_colour(&r.tv.shown.lock().unwrap()[0], RED));
    r.show.apply(&Action::Next);
    r.hub.publish(&r.show.snapshot(), 0);
    wait(|| r.tv.shown.lock().unwrap().len() == 2, "second via LOAD");
    assert!(is_colour(&r.tv.shown.lock().unwrap()[1], GREEN));
    let msgs = r.tv.messages.lock().unwrap().clone();
    assert!(
        msgs.iter().filter(|m| *m == "LOAD").count() >= 2,
        "{msgs:?}"
    );
}
