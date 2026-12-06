//! A small HTTP/1.1 client for camera control: Basic and Digest (RFC 7616 / 2617, MD5) sign-in
//! negotiated from the camera's own challenge, plain `http://` over a socket. HTTPS and the
//! operating system's trust handling belong to the transport `studio-io` supplies through [`Http`].

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use base64::Engine;
use md5::{Digest, Md5};
use sha2::Sha256;

use crate::control::{CamError, Result};
use crate::onvif::{dechunk, split_url, Credentials};

#[derive(Clone, Debug, PartialEq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<(String, String)>,
}

impl HttpRequest {
    pub fn get(url: &str) -> HttpRequest {
        HttpRequest {
            method: "GET".into(),
            url: url.into(),
            headers: vec![],
            body: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    /// Header names lower-cased.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// One request, one response, no sign-in handling (that is [`Client`]'s job).
pub trait Http: Send {
    fn send(&mut self, req: &HttpRequest) -> Result<HttpResponse>;
}

impl Http for Box<dyn Http> {
    fn send(&mut self, req: &HttpRequest) -> Result<HttpResponse> {
        (**self).send(req)
    }
}

pub struct TcpHttp {
    pub timeout: Duration,
}

impl Default for TcpHttp {
    fn default() -> Self {
        TcpHttp {
            timeout: Duration::from_secs(5),
        }
    }
}

impl Http for TcpHttp {
    fn send(&mut self, req: &HttpRequest) -> Result<HttpResponse> {
        let (host, path) = split_url(&req.url)?;
        let addr = host
            .to_socket_addrs()
            .map_err(|e| CamError::Io(e.to_string()))?
            .next()
            .ok_or_else(|| CamError::Io(format!("no address for {host}")))?;
        let mut s = TcpStream::connect_timeout(&addr, self.timeout)
            .map_err(|e| CamError::Io(e.to_string()))?;
        s.set_read_timeout(Some(self.timeout))
            .map_err(|e| CamError::Io(e.to_string()))?;
        s.set_write_timeout(Some(self.timeout))
            .map_err(|e| CamError::Io(e.to_string()))?;
        let mut head = format!(
            "{} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: */*\r\n",
            req.method
        );
        for (k, v) in &req.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        let body = match &req.body {
            Some((ct, b)) => {
                head.push_str(&format!(
                    "Content-Type: {ct}\r\nContent-Length: {}\r\n",
                    b.len()
                ));
                b.as_str()
            }
            None if req.method != "GET" => {
                head.push_str("Content-Length: 0\r\n");
                ""
            }
            None => "",
        };
        head.push_str("\r\n");
        s.write_all(head.as_bytes())
            .and_then(|()| s.write_all(body.as_bytes()))
            .map_err(|e| CamError::Io(e.to_string()))?;
        let mut raw = Vec::new();
        match s.read_to_end(&mut raw) {
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if raw.is_empty() {
                    return Err(CamError::Timeout);
                }
            }
            Err(e) => return Err(CamError::Io(e.to_string())),
        }
        parse_response(&raw)
    }
}

pub fn parse_response(raw: &[u8]) -> Result<HttpResponse> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| CamError::Protocol("the camera's HTTP reply has no header end".into()))?;
    let head = String::from_utf8_lossy(&raw[..sep]).into_owned();
    let mut lines = head.lines();
    let status: u16 = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .ok_or_else(|| CamError::Protocol("no HTTP status".into()))?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| {
            l.split_once(':')
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect();
    let mut body = raw[sep + 4..].to_vec();
    if headers
        .iter()
        .any(|(k, v)| k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked"))
    {
        body = dechunk(&body)?;
    }
    Ok(HttpResponse {
        status,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The digest hash a challenge names: SHA-256 when the camera offers it (RFC 7616), otherwise the MD5 that
/// older cameras are limited to (RFC 2617). This hashes the digest-auth exchange the camera defines; it is
/// not password storage.
fn digest_hex(sha256: bool, s: &str) -> String {
    if sha256 {
        hex(&Sha256::digest(s.as_bytes()))
    } else {
        hex(&Md5::digest(s.as_bytes()))
    }
}

/// A parsed `WWW-Authenticate: Digest ...` challenge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DigestChallenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    pub qop_auth: bool,
    pub algorithm: String,
}

fn params(s: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut rest = s.trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let key = rest[..eq]
            .trim()
            .trim_start_matches(',')
            .trim()
            .to_ascii_lowercase();
        let after = rest[eq + 1..].trim_start();
        let (val, tail) = if let Some(q) = after.strip_prefix('"') {
            match q.find('"') {
                Some(e) => (q[..e].to_string(), &q[e + 1..]),
                None => (q.to_string(), ""),
            }
        } else {
            let e = after.find(',').unwrap_or(after.len());
            (after[..e].trim().to_string(), &after[e..])
        };
        out.push((key, val));
        rest = tail.trim_start().trim_start_matches(',').trim_start();
    }
    out
}

pub fn parse_digest(h: &str) -> Option<DigestChallenge> {
    let rest = h
        .trim()
        .strip_prefix("Digest")
        .or_else(|| h.trim().strip_prefix("digest"))?;
    let p = params(rest);
    let get = |k: &str| p.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    Some(DigestChallenge {
        realm: get("realm")?,
        nonce: get("nonce")?,
        opaque: get("opaque"),
        qop_auth: get("qop").is_some_and(|q| q.split(',').any(|x| x.trim() == "auth")),
        algorithm: get("algorithm").unwrap_or_else(|| "MD5".into()),
    })
}

/// The `Authorization` header value for a digest challenge.
pub fn digest_header(
    c: &DigestChallenge,
    creds: &Credentials,
    method: &str,
    uri: &str,
    nc: u32,
    cnonce: &str,
) -> String {
    let sha = c.algorithm.eq_ignore_ascii_case("SHA-256");
    let dh = |s: &str| digest_hex(sha, s);
    let ha1 = dh(&format!("{}:{}:{}", creds.user, c.realm, creds.password));
    let ha2 = dh(&format!("{method}:{uri}"));
    let ncs = format!("{nc:08x}");
    let response = if c.qop_auth {
        dh(&format!("{ha1}:{}:{ncs}:{cnonce}:auth:{ha2}", c.nonce))
    } else {
        dh(&format!("{ha1}:{}:{ha2}", c.nonce))
    };
    let mut h = format!(
        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{uri}\", algorithm={}, response=\"{response}\"",
        creds.user, c.realm, c.nonce, if sha { "SHA-256" } else { "MD5" }
    );
    if c.qop_auth {
        h.push_str(&format!(", qop=auth, nc={ncs}, cnonce=\"{cnonce}\""));
    }
    if let Some(o) = &c.opaque {
        h.push_str(&format!(", opaque=\"{o}\""));
    }
    h
}

pub fn basic_header(c: &Credentials) -> String {
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", c.user, c.password))
    )
}

enum Scheme {
    Basic,
    Digest(DigestChallenge, u32),
}

/// Signs requests in with Basic or Digest, whichever the camera asks for, and remembers the
/// challenge so later requests go out already signed.
pub struct Client<T: Http> {
    t: T,
    creds: Option<Credentials>,
    scheme: Option<Scheme>,
    cnonce: Box<dyn FnMut() -> String + Send>,
}

impl<T: Http> Client<T> {
    pub fn new(t: T, creds: Option<Credentials>) -> Client<T> {
        Client {
            t,
            creds,
            scheme: None,
            cnonce: Box::new(|| {
                crate::onvif::random_nonce()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect()
            }),
        }
    }

    pub fn with_cnonce(mut self, f: impl FnMut() -> String + Send + 'static) -> Self {
        self.cnonce = Box::new(f);
        self
    }

    pub fn credentials(&self) -> Option<&Credentials> {
        self.creds.as_ref()
    }

    fn sign(&mut self, req: &HttpRequest) -> HttpRequest {
        let mut r = req.clone();
        let (_, path) = split_url(&req.url).unwrap_or_default();
        match (&mut self.scheme, &self.creds) {
            (Some(Scheme::Basic), Some(c)) => {
                r.headers.push(("Authorization".into(), basic_header(c)))
            }
            (Some(Scheme::Digest(ch, nc)), Some(c)) => {
                *nc += 1;
                let cn = (self.cnonce)();
                r.headers.push((
                    "Authorization".into(),
                    digest_header(ch, c, &req.method, &path, *nc, &cn),
                ));
            }
            _ => {}
        }
        r
    }

    /// Send, signing in on a 401. Returns the response of whatever status; callers decide what
    /// a 404 or 500 means. A 401 that survives sign-in is [`CamError::Unauthorized`].
    pub fn request(&mut self, req: &HttpRequest) -> Result<HttpResponse> {
        let first = self.sign(req);
        let resp = self.t.send(&first)?;
        if resp.status != 401 {
            return Ok(resp);
        }
        let Some(c) = self.creds.clone() else {
            return Err(CamError::Unauthorized);
        };
        let challenge = resp.header("www-authenticate").unwrap_or("");
        let scheme = if let Some(d) = parse_digest(challenge) {
            if !d.algorithm.eq_ignore_ascii_case("MD5")
                && !d.algorithm.eq_ignore_ascii_case("SHA-256")
            {
                return Err(CamError::Protocol(format!(
                    "the camera wants {} digest sign-in, which is not supported",
                    d.algorithm
                )));
            }
            Scheme::Digest(d, 0)
        } else if challenge.trim().to_ascii_lowercase().starts_with("basic") {
            Scheme::Basic
        } else {
            return Err(CamError::Unauthorized);
        };
        // A challenge that already failed once with the same scheme means the password is wrong.
        self.scheme = Some(scheme);
        let _ = c;
        let again = self.sign(req);
        let resp = self.t.send(&again)?;
        if resp.status == 401 {
            self.scheme = None;
            return Err(CamError::Unauthorized);
        }
        Ok(resp)
    }
}

#[cfg(test)]
mod digest_sha256_tests {
    use super::*;

    /// The worked example from RFC 7616 section 3.9.1.
    #[test]
    fn sha256_digest_matches_the_rfc_example() {
        let c = DigestChallenge {
            realm: "http-auth@example.org".into(),
            nonce: "7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v".into(),
            opaque: None,
            qop_auth: true,
            algorithm: "SHA-256".into(),
        };
        let creds = Credentials {
            user: "Mufasa".into(),
            password: "Circle of Life".into(),
        };
        let h = digest_header(
            &c,
            &creds,
            "GET",
            "/dir/index.html",
            1,
            "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
        );
        assert!(h.contains("algorithm=SHA-256"), "{h}");
        assert!(
            h.contains(
                "response=\"753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1\""
            ),
            "{h}"
        );
    }
}
