//! A remote control for SnapEye (and later Studio) that runs in any browser on the local network:
//! open the link or scan the code on a phone, and the page shows buttons that drive the app.
//!
//! The server knows nothing about SnapEye. The app implements [`Controller`]: it says what the
//! page should show (a list of buttons and some state) and what to do when one is pressed. The
//! same page will drive Studio's cues and switcher.
//!
//! Safety, since this opens a port:
//! - off unless the user turns it on;
//! - every request needs a long random token (a link or code carries it once; the browser then
//!   keeps it in a cookie that only this origin sends);
//! - the page can only press buttons the app lists, never run anything else;
//! - state-changing requests need a custom header, so another website cannot trigger them;
//! - plain HTTP: the token can be read by someone else on the same network. The remote is meant
//!   for a home or venue network you trust.

use serde_json::{json, Value};
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::thread::JoinHandle;
use tiny_http::{Header, Method, Request, Response, StatusCode};

const PAGE: &str = include_str!("page.html");
const COOKIE: &str = "snapeye_remote";
const MAX_BODY: u64 = 4096;

/// What the app provides to the remote.
pub trait Controller: Send + Sync + 'static {
    /// What the page shows. Shape: `{"title": str, "status": str, "controls": [{"id": str,
    /// "label": str, "active": bool}]}`; extra keys are passed through.
    fn state(&self) -> Value;
    /// A button was pressed. `Err` text is shown on the page.
    fn press(&self, id: &str) -> Result<(), String>;
}

/// A running remote. Dropping it stops the server.
pub struct Remote {
    server: Arc<tiny_http::Server>,
    thread: Option<JoinHandle<()>>,
    port: u16,
}

impl Remote {
    /// Listen on every network interface (so a phone can reach it) at `port` (0 picks a free one).
    pub fn start(port: u16, token: &str, controller: Arc<dyn Controller>) -> std::io::Result<Self> {
        Self::start_on(SocketAddr::from(([0, 0, 0, 0], port)), token, controller)
    }

    pub fn start_on(
        addr: SocketAddr,
        token: &str,
        controller: Arc<dyn Controller>,
    ) -> std::io::Result<Self> {
        let server = tiny_http::Server::http(addr).map_err(std::io::Error::other)?;
        let port = server
            .server_addr()
            .to_ip()
            .map(|a| a.port())
            .unwrap_or(addr.port());
        let server = Arc::new(server);
        let (s, token) = (server.clone(), token.to_owned());
        let thread = std::thread::spawn(move || {
            for request in s.incoming_requests() {
                handle(request, &token, controller.as_ref());
            }
        });
        Ok(Self {
            server,
            thread: Some(thread),
            port,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.server.unblock();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A fresh random token: 32 hex characters (128 bits).
pub fn new_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the system random source works");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The address a phone on the same network would use to reach this computer, if there is one.
pub fn lan_ip() -> Option<IpAddr> {
    // Connecting a UDP socket sends nothing; it just asks the OS which interface would be used.
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// The link to open on the phone, with the token in it.
pub fn pairing_url(host: IpAddr, port: u16, token: &str) -> String {
    format!("http://{host}:{port}/?t={token}")
}

/// The link as a QR code (an SVG image), to scan from the phone's camera.
pub fn qr_svg(text: &str) -> Option<String> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    Some(
        code.render::<qrcode::render::svg::Color>()
            .min_dimensions(220, 220)
            .quiet_zone(true)
            .build(),
    )
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("static header is valid")
}

fn constant_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

fn cookie_token(req: &Request) -> Option<String> {
    let h = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Cookie"))?
        .value
        .as_str()
        .to_owned();
    h.split(';')
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_owned())
}

fn query_token(url: &str) -> Option<String> {
    let q = url.split_once('?')?.1;
    q.split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == "t")
        .map(|(_, v)| v.to_owned())
}

fn text(code: u16, body: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(body)
        .with_status_code(StatusCode(code))
        .with_header(header("Content-Type", "text/plain; charset=utf-8"))
        .with_header(header("Cache-Control", "no-store"))
}

fn json_response(code: u16, v: &Value) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(v.to_string())
        .with_status_code(StatusCode(code))
        .with_header(header("Content-Type", "application/json"))
        .with_header(header("Cache-Control", "no-store"))
}

fn handle(mut req: Request, token: &str, controller: &dyn Controller) {
    let url = req.url().to_owned();
    let path = url.split('?').next().unwrap_or("/").to_owned();
    let method = req.method().clone();

    // A link carrying the token: remember it in a cookie and show the clean address.
    if method == Method::Get && path == "/" {
        if let Some(t) = query_token(&url) {
            if constant_eq(&t, token) {
                let r = Response::empty(StatusCode(303))
                    .with_header(header("Location", "/"))
                    .with_header(header(
                        "Set-Cookie",
                        &format!(
                            "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000"
                        ),
                    ))
                    .with_header(header("Cache-Control", "no-store"));
                let _ = req.respond(r);
                return;
            }
        }
    }

    let authed = cookie_token(&req).is_some_and(|c| constant_eq(&c, token));
    if !authed {
        // Never reveal anything, not even that the page exists.
        let msg = "This is the SnapEye remote. Open the link or scan the code shown in SnapEye's settings.";
        let _ = req.respond(text(401, msg));
        return;
    }

    let response = match (&method, path.as_str()) {
        (Method::Get, "/") => Response::from_string(PAGE)
            .with_header(header("Content-Type", "text/html; charset=utf-8"))
            .with_header(header("Cache-Control", "no-store"))
            .with_header(header("X-Content-Type-Options", "nosniff"))
            .with_header(header("Referrer-Policy", "no-referrer"))
            .with_header(header(
                "Content-Security-Policy",
                "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'",
            )),
        (Method::Get, "/api/state") => json_response(200, &controller.state()),
        (Method::Post, "/api/press") => {
            // Another website cannot add this header without the browser asking us first.
            let marked = req.headers().iter().any(|h| h.field.equiv("X-SnapEye"));
            let mut body = String::new();
            let _ = req.as_reader().take(MAX_BODY).read_to_string(&mut body);
            let id = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_owned));
            match (marked, id) {
                (false, _) => text(403, "missing header"),
                (_, None) => text(400, "expected {\"id\": \"...\"}"),
                (_, Some(id)) => match controller.press(&id) {
                    Ok(()) => json_response(200, &json!({"ok": true})),
                    Err(e) => json_response(422, &json!({"ok": false, "error": e})),
                },
            }
        }
        _ => text(404, "not found"),
    };
    let _ = req.respond(response);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::Mutex;

    struct Fake(Mutex<Vec<String>>);
    impl Controller for Fake {
        fn state(&self) -> Value {
            json!({"title": "Fake", "status": "idle", "controls": [{"id": "go", "label": "Go", "active": false}]})
        }
        fn press(&self, id: &str) -> Result<(), String> {
            if id == "go" {
                self.0.lock().unwrap().push(id.to_owned());
                Ok(())
            } else {
                Err(format!("no button {id}"))
            }
        }
    }

    /// One raw HTTP request; returns (status, headers text, body).
    fn http(port: u16, req: &str) -> (u16, String, String) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let (head, body) = out.split_once("\r\n\r\n").unwrap_or((&out, ""));
        let code = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        (code, head.to_owned(), body.to_owned())
    }

    fn get(path: &str, cookie: Option<&str>) -> String {
        let c = cookie
            .map(|c| format!("Cookie: {COOKIE}={c}\r\n"))
            .unwrap_or_default();
        format!("GET {path} HTTP/1.1\r\nHost: x\r\n{c}Connection: close\r\n\r\n")
    }

    fn post(path: &str, cookie: &str, marked: bool, body: &str) -> String {
        let m = if marked { "X-SnapEye: 1\r\n" } else { "" };
        format!(
            "POST {path} HTTP/1.1\r\nHost: x\r\nCookie: {COOKIE}={cookie}\r\n{m}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn start() -> (Remote, Arc<Fake>, String) {
        let fake = Arc::new(Fake(Mutex::new(vec![])));
        let token = new_token();
        let r =
            Remote::start_on(SocketAddr::from(([127, 0, 0, 1], 0)), &token, fake.clone()).unwrap();
        (r, fake, token)
    }

    #[test]
    fn tokens_are_long_and_different() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }

    #[test]
    fn nothing_is_served_without_the_token() {
        let (r, _, token) = start();
        for p in ["/", "/api/state"] {
            assert_eq!(http(r.port(), &get(p, None)).0, 401);
            assert_eq!(http(r.port(), &get(p, Some("wrong"))).0, 401);
        }
        assert_eq!(http(r.port(), &get("/?t=nope", None)).0, 401);
        assert_eq!(
            http(
                r.port(),
                &post("/api/press", "wrong", true, "{\"id\":\"go\"}")
            )
            .0,
            401
        );
        // The token in the address is not enough for the API; it must come as the cookie.
        assert_eq!(
            http(r.port(), &get(&format!("/api/state?t={token}"), None)).0,
            401
        );
    }

    #[test]
    fn the_link_sets_a_cookie_then_the_page_and_state_work() {
        let (r, _, token) = start();
        let (code, head, _) = http(r.port(), &get(&format!("/?t={token}"), None));
        assert_eq!(code, 303);
        assert!(head.contains(&format!("{COOKIE}={token}")));
        assert!(head.contains("HttpOnly") && head.contains("SameSite=Strict"));
        let (code, _, body) = http(r.port(), &get("/", Some(&token)));
        assert_eq!(code, 200);
        assert!(body.contains("<title>SnapEye Remote</title>"));
        let (code, _, body) = http(r.port(), &get("/api/state", Some(&token)));
        assert_eq!(code, 200);
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["title"],
            "Fake"
        );
    }

    #[test]
    fn pressing_a_button_needs_the_header_and_a_known_button() {
        let (r, fake, token) = start();
        let ok = http(
            r.port(),
            &post("/api/press", &token, true, "{\"id\":\"go\"}"),
        );
        assert_eq!(ok.0, 200);
        assert_eq!(fake.0.lock().unwrap().len(), 1);
        // Without the header (what another website could send): refused, nothing happens.
        assert_eq!(
            http(
                r.port(),
                &post("/api/press", &token, false, "{\"id\":\"go\"}")
            )
            .0,
            403
        );
        assert_eq!(fake.0.lock().unwrap().len(), 1);
        let unknown = http(
            r.port(),
            &post("/api/press", &token, true, "{\"id\":\"format-disk\"}"),
        );
        assert_eq!(unknown.0, 422);
        assert!(unknown.2.contains("no button"));
        assert_eq!(
            http(r.port(), &post("/api/press", &token, true, "garbage")).0,
            400
        );
        assert_eq!(fake.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn stops_when_dropped() {
        let (r, _, _) = start();
        let port = r.port();
        drop(r);
        // The listening socket closes a moment after the server thread ends on some systems.
        let mut closed = false;
        for _ in 0..40 {
            if TcpStream::connect(("127.0.0.1", port)).is_err() {
                closed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(closed, "the port was still open two seconds after stopping");
    }

    #[test]
    fn the_pairing_code_is_an_svg_of_the_link() {
        let url = pairing_url(IpAddr::from([192, 168, 1, 20]), 7878, "abc");
        assert_eq!(url, "http://192.168.1.20:7878/?t=abc");
        assert!(qr_svg(&url).unwrap().contains("<svg"));
    }

    #[test]
    fn token_compare_is_exact() {
        assert!(constant_eq("abc", "abc"));
        assert!(!constant_eq("abc", "abd"));
        assert!(!constant_eq("abc", "abcd"));
        assert!(!constant_eq("", "a"));
    }
}
