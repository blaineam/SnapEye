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
//! - Studio requests pass `studio_core::remote_policy`: a phone runs the show, it does not reach
//!   files, devices, stream keys or settings;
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
    /// A request in Studio's protocol (`design/STUDIO-PROTOCOL.md`): `{"op":"press","id":..,
    /// "arg":..}`, `{"op":"set_option","id":..,"value":..}` or `{"op":"state"}`. Returns the
    /// reply (`{"ok":true,"state":..}` or `{"ok":false,"error":..}`). The default refuses, so
    /// plain controllers are unaffected; Studio's controller answers it.
    fn studio(&self, _request: &Value) -> Value {
        json!({"ok": false, "error": "this remote does not take studio requests"})
    }
}

/// The Studio page and its scripts, served at `/studio/` so a phone or tablet runs the same
/// interface the app shows (see `crates/snapeye-app/ui/studio`).
const STUDIO_FILES: &[(&str, &str, &str)] = &[
    (
        "i18n/i18n.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/i18n.js"),
    ),
    (
        "i18n/en.json",
        "application/json; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/en.json"),
    ),
    (
        "i18n/de.json",
        "application/json; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/de.json"),
    ),
    (
        "i18n/es.json",
        "application/json; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/es.json"),
    ),
    (
        "i18n/fr.json",
        "application/json; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/fr.json"),
    ),
    (
        "i18n/it.json",
        "application/json; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/it.json"),
    ),
    (
        "i18n/ja.json",
        "application/json; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/ja.json"),
    ),
    (
        "i18n/ko.json",
        "application/json; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/ko.json"),
    ),
    (
        "i18n/pt-BR.json",
        "application/json; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/pt-BR.json"),
    ),
    (
        "i18n/zh-Hans.json",
        "application/json; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/i18n/zh-Hans.json"),
    ),
    (
        "index.html",
        "text/html; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/index.html"),
    ),
    (
        "studio.css",
        "text/css; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/studio.css"),
    ),
    (
        "studio.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/studio.js"),
    ),
    (
        "views.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/views.js"),
    ),
    (
        "presentation.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/presentation.js"),
    ),
    (
        "layouts.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/layouts.js"),
    ),
    (
        "support.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/support.js"),
    ),
    (
        "designer.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/designer.js"),
    ),
    (
        "slim.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/slim.js"),
    ),
    (
        "ui-lib.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/ui-lib.js"),
    ),
    (
        "transports.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/transports.js"),
    ),
    (
        "protocol.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/protocol.js"),
    ),
    (
        "follow.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/follow.js"),
    ),
    (
        "phone.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/phone.js"),
    ),
    (
        "media.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/media.js"),
    ),
    (
        "bug.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/bug.js"),
    ),
    (
        "stream.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/stream.js"),
    ),
    (
        "keys.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/keys.js"),
    ),
    (
        "fake-engine.js",
        "text/javascript; charset=utf-8",
        include_str!("../../snapeye-app/ui/studio/fake-engine.js"),
    ),
];

/// A running remote. Dropping it stops the server.
pub struct Remote {
    signalling: Arc<Signalling>,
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
        let signalling = Arc::new(Signalling::default());
        let sig = signalling.clone();
        let thread = std::thread::spawn(move || {
            for request in s.incoming_requests() {
                handle(request, &token, controller.as_ref(), &sig);
            }
        });
        Ok(Self {
            signalling,
            server,
            thread: Some(thread),
            port,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The mailbox phones use to hand their WebRTC answer back (see [`Signalling`]).
    pub fn signalling(&self) -> Arc<Signalling> {
        self.signalling.clone()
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

const MAX_SIGNAL_BODY: u64 = 40_000;
const MAX_CODE: usize = 32_000;
const MAX_SESSIONS: usize = 8;
const SESSION_TTL: std::time::Duration = std::time::Duration::from_secs(600);

struct SignalSession {
    offer: String,
    answer: Option<String>,
    created: std::time::Instant,
}

/// A mailbox for connecting a phone or another browser to Studio without typing a code by hand.
///
/// The computer posts its WebRTC offer (the same short code `docs/app/phone.js` makes) and gets
/// an id; the phone opens the page, fetches the offer by id, and posts its answer code back; the
/// computer collects it. Nothing is stored beyond ten minutes, at most eight sessions at once,
/// and only valid-looking codes are accepted. Every request needs the remote's token like the
/// rest of the server, and changes need the `X-SnapEye` header.
///
/// HTTP: `POST /api/signal/offer {"offer":code}` gives `{"id":..}`; `GET /api/signal/offer/<id>`
/// gives `{"offer":code}`; `POST /api/signal/answer/<id> {"answer":code}`;
/// `GET /api/signal/answer/<id>` gives `{"answer":null|code}`; `DELETE /api/signal/<id>`.
#[derive(Default)]
pub struct Signalling {
    sessions: std::sync::Mutex<std::collections::HashMap<String, SignalSession>>,
}

/// Why the mailbox said no; maps to an HTTP status.
#[derive(Debug, PartialEq, Eq)]
pub enum SignalError {
    BadCode,
    Full,
    NotFound,
    AlreadyAnswered,
}

/// Codes are `0` or `1` followed by URL-safe base64, as phone.js writes them.
pub fn valid_code(code: &str) -> bool {
    code.len() > 1
        && code.len() <= MAX_CODE
        && code.starts_with(['0', '1'])
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Signalling {
    fn sweep(map: &mut std::collections::HashMap<String, SignalSession>) {
        map.retain(|_, s| s.created.elapsed() < SESSION_TTL);
    }

    pub fn post_offer(&self, offer: &str) -> Result<String, SignalError> {
        if !valid_code(offer) {
            return Err(SignalError::BadCode);
        }
        let mut m = self.sessions.lock().unwrap();
        Self::sweep(&mut m);
        if m.len() >= MAX_SESSIONS {
            return Err(SignalError::Full);
        }
        let id = new_token()[..12].to_owned();
        m.insert(
            id.clone(),
            SignalSession {
                offer: offer.to_owned(),
                answer: None,
                created: std::time::Instant::now(),
            },
        );
        Ok(id)
    }

    pub fn offer(&self, id: &str) -> Result<String, SignalError> {
        let mut m = self.sessions.lock().unwrap();
        Self::sweep(&mut m);
        m.get(id)
            .map(|s| s.offer.clone())
            .ok_or(SignalError::NotFound)
    }

    pub fn post_answer(&self, id: &str, answer: &str) -> Result<(), SignalError> {
        if !valid_code(answer) {
            return Err(SignalError::BadCode);
        }
        let mut m = self.sessions.lock().unwrap();
        Self::sweep(&mut m);
        let s = m.get_mut(id).ok_or(SignalError::NotFound)?;
        if s.answer.is_some() {
            return Err(SignalError::AlreadyAnswered);
        }
        s.answer = Some(answer.to_owned());
        Ok(())
    }

    /// The answer if it has arrived (it stays until the session is closed).
    pub fn answer(&self, id: &str) -> Result<Option<String>, SignalError> {
        let mut m = self.sessions.lock().unwrap();
        Self::sweep(&mut m);
        m.get(id)
            .map(|s| s.answer.clone())
            .ok_or(SignalError::NotFound)
    }

    pub fn close(&self, id: &str) {
        self.sessions.lock().unwrap().remove(id);
    }
}

fn signal_route(
    sig: &Signalling,
    method: &Method,
    rest: &str,
    body: &str,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let field = |name: &str| {
        serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|v| v.get(name).and_then(Value::as_str).map(str::to_owned))
    };
    let err = |e: SignalError| match e {
        SignalError::BadCode => json_response(
            400,
            &json!({"ok": false, "error": "that is not a SnapEye code"}),
        ),
        SignalError::Full => json_response(
            429,
            &json!({"ok": false, "error": "too many connections waiting"}),
        ),
        SignalError::NotFound => json_response(
            404,
            &json!({"ok": false, "error": "no such connection (it may have expired)"}),
        ),
        SignalError::AlreadyAnswered => {
            json_response(409, &json!({"ok": false, "error": "already answered"}))
        }
    };
    match (method, rest.split_once('/').unwrap_or((rest, ""))) {
        (Method::Post, ("offer", "")) => match field("offer") {
            None => json_response(
                400,
                &json!({"ok": false, "error": "expected {\"offer\": \"...\"}"}),
            ),
            Some(o) => sig
                .post_offer(&o)
                .map_or_else(err, |id| json_response(200, &json!({"ok": true, "id": id}))),
        },
        (Method::Get, ("offer", id)) => sig
            .offer(id)
            .map_or_else(err, |o| json_response(200, &json!({"offer": o}))),
        (Method::Post, ("answer", id)) => match field("answer") {
            None => json_response(
                400,
                &json!({"ok": false, "error": "expected {\"answer\": \"...\"}"}),
            ),
            Some(a) => sig
                .post_answer(id, &a)
                .map_or_else(err, |()| json_response(200, &json!({"ok": true}))),
        },
        (Method::Get, ("answer", id)) => sig
            .answer(id)
            .map_or_else(err, |a| json_response(200, &json!({"answer": a}))),
        (Method::Delete, (id, "")) => {
            sig.close(id);
            json_response(200, &json!({"ok": true}))
        }
        _ => text(404, "not found"),
    }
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

/// Run what the controller does for one request. A panic in it answers that request with a 500 and
/// is logged to stderr; it must never end the loop that serves every later request.
fn guarded<T>(what: &str, f: impl FnOnce() -> T) -> Result<T, Response<std::io::Cursor<Vec<u8>>>> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_| {
        eprintln!("snapeye-remote: the controller panicked while handling {what}");
        text(500, "the app hit an error handling that request")
    })
}

fn handle(mut req: Request, token: &str, controller: &dyn Controller, signalling: &Signalling) {
    let url = req.url().to_owned();
    let path = url.split('?').next().unwrap_or("/").to_owned();
    let method = req.method().clone();

    // A link carrying the token: remember it in a cookie and show the clean address.
    if method == Method::Get && !path.starts_with("/api/") {
        if let Some(t) = query_token(&url) {
            if constant_eq(&t, token) {
                // Back to the same page with the token removed (other parameters, such as the
                // id of a phone connection, are kept).
                let rest: Vec<&str> = url
                    .split_once('?')
                    .map_or("", |x| x.1)
                    .split('&')
                    .filter(|kv| !kv.starts_with("t="))
                    .collect();
                let loc = if rest.is_empty() {
                    path.clone()
                } else {
                    format!("{path}?{}", rest.join("&"))
                };
                let r = Response::empty(StatusCode(303))
                    .with_header(header("Location", &loc))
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
        (Method::Get, "/api/state") => match guarded("state", || controller.state()) {
            Ok(mut v) => {
                studio_core::remote_policy::scrub(&mut v);
                json_response(200, &v)
            }
            Err(r) => r,
        },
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
                (_, Some(id)) => match guarded("press", || controller.press(&id)) {
                    Ok(Ok(())) => json_response(200, &json!({"ok": true})),
                    Ok(Err(e)) => {
                        let mut v = json!({"ok": false, "error": e});
                        studio_core::remote_policy::scrub(&mut v);
                        json_response(422, &v)
                    }
                    Err(r) => r,
                },
            }
        }
        (Method::Get, p) if p == "/studio" || p.starts_with("/studio/") => {
            let name = p.strip_prefix("/studio/").filter(|n| !n.is_empty()).unwrap_or("index.html");
            match STUDIO_FILES.iter().find(|f| f.0 == name) {
                Some((_, ctype, body)) => Response::from_string(*body)
                    .with_header(header("Content-Type", ctype))
                    .with_header(header("Cache-Control", "no-store"))
                    .with_header(header("X-Content-Type-Options", "nosniff"))
                    .with_header(header("Referrer-Policy", "no-referrer"))
                    .with_header(header(
                        "Content-Security-Policy",
                        "default-src 'none'; style-src 'self' 'unsafe-inline'; script-src 'self'; img-src data:; connect-src 'self'; frame-src http: https:",
                    )),
                None => text(404, "not found"),
            }
        }
        (Method::Post, "/api/studio") => {
            let marked = req.headers().iter().any(|h| h.field.equiv("X-SnapEye"));
            let mut body = String::new();
            let _ = req.as_reader().take(MAX_BODY).read_to_string(&mut body);
            match (marked, serde_json::from_str::<Value>(&body)) {
                (false, _) => text(403, "missing header"),
                (_, Err(_)) => text(400, "expected a JSON request"),
                // What a phone may ask is decided here, before any controller sees it.
                (_, Ok(v)) => match studio_core::remote_policy::refusal(&v) {
                    Some(why) => json_response(422, &studio_core::remote_policy::reply(why)),
                    None => match guarded("studio", || controller.studio(&v)) {
                        Ok(mut reply) => {
                            studio_core::remote_policy::scrub(&mut reply);
                            let code = if reply["ok"] == json!(false) { 422 } else { 200 };
                            json_response(code, &reply)
                        }
                        Err(r) => r,
                    },
                },
            }
        }
        (m, p) if p.starts_with("/api/signal/") => {
            let marked = req.headers().iter().any(|h| h.field.equiv("X-SnapEye"));
            // Reads are safe from other websites (the cookie is SameSite=Strict and the response
            // is not readable cross-origin); anything that changes state needs the header.
            if *m != Method::Get && !marked {
                text(403, "missing header")
            } else {
                let mut body = String::new();
                let _ = req.as_reader().take(MAX_SIGNAL_BODY).read_to_string(&mut body);
                signal_route(signalling, m, &p["/api/signal/".len()..], &body)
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

    /// A controller that panics, to prove the server survives it.
    struct Bomb;
    impl Controller for Bomb {
        fn state(&self) -> Value {
            panic!("state blew up")
        }
        fn press(&self, _: &str) -> Result<(), String> {
            panic!("press blew up")
        }
    }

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
    fn a_panicking_controller_gets_a_500_and_the_server_keeps_answering() {
        let token = new_token();
        let r = Remote::start_on(
            SocketAddr::from(([127, 0, 0, 1], 0)),
            &token,
            Arc::new(Bomb),
        )
        .unwrap();
        for _ in 0..2 {
            assert_eq!(http(r.port(), &get("/api/state", Some(&token))).0, 500);
            let p = post("/api/press", &token, true, "{\"id\":\"go\"}");
            assert_eq!(http(r.port(), &p).0, 500);
        }
        // Still alive and still answering the ordinary routes.
        assert_eq!(http(r.port(), &get("/", Some(&token))).0, 200);
        assert_eq!(http(r.port(), &get("/api/state", Some("wrong"))).0, 401);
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

    fn api(
        port: u16,
        method: &str,
        path: &str,
        cookie: &str,
        marked: bool,
        body: &str,
    ) -> (u16, Value) {
        let m = if marked { "X-SnapEye: 1\r\n" } else { "" };
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: x\r\nCookie: {COOKIE}={cookie}\r\n{m}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (code, _, b) = http(port, &req);
        (code, serde_json::from_str(&b).unwrap_or(Value::Null))
    }

    #[test]
    fn the_phone_hands_its_answer_back_through_the_mailbox() {
        let (r, _, t) = start();
        let p = r.port();
        let (c, v) = api(
            p,
            "POST",
            "/api/signal/offer",
            &t,
            true,
            r#"{"offer":"1AbC-_9"}"#,
        );
        assert_eq!(c, 200);
        let id = v["id"].as_str().unwrap().to_owned();
        let (_, v) = api(p, "GET", &format!("/api/signal/offer/{id}"), &t, false, "");
        assert_eq!(v["offer"], "1AbC-_9");
        let (_, v) = api(p, "GET", &format!("/api/signal/answer/{id}"), &t, false, "");
        assert_eq!(v["answer"], Value::Null);
        let (c, _) = api(
            p,
            "POST",
            &format!("/api/signal/answer/{id}"),
            &t,
            true,
            r#"{"answer":"0xyz"}"#,
        );
        assert_eq!(c, 200);
        // The in-process side sees it without HTTP.
        assert_eq!(r.signalling().answer(&id).unwrap().as_deref(), Some("0xyz"));
        let (_, v) = api(p, "GET", &format!("/api/signal/answer/{id}"), &t, false, "");
        assert_eq!(v["answer"], "0xyz");
        // A second answer does not overwrite the first.
        let (c, _) = api(
            p,
            "POST",
            &format!("/api/signal/answer/{id}"),
            &t,
            true,
            r#"{"answer":"0evil"}"#,
        );
        assert_eq!(c, 409);
        assert_eq!(
            api(p, "DELETE", &format!("/api/signal/{id}"), &t, true, "").0,
            200
        );
        assert_eq!(
            api(p, "GET", &format!("/api/signal/offer/{id}"), &t, false, "").0,
            404
        );
    }

    #[test]
    fn the_mailbox_needs_the_token_the_header_and_a_valid_code() {
        let (r, _, t) = start();
        let p = r.port();
        assert_eq!(
            api(
                p,
                "POST",
                "/api/signal/offer",
                "wrong",
                true,
                r#"{"offer":"1ab"}"#
            )
            .0,
            401
        );
        assert_eq!(
            api(p, "GET", "/api/signal/offer/x", "wrong", false, "").0,
            401
        );
        assert_eq!(
            api(
                p,
                "POST",
                "/api/signal/offer",
                &t,
                false,
                r#"{"offer":"1ab"}"#
            )
            .0,
            403
        );
        for bad in [
            r#"{"offer":"<script>"}"#,
            r#"{"offer":"2abc"}"#,
            r#"{"offer":""}"#,
            r#"{"offer":5}"#,
            "nonsense",
        ] {
            assert_eq!(
                api(p, "POST", "/api/signal/offer", &t, true, bad).0,
                400,
                "{bad}"
            );
        }
        assert_eq!(
            api(p, "GET", "/api/signal/offer/nope", &t, false, "").0,
            404
        );
        assert_eq!(
            api(
                p,
                "POST",
                "/api/signal/answer/nope",
                &t,
                true,
                r#"{"answer":"1ab"}"#
            )
            .0,
            404
        );
    }

    #[test]
    fn the_mailbox_is_bounded() {
        let s = Signalling::default();
        for _ in 0..MAX_SESSIONS {
            s.post_offer("1abc").unwrap();
        }
        assert_eq!(s.post_offer("1abc"), Err(SignalError::Full));
        assert!(!valid_code(&format!("1{}", "a".repeat(MAX_CODE))));
        assert!(valid_code("0Ab-_9"));
    }

    #[test]
    fn the_link_token_works_on_other_pages_and_keeps_other_parameters() {
        let (r, _, token) = start();
        let (code, head, _) = http(r.port(), &get(&format!("/phone?t={token}&s=abc123"), None));
        assert_eq!(code, 303);
        assert!(head.contains("Location: /phone?s=abc123"), "{head}");
        assert!(!head.contains("Location: /phone?s=abc123&t"));
        assert_eq!(http(r.port(), &get("/phone?t=nope&s=1", None)).0, 401);
    }

    #[test]
    fn studio_requests_need_the_header_and_reach_the_controller() {
        struct S;
        impl Controller for S {
            fn state(&self) -> Value {
                json!({})
            }
            fn press(&self, _: &str) -> Result<(), String> {
                Ok(())
            }
            fn studio(&self, r: &Value) -> Value {
                if r["op"] == "set_option" {
                    json!({"ok": true, "echo": r["value"]})
                } else {
                    json!({"ok": false, "error": "no"})
                }
            }
        }
        let token = new_token();
        let r =
            Remote::start_on(SocketAddr::from(([127, 0, 0, 1], 0)), &token, Arc::new(S)).unwrap();
        let p = r.port();
        let body = r#"{"op":"set_option","id":"gain:mic","value":-6}"#;
        let (c, v) = api(p, "POST", "/api/studio", &token, true, body);
        assert_eq!((c, v["echo"].clone()), (200, json!(-6)));
        assert_eq!(api(p, "POST", "/api/studio", &token, false, body).0, 403);
        assert_eq!(api(p, "POST", "/api/studio", "wrong", true, body).0, 401);
        assert_eq!(api(p, "POST", "/api/studio", &token, true, "nope").0, 400);
        let (c, v) = api(
            p,
            "POST",
            "/api/studio",
            &token,
            true,
            r#"{"op":"press","id":"take"}"#,
        );
        assert_eq!((c, v["error"].clone()), (422, json!("no")));
        // A controller that does not know Studio refuses politely.
        let (r2, _, t2) = start();
        let (c, v) = api(
            r2.port(),
            "POST",
            "/api/studio",
            &t2,
            true,
            r#"{"op":"state"}"#,
        );
        assert_eq!(c, 422);
        assert!(v["error"].as_str().unwrap().contains("does not take"));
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

    #[test]
    fn the_studio_page_and_its_endpoint_are_behind_the_secret() {
        let (r, _fake, token) = start();
        for p in [
            "/studio/",
            "/studio/studio.js",
            "/studio/transports.js",
            "/studio/studio.css",
        ] {
            assert_eq!(
                http(r.port(), &get(p, None)).0,
                401,
                "{p} must need the secret"
            );
            let (code, head, body) = http(r.port(), &get(p, Some(&token)));
            assert_eq!(code, 200, "{p}");
            assert!(!body.is_empty());
            if p.ends_with("studio.js") {
                assert!(head.to_lowercase().contains("text/javascript"));
                assert!(head.contains("script-src 'self'"));
            }
        }
        assert_eq!(
            http(r.port(), &get("/studio/nothing.js", Some(&token))).0,
            404
        );
    }

    #[test]
    fn every_script_the_studio_page_imports_is_served() {
        for (name, _, body) in STUDIO_FILES {
            for part in body.split("from \"./").skip(1) {
                let file = part.split('"').next().unwrap();
                assert!(
                    STUDIO_FILES.iter().any(|f| f.0 == file),
                    "{name} imports ./{file}, which the remote does not serve"
                );
            }
        }
    }

    /// A controller that notes every Studio request that reaches it.
    #[derive(Default)]
    struct Door(Mutex<Vec<Value>>);
    impl Controller for Door {
        fn state(&self) -> Value {
            json!({})
        }
        fn press(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn studio(&self, request: &Value) -> Value {
            self.0.lock().unwrap().push(request.clone());
            json!({"ok": true})
        }
    }

    fn door() -> (Remote, Arc<Door>, String) {
        let seen = Arc::new(Door::default());
        let token = new_token();
        let r =
            Remote::start_on(SocketAddr::from(([127, 0, 0, 1], 0)), &token, seen.clone()).unwrap();
        (r, seen, token)
    }

    fn press(id: &str, arg: Value) -> Value {
        json!({"op": "press", "id": id, "arg": arg})
    }

    #[test]
    fn a_paired_phone_is_refused_everything_that_sets_up_the_computer() {
        let (r, seen, token) = door();
        let classes: Vec<(&str, Vec<Value>)> = vec![
            (
                "files and folders",
                vec![
                    press("media_import", json!({"path": "/etc/hosts"})),
                    press("pres_import", json!({"path": "C:\\a.pptx"})),
                    press("bug_set", json!({"image": "/tmp/a.png"})),
                    press("show_edit", json!({"id": "s", "thumbnail": "pic.png"})),
                    press(
                        "design_layer_add",
                        json!({"id": "t", "layer": {"type": "image", "path": "x"}}),
                    ),
                    press("design_edit", json!({"fields": {"logo": "~/secret.png"}})),
                    press(
                        "cue_add",
                        json!({"actions": [{"type": "slides", "action": {"open": "/etc/passwd"}}]}),
                    ),
                ],
            ),
            (
                "reading a file back",
                vec![
                    json!({"op": "design_preview", "design": {"layers": [{"type": "image", "path": "/Users/x/a.png"}]}}),
                    press("edl", json!({})),
                    press("fcpxml", json!({})),
                    press("edit_export", json!({})),
                    press("rerender", json!({})),
                ],
            ),
            (
                "opening a show by path",
                vec![
                    press("show_open", json!({"path": "show.snapeye"})),
                    press("pres_project_open", json!({})),
                    press("pres_project_save", json!({})),
                ],
            ),
            (
                "plug-ins",
                vec![
                    press("plugin_add", json!({"channel": "mic1", "plugin": "p"})),
                    press("plugin_remove", json!({})),
                ],
            ),
            (
                "stream keys and addresses",
                vec![
                    press("stream_dest_save", json!({"url": "rtmp://example.test/a"})),
                    press("stream_dest_remove", json!({"id": "d"})),
                    press("stream_key", json!({"id": "d"})),
                    press("stream_backup", json!({})),
                    press("stream_ndi", json!({})),
                    press("chat_connect_twitch", json!({})),
                ],
            ),
            (
                "key maps and settings",
                vec![
                    press("keys_set", json!({})),
                    press("keys_reset", json!({})),
                    press("key", json!({"code": "KeyA"})),
                    json!({"op": "export_settings"}),
                    json!({"op": "set_option", "id": "recordings_folder", "value": "x"}),
                ],
            ),
            (
                "sources, devices and the network",
                vec![
                    press("source_add", json!({"id": "s"})),
                    press("source_remove", json!({"id": "s"})),
                    press("channel_add", json!({})),
                    press("input_devices", json!({})),
                    press("cam_add", json!({})),
                    press("ip_add", json!({})),
                    press("ip_test", json!({})),
                    press("ip_discover", json!({})),
                    press("vcam_on", json!({})),
                    press("vmic_on", json!({})),
                    press("pres_output", json!({})),
                    press("follow_install", json!({})),
                ],
            ),
            (
                "letting people in",
                vec![
                    press("guest_add", json!({})),
                    press("guest_invite", json!({})),
                    press("phone_offer", json!({})),
                    press("phone_answer", json!({})),
                ],
            ),
            (
                "cues that reach outside the engine",
                vec![press(
                    "cue_set_actions",
                    json!({"id": "c", "actions": [{"type": "host", "target": "stream"}]}),
                )],
            ),
            (
                "anything not on the list",
                vec![press("something_new", json!({})), json!({"id": "take"})],
            ),
        ];
        for (class, requests) in classes {
            for request in requests {
                let (code, _, body) = http(
                    r.port(),
                    &post("/api/studio", &token, true, &request.to_string()),
                );
                assert_eq!(code, 422, "{class}: {request}");
                assert!(body.contains("computer_only"), "{class}: {request}: {body}");
            }
        }
        assert!(
            seen.0.lock().unwrap().is_empty(),
            "a refused request reached the app: {:?}",
            seen.0.lock().unwrap()
        );
    }

    #[test]
    fn replies_through_the_door_are_scrubbed() {
        struct Leaky;
        impl Controller for Leaky {
            fn state(&self) -> Value {
                json!({"status": "Saved to /Users/me/Movies"})
            }
            fn press(&self, _: &str) -> Result<(), String> {
                Err("cannot write /home/me/shot.png".into())
            }
            fn studio(&self, _: &Value) -> Value {
                json!({"ok": true, "state": {"items": [{"offerCode": "1abc", "path": "/Users/me/a.mp4"}]}})
            }
        }
        let token = new_token();
        let r = Remote::start_on(
            SocketAddr::from(([127, 0, 0, 1], 0)),
            &token,
            Arc::new(Leaky),
        )
        .unwrap();
        for request in [
            get("/api/state", Some(&token)),
            post("/api/press", &token, true, "{\"id\":\"screen\"}"),
            post("/api/studio", &token, true, "{\"op\":\"state\"}"),
        ] {
            let (_, _, body) = http(r.port(), &request);
            for secret in ["/Users/", "/home/", "1abc"] {
                assert!(!body.contains(secret), "{secret} in {body}");
            }
        }
    }

    #[test]
    fn only_a_paired_phone_reaches_studio_at_all() {
        let (r, seen, token) = door();
        let take = "{\"op\":\"press\",\"id\":\"take\"}";
        for cookie in ["", "wrong", &new_token()] {
            let (code, _, body) = http(r.port(), &post("/api/studio", cookie, true, take));
            assert_eq!(code, 401, "{body}");
        }
        assert_eq!(
            http(r.port(), &post("/api/studio", &token, false, take)).0,
            403
        );
        assert!(seen.0.lock().unwrap().is_empty());
        assert_eq!(
            http(r.port(), &post("/api/studio", &token, true, take)).0,
            200
        );
        assert_eq!(seen.0.lock().unwrap().len(), 1);
        // Revoking is a new token (the apps restart the server with it): the old one is then refused.
        drop(r);
        let again = Remote::start_on(
            SocketAddr::from(([127, 0, 0, 1], 0)),
            &new_token(),
            seen.clone(),
        )
        .unwrap();
        assert_eq!(
            http(again.port(), &post("/api/studio", &token, true, take)).0,
            401
        );
    }
}
