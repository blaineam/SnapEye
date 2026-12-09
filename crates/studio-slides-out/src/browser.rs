//! The browser output, and the pictures a Chromecast fetches: a tiny web server. A page at
//! `http://127.0.0.1:<port>/?t=<token>&view=main` opens a WebSocket and shows each new slide as a
//! picture (PNG), **for a browser on this computer only** ([`BrowserServer::start`]); for casting,
//! pictures alone are served on the network ([`BrowserServer::start_for_cast`]). Views are `main`,
//! `stage`, `key` or any name the app registers. The token is required for the page, the socket and
//! the frame URLs. Slow viewers always get the newest picture, never a backlog.

use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use studio_slides::output::{OutputError, PresentationOutput};
use studio_slides::Frame;

use crate::ws::{self, Opcode};

const PAGE: &str = include_str!("page.html");
const MAX_VIEWERS_PER_VIEW: usize = 32;

struct Slot {
    state: Mutex<(Option<Arc<Vec<u8>>>, bool)>, // (newest picture not yet sent, closed)
    cv: Condvar,
}

#[derive(Default)]
struct View {
    latest: Option<Arc<Vec<u8>>>,
    clients: Vec<Arc<Slot>>,
}

struct Shared {
    token: String,
    views: Mutex<HashMap<String, View>>,
    frames_only: bool,
    hosts: Option<[String; 2]>,
}

pub struct BrowserServer {
    server: Arc<tiny_http::Server>,
    shared: Arc<Shared>,
    port: u16,
    thread: Option<JoinHandle<()>>,
}

fn token_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

fn query_of(url: &str) -> (String, HashMap<String, String>) {
    let (path, q) = url.split_once('?').unwrap_or((url, ""));
    let mut m = HashMap::new();
    for kv in q.split('&') {
        if let Some((k, v)) = kv.split_once('=') {
            m.insert(k.to_owned(), percent_decode(v));
        }
    }
    (path.to_owned(), m)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        // `get`, not a slice: a multi-byte character after the `%` must not panic.
        if b[i] == b'%' {
            if let Some(v) = s
                .get(i + 1..i + 3)
                .filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn header(name: &str, value: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("static header")
}

pub fn new_token() -> String {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).expect("os randomness");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl BrowserServer {
    /// The slides in a browser **on this computer** (plain HTTP cannot be made safe for a TV on the
    /// network, so it is not offered there). `port` 0 picks a free one.
    pub fn start(port: u16, token: &str) -> std::io::Result<Self> {
        Self::start_on(SocketAddr::from(([127, 0, 0, 1], port)), token)
    }

    /// For a Chromecast, which fetches the pictures itself: on the network, pictures only (no page,
    /// no live connection).
    pub fn start_for_cast(token: &str) -> std::io::Result<Self> {
        Self::serve(SocketAddr::from(([0, 0, 0, 0], 0)), token, true)
    }

    pub fn start_on(addr: SocketAddr, token: &str) -> std::io::Result<Self> {
        Self::serve(addr, token, false)
    }

    fn serve(addr: SocketAddr, token: &str, frames_only: bool) -> std::io::Result<Self> {
        let server = Arc::new(tiny_http::Server::http(addr).map_err(std::io::Error::other)?);
        let port = server
            .server_addr()
            .to_ip()
            .map(|a| a.port())
            .unwrap_or(addr.port());
        let shared = Arc::new(Shared {
            token: token.to_owned(),
            views: Mutex::new(HashMap::new()),
            frames_only,
            // A page that is not for the network answers only to this computer's own names, so a
            // web site cannot point a name of its own here (DNS rebinding).
            hosts: (!frames_only && addr.ip().is_loopback())
                .then(|| [format!("127.0.0.1:{port}"), format!("localhost:{port}")]),
        });
        let (s, sh) = (server.clone(), shared.clone());
        let thread = std::thread::spawn(move || {
            for req in s.incoming_requests() {
                let sh = sh.clone();
                std::thread::spawn(move || handle(req, &sh));
            }
        });
        Ok(BrowserServer {
            server,
            shared,
            port,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.shared.token
    }

    /// The address to type on a TV or scan from a QR code.
    pub fn url(&self, host: &str, view: &str) -> String {
        format!(
            "http://{host}:{}/?t={}&view={view}",
            self.port, self.shared.token
        )
    }

    /// The URL a Cast receiver fetches for the newest picture of a view.
    pub fn frame_url(&self, host: &str, view: &str) -> String {
        format!(
            "http://{host}:{}/frame/{view}.png?t={}",
            self.port, self.shared.token
        )
    }

    pub fn viewers(&self, view: &str) -> usize {
        let mut v = self.shared.views.lock().expect("views");
        v.get_mut(view)
            .map(|v| {
                v.clients
                    .iter()
                    .filter(|c| !c.state.lock().expect("slot").1)
                    .count()
            })
            .unwrap_or(0)
    }

    /// An output that publishes into `view`, rendering at `size`.
    pub fn output(&self, view: &str, size: (u32, u32)) -> BrowserOutput {
        self.shared
            .views
            .lock()
            .expect("views")
            .entry(view.to_owned())
            .or_default();
        BrowserOutput {
            shared: self.shared.clone(),
            view: view.to_owned(),
            size,
        }
    }
}

impl Drop for BrowserServer {
    fn drop(&mut self) {
        self.server.unblock();
        // close every viewer so their threads end
        for v in self.shared.views.lock().expect("views").values() {
            for c in &v.clients {
                let mut st = c.state.lock().expect("slot");
                st.1 = true;
                c.cv.notify_all();
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub struct BrowserOutput {
    shared: Arc<Shared>,
    view: String,
    size: (u32, u32),
}

impl PresentationOutput for BrowserOutput {
    fn label(&self) -> String {
        let n = self
            .shared
            .views
            .lock()
            .expect("views")
            .get(&self.view)
            .map(|v| v.clients.len())
            .unwrap_or(0);
        format!("Browser view \"{}\" ({n} open)", self.view)
    }
    fn size(&self) -> (u32, u32) {
        self.size
    }
    fn present(&mut self, frame: &Frame, _seq: u64) -> Result<(), OutputError> {
        let png = Arc::new(frame.to_png());
        let mut views = self.shared.views.lock().expect("views");
        let v = views.entry(self.view.clone()).or_default();
        v.latest = Some(png.clone());
        v.clients.retain(|c| !c.state.lock().expect("slot").1);
        for c in &v.clients {
            let mut st = c.state.lock().expect("slot");
            st.0 = Some(png.clone());
            c.cv.notify_all();
        }
        Ok(())
    }
}

fn not_found(req: tiny_http::Request) {
    let _ = req.respond(tiny_http::Response::from_string("not found").with_status_code(404));
}

fn handle(req: tiny_http::Request, sh: &Arc<Shared>) {
    let (path, q) = query_of(req.url());
    let wrong_host = sh.hosts.as_ref().is_some_and(|ours| {
        !req.headers()
            .iter()
            .any(|h| h.field.equiv("Host") && ours.iter().any(|o| o == h.value.as_str()))
    });
    if wrong_host || (sh.frames_only && !path.starts_with("/frame/")) {
        return not_found(req);
    }
    let authed = q.get("t").map(|t| token_eq(t, &sh.token)).unwrap_or(false);
    if !authed {
        let _ = req.respond(
            tiny_http::Response::from_string("pairing token missing or wrong")
                .with_status_code(401),
        );
        return;
    }
    let view = q.get("view").cloned().unwrap_or_else(|| "main".into());
    match path.as_str() {
        "/" => {
            let r = tiny_http::Response::from_string(PAGE)
                .with_header(header("Content-Type", "text/html; charset=utf-8"))
                .with_header(header("Cache-Control", "no-store"))
                .with_header(header("Referrer-Policy", "no-referrer"))
                .with_header(header("X-Content-Type-Options", "nosniff"));
            let _ = req.respond(r);
        }
        p if p.starts_with("/frame/") && p.ends_with(".png") => {
            let name = &p["/frame/".len()..p.len() - 4];
            let latest = sh
                .views
                .lock()
                .expect("views")
                .get(name)
                .and_then(|v| v.latest.clone());
            match latest {
                Some(png) => {
                    let r = tiny_http::Response::from_data(png.as_ref().clone())
                        .with_header(header("Content-Type", "image/png"))
                        .with_header(header("Cache-Control", "no-store"))
                        .with_header(header("Access-Control-Allow-Origin", "*"));
                    let _ = req.respond(r);
                }
                None => not_found(req),
            }
        }
        "/ws" => serve_ws(req, sh, &view),
        _ => not_found(req),
    }
}

fn serve_ws(req: tiny_http::Request, sh: &Arc<Shared>, view: &str) {
    let key = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Sec-WebSocket-Key"))
        .map(|h| h.value.as_str().to_owned());
    let upgrade = req
        .headers()
        .iter()
        .any(|h| h.field.equiv("Upgrade") && h.value.as_str().eq_ignore_ascii_case("websocket"));
    let (Some(key), true) = (key, upgrade) else {
        let _ = req.respond(
            tiny_http::Response::from_string("expected a WebSocket").with_status_code(400),
        );
        return;
    };
    let slot = Arc::new(Slot {
        state: Mutex::new((None, false)),
        cv: Condvar::new(),
    });
    {
        let mut views = sh.views.lock().expect("views");
        let Some(v) = views.get_mut(view) else {
            drop(views);
            not_found(req);
            return;
        };
        v.clients.retain(|c| !c.state.lock().expect("slot").1);
        if v.clients.len() >= MAX_VIEWERS_PER_VIEW {
            drop(views);
            let _ = req.respond(
                tiny_http::Response::from_string("too many viewers").with_status_code(503),
            );
            return;
        }
        slot.state.lock().expect("slot").0 = v.latest.clone();
        v.clients.push(slot.clone());
    }
    let resp = tiny_http::Response::new_empty(tiny_http::StatusCode(101))
        .with_header(header("Upgrade", "websocket"))
        .with_header(header("Sec-WebSocket-Accept", &ws::accept_key(&key)));
    let mut stream = req.upgrade("websocket", resp);
    loop {
        let mut st = slot.state.lock().expect("slot");
        if st.1 {
            break;
        }
        if st.0.is_none() {
            let (g, to) = slot
                .cv
                .wait_timeout(st, Duration::from_secs(10))
                .expect("slot");
            st = g;
            if to.timed_out() && st.0.is_none() {
                drop(st);
                if ws::write_frame(&mut stream, Opcode::Ping, b"").is_err() {
                    break;
                }
                continue;
            }
        }
        let next = st.0.take();
        drop(st);
        if let Some(png) = next {
            if ws::write_frame(&mut stream, Opcode::Binary, &png).is_err() {
                break;
            }
        }
    }
    slot.state.lock().expect("slot").1 = true;
    let _ = stream.write_all(&ws::encode_frame(Opcode::Close, b""));
}

#[cfg(test)]
mod percent_tests {
    use super::percent_decode;

    #[test]
    fn decoding_never_panics_on_multibyte_text() {
        assert_eq!(percent_decode("a%41+b"), "aA b");
        assert_eq!(percent_decode("%41"), "A");
        assert_eq!(percent_decode("%aé"), "%aé");
        assert_eq!(percent_decode("%é"), "%é");
        assert_eq!(percent_decode("%+1"), "% 1");
        assert_eq!(percent_decode("%"), "%");
    }
}
