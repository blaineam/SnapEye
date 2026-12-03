#![cfg(feature = "webrtc-stack")]
//! The whole phone flow with no code typed by hand: Studio posts its offer to the mailbox on the
//! remote server, the "phone" fetches it over HTTP and posts its answer, Studio collects the
//! answer and the media flows.
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};
use studio_io::rtcio::{Incoming, PhoneSender, Receiver};

struct Nothing;
impl snapeye_remote::Controller for Nothing {
    fn state(&self) -> Value {
        serde_json::json!({})
    }
    fn press(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

fn call(port: u16, token: &str, method: &str, path: &str, body: &str) -> Value {
    let req = format!("{method} {path} HTTP/1.1\r\nHost: x\r\nCookie: snapeye_remote={token}\r\nX-SnapEye: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    serde_json::from_str(out.split_once("\r\n\r\n").unwrap().1).unwrap_or(Value::Null)
}

#[test]
fn the_answer_comes_back_through_the_mailbox_and_video_flows() {
    let token = snapeye_remote::new_token();
    let remote = snapeye_remote::Remote::start_on(
        SocketAddr::from(([127, 0, 0, 1], 0)),
        &token,
        Arc::new(Nothing),
    )
    .unwrap();
    let (port, mailbox) = (remote.port(), remote.signalling());

    // Studio: make the offer, put it in the mailbox.
    let (studio, offer_code) = Receiver::offer("127.0.0.1:0").unwrap();
    let id = mailbox.post_offer(&offer_code).unwrap();

    // The phone: fetch the offer by id over HTTP, answer, post the answer back.
    let fetched = call(port, &token, "GET", &format!("/api/signal/offer/{id}"), "");
    let (mut phone, answer_code) =
        PhoneSender::answer("127.0.0.1:0", fetched["offer"].as_str().unwrap()).unwrap();
    let posted = call(
        port,
        &token,
        "POST",
        &format!("/api/signal/answer/{id}"),
        &serde_json::json!({"answer": answer_code}).to_string(),
    );
    assert_eq!(posted["ok"], true);

    // Studio: collect the answer.
    let t = Instant::now();
    let answer = loop {
        if let Some(a) = mailbox.answer(&id).unwrap() {
            break a;
        }
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
    };
    studio.accept_answer(&answer).unwrap();
    assert!(phone.wait_connected(Duration::from_secs(15)));
    for i in 0..20u8 {
        let mut au = vec![
            0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 0, 0, 0, 1, 0x68, 0xce, 0, 0, 0, 1, 0x65,
        ];
        au.extend((0..2000).map(|k| (k as u8) | 1 | i));
        phone.send_video(&au, Duration::from_millis(33)).unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
    let t = Instant::now();
    let mut frames = 0;
    while frames < 10 && t.elapsed() < Duration::from_secs(10) {
        if let Some(Incoming::Video { .. }) = studio.next(Duration::from_millis(200)) {
            frames += 1;
        }
    }
    assert!(frames >= 10, "{frames} frames");
    mailbox.close(&id);
    phone.close();
    studio.close();
}
