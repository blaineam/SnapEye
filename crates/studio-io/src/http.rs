//! A minimal HTTP/1.1 client for camera and caption services: one request, `Connection: close`,
//! plain or TLS (with a pinned certificate for self-signed cameras). Header values that carry
//! secrets are never part of any error text.

use crate::rtmp::{tcp_connect, Transport};
use std::io::{Read, Write};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Url {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

impl Url {
    pub fn parse(u: &str) -> Option<Url> {
        let (secure, rest) = match (u.strip_prefix("https://"), u.strip_prefix("http://")) {
            (Some(r), _) => (true, r),
            (_, Some(r)) => (false, r),
            _ => return None,
        };
        let (hp, path) = rest
            .split_once('/')
            .map_or((rest, "/".to_owned()), |(h, p)| (h, format!("/{p}")));
        let (host, port) = match hp.rsplit_once(':') {
            Some((h, p)) if !p.contains(']') => (h, p.parse().ok()?),
            _ => (hp, if secure { 443 } else { 80 }),
        };
        (!host.is_empty()).then(|| Url {
            secure,
            host: host.trim_matches(['[', ']']).to_owned(),
            port,
            path,
        })
    }
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("Nothing answered at {0}.")]
    Unreachable(String),
    #[error("{0}")]
    Tls(String),
    #[error("The device did not answer properly.")]
    Garbled,
}

pub fn request(
    url: &Url,
    method: &str,
    headers: &[(&str, String)],
    body: &str,
    timeout: Duration,
    pin: Option<&str>,
) -> Result<Reply, HttpError> {
    let unreachable = || HttpError::Unreachable(format!("{}:{}", url.host, url.port));
    let mut io: Box<dyn Transport> = if url.secure {
        let cfg = crate::tls::client_config_pinned(pin);
        crate::tls::connect(&url.host, url.port, timeout, cfg)
            .map_err(|e| HttpError::Tls(e.to_string()))?
    } else {
        Box::new(tcp_connect(&url.host, url.port, timeout).map_err(|_| unreachable())?)
    };
    let mut req = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n",
        url.path,
        url.host,
        body.len()
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body);
    io.write_all(req.as_bytes()).map_err(|_| unreachable())?;
    io.flush().map_err(|_| unreachable())?;
    let mut out = vec![];
    let mut buf = [0u8; 8192];
    while let Ok(n) = io.read(&mut buf) {
        if n == 0 || out.len() > 4 << 20 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let text = String::from_utf8_lossy(&out).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").ok_or(HttpError::Garbled)?;
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .ok_or(HttpError::Garbled)?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let chunked = headers.iter().any(|(k, v): &(String, String)| {
        k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked")
    });
    let body = if chunked {
        dechunk(body).ok_or(HttpError::Garbled)?
    } else {
        body.to_owned()
    };
    Ok(Reply {
        status,
        headers,
        body,
    })
}

/// The body of a `Transfer-Encoding: chunked` message.
fn dechunk(b: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = b;
    loop {
        let (size_line, after) = rest.split_once("\r\n")?;
        let size = usize::from_str_radix(size_line.split(';').next()?.trim(), 16).ok()?;
        if size == 0 {
            return Some(out);
        }
        out.push_str(after.get(..size)?);
        rest = after.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_bodies_are_put_back_together() {
        assert_eq!(
            super::dechunk("5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\n\r\n").as_deref(),
            Some("hello world")
        );
        assert!(super::dechunk("zz\r\nx").is_none());
    }

    #[test]
    fn urls_parse() {
        let u = Url::parse("http://192.168.1.5:8080/onvif/device_service").unwrap();
        assert_eq!(
            (u.secure, u.host.as_str(), u.port, u.path.as_str()),
            (false, "192.168.1.5", 8080, "/onvif/device_service")
        );
        let u = Url::parse("https://cam.local").unwrap();
        assert_eq!((u.port, u.path.as_str()), (443, "/"));
        assert!(Url::parse("ftp://x").is_none() && Url::parse("http://").is_none());
    }
}
