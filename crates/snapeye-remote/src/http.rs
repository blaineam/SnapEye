//! The connections: TLS 1.3 only, a small and strict HTTP/1.1, and limits on everything a stranger
//! on the network could use up.

use crate::devices::{Claim, Poll};
use crate::Shared;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PER_ADDRESS: usize = 6;
const IN_ALL: usize = 32;
const HANDSHAKE: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(30);
/// From the first byte of a request to the end of it, however it trickles.
const REQUEST: Duration = Duration::from_secs(10);
const HEAD_MAX: usize = 8 * 1024;
const BODY_MAX: usize = 16 * 1024;
const PAIR_BODY_MAX: usize = 512;

struct Conn {
    id: u64,
    ip: IpAddr,
    tcp: TcpStream,
    device: Option<String>,
}

/// The open connections.
#[derive(Default)]
pub(crate) struct Conns {
    open: Vec<Conn>,
    next: u64,
}

impl Conns {
    /// Make room for a connection, putting out the oldest one that has not shown a credential.
    /// `None` when there is no room: every place is held by a paired phone.
    pub fn admit(&mut self, ip: IpAddr, tcp: &TcpStream) -> Option<u64> {
        let from_here = self.open.iter().filter(|c| c.ip == ip).count();
        let evict = if from_here >= PER_ADDRESS {
            Some(
                self.open
                    .iter()
                    .position(|c| c.ip == ip && c.device.is_none())?,
            )
        } else if self.open.len() >= IN_ALL {
            Some(self.open.iter().position(|c| c.device.is_none())?)
        } else {
            None
        };
        if let Some(i) = evict {
            let _ = self.open.remove(i).tcp.shutdown(Shutdown::Both);
        }
        self.next += 1;
        self.open.push(Conn {
            id: self.next,
            ip,
            tcp: tcp.try_clone().ok()?,
            device: None,
        });
        Some(self.next)
    }

    fn belongs_to(&mut self, id: u64, device: &str) {
        if let Some(c) = self.open.iter_mut().find(|c| c.id == id) {
            c.device = Some(device.to_owned());
        }
    }

    fn done(&mut self, id: u64) {
        self.open.retain(|c| c.id != id);
    }

    /// A removed phone's connections (or every phone's) lose their standing: they are put out first
    /// when room is needed. They are not cut, so that the phone's next request is answered 401 and it
    /// knows it was removed, rather than seeing a dropped network.
    pub fn release(&mut self, device: Option<&str>) {
        for c in &mut self.open {
            if device.is_none_or(|d| c.device.as_deref() == Some(d)) {
                c.device = None;
            }
        }
    }

    /// Cut every connection: the server is stopping.
    pub fn cut_all(&mut self) {
        for c in self.open.drain(..) {
            let _ = c.tcp.shutdown(Shutdown::Both);
        }
    }
}

/// A socket with one deadline for everything done on it until the deadline is moved.
struct Timed {
    tcp: TcpStream,
    until: Instant,
}

impl Timed {
    fn left(&self) -> std::io::Result<Duration> {
        self.until
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| std::io::ErrorKind::TimedOut.into())
    }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.left()?;
        self.tcp.set_read_timeout(Some(left))?;
        self.tcp.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let left = self.left()?;
        self.tcp.set_write_timeout(Some(left))?;
        self.tcp.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.tcp.flush()
    }
}

/// The parts of a request head this server reads.
#[derive(Debug, PartialEq, Eq)]
pub struct Head {
    pub method: String,
    pub path: String,
    pub authorization: Option<String>,
    pub length: usize,
    pub close: bool,
    pub language: Option<String>,
    /// Bytes the head took, including the blank line.
    pub size: usize,
}

/// Parse a complete request head, refusing anything ambiguous. `None` closes the connection.
pub fn parse_head(bytes: &[u8]) -> Option<Head> {
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut r = httparse::Request::new(&mut headers);
    let Ok(httparse::Status::Complete(size)) = r.parse(bytes) else {
        return None;
    };
    if r.version != Some(1) {
        return None;
    }
    let target = r.path?;
    let mut head = Head {
        method: r.method?.to_owned(),
        path: target.split('?').next().unwrap_or("/").to_owned(),
        authorization: None,
        length: 0,
        close: false,
        language: None,
        size,
    };
    let mut length = None;
    for h in r.headers.iter() {
        let value = std::str::from_utf8(h.value).ok()?.trim();
        match h.name.to_ascii_lowercase().as_str() {
            "transfer-encoding" => return None,
            "content-length" => {
                let digits = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
                if length.is_some() || !digits {
                    return None;
                }
                length = Some(value.parse::<usize>().ok()?);
            }
            "authorization" => {
                if head.authorization.replace(value.to_owned()).is_some() {
                    return None;
                }
            }
            "connection" => head.close |= value.eq_ignore_ascii_case("close"),
            "accept-language" => head.language = Some(value.chars().take(100).collect()),
            _ => {}
        }
    }
    head.length = length.unwrap_or(0);
    Some(head)
}

struct Answer {
    status: u16,
    kind: &'static str,
    body: Vec<u8>,
    retry_after: Option<u64>,
    close: bool,
}

impl Answer {
    fn empty(status: u16) -> Self {
        Self {
            status,
            kind: "",
            body: Vec::new(),
            retry_after: None,
            close: status >= 400,
        }
    }
    fn json(status: u16, v: &Value) -> Self {
        Self {
            status,
            kind: "application/json",
            body: v.to_string().into_bytes(),
            retry_after: None,
            close: false,
        }
    }
    fn bytes(&self, close: bool) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            204 => "No Content",
            400 => "Bad Request",
            401 => "Unauthorized",
            404 => "Not Found",
            409 => "Conflict",
            413 => "Content Too Large",
            422 => "Unprocessable Content",
            429 => "Too Many Requests",
            _ => "Internal Server Error",
        };
        let mut out = format!(
            "HTTP/1.1 {} {reason}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n",
            self.status,
            self.body.len()
        );
        if !self.kind.is_empty() {
            out.push_str(&format!(
                "Content-Type: {}\r\nX-Content-Type-Options: nosniff\r\n",
                self.kind
            ));
        }
        if let Some(s) = self.retry_after {
            out.push_str(&format!("Retry-After: {s}\r\n"));
        }
        if close {
            out.push_str("Connection: close\r\n");
        }
        out.push_str("\r\n");
        let mut out = out.into_bytes();
        out.extend_from_slice(&self.body);
        out
    }
}

/// Serve one connection until it closes.
pub(crate) fn serve(shared: &Arc<Shared>, tcp: TcpStream, ip: IpAddr, id: u64) {
    let _ = connection(shared, tcp, ip, id);
    shared.lock_conns().done(id);
}

fn connection(shared: &Arc<Shared>, tcp: TcpStream, ip: IpAddr, id: u64) -> std::io::Result<()> {
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(HANDSHAKE))?;
    let mut first = [0u8; 1];
    // A TLS handshake starts with 22. There is no plaintext remote; a web browser asking for a page
    // is told why (see `notice`), and anything else is not answered.
    if tcp.peek(&mut first)? != 1 {
        return Ok(());
    }
    if first[0] != 0x16 {
        if first[0] == b'G' {
            browser(Timed {
                tcp,
                until: Instant::now() + HANDSHAKE,
            })?;
        }
        return Ok(());
    }
    let tls = rustls::ServerConnection::new(shared.tls()).map_err(std::io::Error::other)?;
    let mut stream = rustls::StreamOwned::new(
        tls,
        Timed {
            tcp,
            until: Instant::now() + HANDSHAKE,
        },
    );
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock)?;
    }
    loop {
        stream.sock.until = Instant::now() + IDLE;
        let Some(answer) = request(shared, &mut stream, ip, id)? else {
            break;
        };
        let (answer, close) = answer;
        stream.sock.until = Instant::now() + REQUEST;
        stream.write_all(&answer.bytes(close))?;
        stream.flush()?;
        if close {
            break;
        }
    }
    stream.conn.send_close_notify();
    let _ = stream.flush();
    Ok(())
}

/// Tell a browser that the page it remembers is gone. Nothing it sent is acted on.
fn browser(mut plain: Timed) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() <= HEAD_MAX {
        let n = plain.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let language = parse_head(&buf).and_then(|h| h.language);
    plain.write_all(&crate::notice::reply(language.as_deref()))?;
    plain.tcp.shutdown(Shutdown::Write)
}

type Tls = rustls::StreamOwned<rustls::ServerConnection, Timed>;

/// Read one request and decide its answer (and whether to close after it). `None`: just close.
fn request(
    shared: &Arc<Shared>,
    stream: &mut Tls,
    ip: IpAddr,
    id: u64,
) -> std::io::Result<Option<(Answer, bool)>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let end = loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(None);
        }
        if buf.is_empty() {
            stream.sock.until = Instant::now() + REQUEST;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > HEAD_MAX {
            return Ok(None);
        }
    };
    if end > HEAD_MAX {
        return Ok(None);
    }
    let Some(head) = parse_head(&buf[..end]) else {
        return Ok(Some((Answer::empty(400), true)));
    };
    let mut body = buf.split_off(head.size);

    // The credential is looked at before the body is read.
    let credential = head
        .authorization
        .as_deref()
        .and_then(|a| a.strip_prefix("SnapEye "));
    let device = credential.and_then(|c| shared.lock_book().check(c));
    let pairing = head.path == "/pair" || head.path.starts_with("/pair/");
    let cap = match &device {
        Some(d) => {
            shared.lock_conns().belongs_to(id, d);
            BODY_MAX
        }
        None if pairing => PAIR_BODY_MAX,
        None => {
            let mut book = shared.lock_book();
            let wait = book.waiting(ip);
            book.failed(ip);
            return Ok(Some((refused(wait), true)));
        }
    };
    if head.length > cap {
        return Ok(Some((Answer::empty(413), true)));
    }
    if body.len() > head.length {
        return Ok(None); // no pipelining
    }
    while body.len() < head.length {
        let n = stream.read(&mut chunk)?;
        if n == 0 || body.len() + n > head.length {
            return Ok(None);
        }
        body.extend_from_slice(&chunk[..n]);
    }
    let answer = match device {
        // Looked at again: the phone may have been removed while its body was still arriving.
        Some(d)
            if credential
                .and_then(|c| shared.lock_book().check(c))
                .is_some() =>
        {
            paired(shared, &head, &body, &d)
        }
        Some(_) => refused(None),
        None => unpaired(shared, &head, &body, ip),
    };
    let close = answer.close || head.close;
    Ok(Some((answer, close)))
}

fn refused(wait: Option<u64>) -> Answer {
    match wait {
        Some(s) => Answer {
            retry_after: Some(s),
            ..Answer::empty(429)
        },
        None => Answer::empty(401),
    }
}

/// The only two things an unpaired caller can do: claim a code, and ask whether it was allowed.
fn unpaired(shared: &Shared, head: &Head, body: &[u8], ip: IpAddr) -> Answer {
    let mut book = shared.lock_book();
    if let Some(wait) = book.waiting(ip) {
        return refused(Some(wait));
    }
    match (head.method.as_str(), head.path.as_str()) {
        ("POST", "/pair") => {
            let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
            let (code, name) = (v["code"].as_str(), v["name"].as_str().unwrap_or(""));
            match code.map(|c| book.claim(c, name)) {
                Some(Claim::Waiting { ticket, number }) => {
                    Answer::json(200, &json!({"ticket": ticket, "number": number}))
                }
                Some(Claim::Busy) => Answer {
                    close: true,
                    ..Answer::json(409, &json!({"error": "another phone is waiting"}))
                },
                Some(Claim::WrongCode) | None => {
                    book.failed(ip);
                    Answer::empty(401)
                }
            }
        }
        ("GET", p) if p.starts_with("/pair/") => match book.poll(&p["/pair/".len()..]) {
            Poll::Pending => Answer::json(200, &json!({"status": "pending"})),
            Poll::Denied => Answer::json(200, &json!({"status": "denied"})),
            Poll::Allowed { device, secret } => Answer::json(
                200,
                &json!({"status": "allowed", "device": device, "secret": secret,
                        "computer": shared.computer_name}),
            ),
            Poll::Unknown => {
                book.failed(ip);
                Answer::empty(401)
            }
        },
        _ => {
            book.failed(ip);
            Answer::empty(401)
        }
    }
}

/// Run what the controller does for one request. A panic in it answers that request with a 500; it
/// must never take the server down.
fn guarded<T>(what: &str, f: impl FnOnce() -> T) -> Result<T, Answer> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_| {
        eprintln!("snapeye-remote: the controller panicked while handling {what}");
        Answer::empty(500)
    })
}

fn scrubbed(status: u16, mut v: Value) -> Answer {
    studio_core::remote_policy::scrub(&mut v);
    Answer::json(status, &v)
}

/// What a paired phone can call.
fn paired(shared: &Shared, head: &Head, body: &[u8], device: &str) -> Answer {
    let controller = shared.controller.as_ref();
    let result = match (head.method.as_str(), head.path.as_str()) {
        ("GET", "/api/state") => guarded("state", || controller.state()).map(|v| scrubbed(200, v)),
        ("POST", "/api/press") => {
            let id = serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|v| v["id"].as_str().map(str::to_owned));
            let Some(id) = id else {
                return Answer::empty(400);
            };
            guarded("press", || controller.press(&id)).map(|r| match r {
                Ok(()) => Answer::json(200, &json!({"ok": true})),
                Err(e) => scrubbed(422, json!({"ok": false, "error": e})),
            })
        }
        ("POST", "/api/studio") => {
            let Ok(v) = serde_json::from_slice::<Value>(body) else {
                return Answer::empty(400);
            };
            // What a phone may ask is decided here, before any controller sees it.
            match studio_core::remote_policy::refusal(&v) {
                Some(why) => Ok(Answer::json(422, &studio_core::remote_policy::reply(why))),
                None => guarded("studio", || controller.studio(&v)).map(|reply| {
                    let status = if reply["ok"] == json!(false) {
                        422
                    } else {
                        200
                    };
                    scrubbed(status, reply)
                }),
            }
        }
        ("DELETE", "/api/device") => {
            let _ = shared.lock_book().remove(device);
            Ok(Answer {
                close: true,
                ..Answer::empty(204)
            })
        }
        _ => Ok(Answer {
            close: false,
            ..Answer::empty(404)
        }),
    };
    result.unwrap_or_else(|panic| panic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_requests_are_refused() {
        let ok = parse_head(b"POST /api/press?x=1 HTTP/1.1\r\nContent-Length: 2\r\nAuthorization: SnapEye a.b\r\n\r\n").unwrap();
        assert_eq!((ok.path.as_str(), ok.length), ("/api/press", 2));
        for bad in [
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: +1\r\n\r\n",
            "POST / HTTP/1.1\r\nContent-Length: 1, 2\r\n\r\n",
            "GET / HTTP/1.1\r\nAuthorization: a\r\nAuthorization: b\r\n\r\n",
            "GET / HTTP/1.0\r\n\r\n",
            "GET / HTTP/1.1\r\nContent-Length : 1\r\n\r\n",
            "nonsense\r\n\r\n",
        ] {
            assert_eq!(parse_head(bad.as_bytes()), None, "{bad:?}");
        }
    }
}
