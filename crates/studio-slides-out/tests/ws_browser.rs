use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use studio_slides::output::PresentationOutput;
use studio_slides::{Color, Frame};
use studio_slides_out::browser::*;
use studio_slides_out::ws::*;

#[test]
fn websocket_accept_key_matches_rfc_6455() {
    assert_eq!(
        accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

#[test]
fn frames_round_trip_at_every_length_class() {
    for n in [0usize, 5, 125, 126, 300, 65_535, 65_536, 70_000] {
        let data: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
        let server = encode_frame(Opcode::Binary, &data);
        let (op, got) = read_frame(&mut std::io::Cursor::new(server), 1 << 20).unwrap();
        assert_eq!((op, got), (Opcode::Binary, data.clone()));
        let client = encode_client_frame(Opcode::Text, &data, [1, 2, 3, 4]);
        let (op, got) = read_frame(&mut std::io::Cursor::new(client), 1 << 20).unwrap();
        assert_eq!((op, got), (Opcode::Text, data));
    }
    assert!(
        read_frame(
            &mut std::io::Cursor::new(encode_frame(Opcode::Binary, &[0; 100])),
            50
        )
        .is_err(),
        "oversize refused"
    );
    assert!(
        read_frame(&mut std::io::Cursor::new(vec![0x8F, 0]), 50).is_err(),
        "bad opcode refused"
    );
}

fn http_get(port: u16, path: &str) -> (u16, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let status: u16 = String::from_utf8_lossy(&buf[..12])
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    (status, buf[split..].to_vec())
}

fn ws_connect(port: u16, path: &str) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
    // read the response head byte by byte so no frame bytes are consumed
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut b).unwrap();
        head.push(b[0]);
    }
    let head = String::from_utf8_lossy(&head).to_string();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{head}");
    s
}

fn solid(c: Color) -> Frame {
    Frame::solid(32, 18, c)
}

#[test]
fn page_socket_and_frames_need_the_pairing_token() {
    let srv = BrowserServer::start_on("127.0.0.1:0".parse().unwrap(), "secret-token").unwrap();
    let port = srv.port();
    let mut out = srv.output("main", (32, 18));
    out.present(&solid(Color::rgb(1, 2, 3)), 1).unwrap();
    assert_eq!(http_get(port, "/").0, 401);
    assert_eq!(http_get(port, "/?t=wrong").0, 401);
    assert_eq!(http_get(port, "/frame/main.png").0, 401);
    let (st, body) = http_get(port, "/?t=secret-token&view=main");
    assert_eq!(st, 200);
    let html = String::from_utf8_lossy(&body);
    assert!(html.contains("WebSocket") && html.contains("requestFullscreen"));
    assert!(
        !html.contains("async ") && !html.contains("=>"),
        "page stays ES5 for old TV browsers"
    );
    let (st, png) = http_get(port, "/frame/main.png?t=secret-token");
    assert_eq!(st, 200);
    assert_eq!(Frame::from_png(&png).unwrap(), solid(Color::rgb(1, 2, 3)));
    assert_eq!(http_get(port, "/frame/nope.png?t=secret-token").0, 404);
    assert_eq!(http_get(port, "/ws?t=bad&view=main").0, 401);
    assert_eq!(
        http_get(port, "/ws?t=secret-token&view=main").0,
        400,
        "plain GET is not a socket"
    );
    assert!(srv.url("tv.local", "stage").contains("view=stage"));
    assert_eq!(new_token().len(), 24);
}

#[test]
fn viewers_follow_the_show_and_late_joiners_get_the_current_slide() {
    let srv = BrowserServer::start_on("127.0.0.1:0".parse().unwrap(), "tok").unwrap();
    let port = srv.port();
    let mut out = srv.output("main", (32, 18));
    let mut early = ws_connect(port, "/ws?t=tok&view=main");
    out.present(&solid(Color::rgb(10, 0, 0)), 1).unwrap();
    let (op, data) = read_frame(&mut early, 1 << 20).unwrap();
    assert_eq!(op, Opcode::Binary);
    assert_eq!(Frame::from_png(&data).unwrap(), solid(Color::rgb(10, 0, 0)));
    out.present(&solid(Color::rgb(0, 20, 0)), 2).unwrap();
    assert_eq!(
        Frame::from_png(&read_frame(&mut early, 1 << 20).unwrap().1).unwrap(),
        solid(Color::rgb(0, 20, 0))
    );
    // a viewer who arrives later is shown the current slide at once
    let mut late = ws_connect(port, "/ws?t=tok&view=main");
    assert_eq!(
        Frame::from_png(&read_frame(&mut late, 1 << 20).unwrap().1).unwrap(),
        solid(Color::rgb(0, 20, 0))
    );
    assert_eq!(srv.viewers("main"), 2);
    // another view is independent
    let mut stage = srv.output("stage", (32, 18));
    let mut stage_viewer = ws_connect(port, "/ws?t=tok&view=stage");
    stage.present(&solid(Color::rgb(0, 0, 30)), 1).unwrap();
    assert_eq!(
        Frame::from_png(&read_frame(&mut stage_viewer, 1 << 20).unwrap().1).unwrap(),
        solid(Color::rgb(0, 0, 30))
    );
    // a viewer that stops reading never makes the others wait, and gets the newest slide when it wakes
    let mut slow = ws_connect(port, "/ws?t=tok&view=main");
    for i in 0..20u8 {
        out.present(&solid(Color::rgb(100 + i, 0, 0)), 10 + i as u64)
            .unwrap();
    }
    std::thread::sleep(Duration::from_millis(200));
    let mut last = None;
    slow.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    while let Ok((_, d)) = read_frame(&mut slow, 1 << 20) {
        last = Some(Frame::from_png(&d).unwrap());
    }
    assert_eq!(
        last.unwrap(),
        solid(Color::rgb(119, 0, 0)),
        "newest slide is what the slow viewer ends on"
    );
    drop(early);
}

#[test]
fn slides_in_a_browser_stay_on_this_computer_and_casting_serves_pictures_only() {
    let get = |port: u16, path: &str, host: &str| {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        String::from_utf8_lossy(&out)
            .split_whitespace()
            .nth(1)
            .unwrap_or("")
            .to_owned()
    };
    let here = BrowserServer::start(0, "tok").unwrap();
    let own = format!("127.0.0.1:{}", here.port());
    assert_eq!(get(here.port(), "/?t=tok", &own), "200");
    assert_eq!(get(here.port(), "/?t=tok", "attacker.example"), "404");
    let cast = BrowserServer::start_for_cast("tok").unwrap();
    assert_eq!(
        get(cast.port(), "/?t=tok", "any"),
        "404",
        "no page on the network"
    );
    assert_eq!(get(cast.port(), "/ws?t=tok", "any"), "404");
    assert_eq!(get(cast.port(), "/frame/slides.png?t=wrong", "any"), "401");
}
