//! The little HTTPS client the licensing calls need: HTTP/1.1, TLS with the computer's own trusted
//! roots, `https` only, a time limit and a size limit. Behind a trait so the service logic is tested
//! without a network.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub bearer: Option<&'a str>,
    pub json: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

pub trait Http: Send + Sync {
    /// `Err` is a network failure (no answer); an HTTP error status is an `Ok` response.
    fn send(&self, req: &Request) -> Result<Response, String>;
}

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BODY: u64 = 1 << 20;

pub struct Https;

fn tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            for c in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(c);
            }
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            Arc::new(
                rustls::ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .expect("ring supports the default protocol versions")
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            )
        })
        .clone()
}

/// `https://host[:port]/path` into its parts; anything else (http, userinfo, no host) is refused.
pub fn split_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or("only https links are used")?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.is_empty()
        || authority.contains('@')
        || url.bytes().any(|b| b <= b' ' || b == 0x7f)
    {
        return Err("bad address".into());
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().map_err(|_| "bad port")?),
        None => (authority, 443),
    };
    Ok((host.to_string(), port, path.to_string()))
}

impl Http for Https {
    fn send(&self, req: &Request) -> Result<Response, String> {
        let (host, port, path) = split_url(req.url)?;
        let addr = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or("no address")?;
        let tcp = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(TIMEOUT)).ok();
        tcp.set_write_timeout(Some(TIMEOUT)).ok();
        let name =
            rustls::pki_types::ServerName::try_from(host.clone()).map_err(|_| "bad host name")?;
        let conn = rustls::ClientConnection::new(tls_config(), name).map_err(|e| e.to_string())?;
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        let mut head = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: SnapEye\r\nAccept: application/json, text/plain\r\nConnection: close\r\n",
            req.method, path, host
        );
        if let Some(b) = req.bearer {
            head.push_str(&format!("Authorization: Bearer {b}\r\n"));
        }
        let body = req.json.unwrap_or("");
        if req.json.is_some() {
            head.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            ));
        }
        head.push_str("\r\n");
        tls.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
        tls.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
        tls.flush().map_err(|e| e.to_string())?;
        let mut raw = Vec::new();
        // A server that closes without a TLS close_notify ends the read with UnexpectedEof; what
        // arrived before it is the answer (the length is checked below).
        match (&mut tls).take(MAX_BODY).read_to_end(&mut raw) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof && !raw.is_empty() => {}
            Err(e) => return Err(e.to_string()),
        }
        parse_response(&raw)
    }
}

/// The status and body of a complete HTTP/1.1 answer (chunked or by length).
pub fn parse_response(raw: &[u8]) -> Result<Response, String> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("the answer was cut off")?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("no status")?;
    let header = |name: &str| {
        lines
            .clone()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim().to_ascii_lowercase())
    };
    let body = &raw[split + 4..];
    let bytes = if header("transfer-encoding").is_some_and(|t| t.contains("chunked")) {
        dechunk(body)?
    } else {
        if let Some(len) = header("content-length").and_then(|l| l.parse::<usize>().ok()) {
            if body.len() < len {
                return Err("the answer was cut off".into());
            }
            body[..len].to_vec()
        } else {
            body.to_vec()
        }
    };
    Ok(Response {
        status,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

fn dechunk(mut b: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let eol = b
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or("the answer was cut off")?;
        let size_text = String::from_utf8_lossy(&b[..eol]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| "bad chunk")?;
        b = &b[eol + 2..];
        if size == 0 {
            return Ok(out);
        }
        if b.len() < size + 2 {
            return Err("the answer was cut off".into());
        }
        out.extend_from_slice(&b[..size]);
        b = &b[size + 2..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_addresses_are_used() {
        assert_eq!(
            split_url("https://licensed.wemiller.com/v1/keys").unwrap(),
            ("licensed.wemiller.com".into(), 443, "/v1/keys".into())
        );
        assert_eq!(
            split_url("https://h:8443").unwrap(),
            ("h".into(), 8443, "/".into())
        );
        for bad in [
            "http://licensed.wemiller.com/",
            "https://u@h/",
            "https:///x",
            "https://h/a b",
            "ftp://h/",
            "https://h:99999/",
        ] {
            assert!(split_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn answers_by_length_and_chunked_and_cut_off() {
        let r = parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello").unwrap();
        assert_eq!((r.status, r.body.as_str()), (200, "hello"));
        let r = parse_response(b"HTTP/1.1 202 Accepted\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap();
        assert_eq!((r.status, r.body.as_str()), (202, "abcde"));
        assert!(parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nshort").is_err());
        assert!(
            parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab")
                .is_err()
        );
        assert!(parse_response(b"garbage").is_err());
    }
}
