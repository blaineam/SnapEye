//! Captions over HTTP POST, the way YouTube's "Captions Ingestion URL" works.
//!
//! **Unverified format.** YouTube's public pages say captions "can be sent through supported
//! software that can send captions over HTTP POSTs" using a signed ingestion URL, but publish
//! neither the request layout nor the sequence rule (they are given to caption vendors through a
//! form). The layout here is the one commonly implemented by caption software: the signed URL
//! with `&seq=N` appended, `Content-Type: text/plain; charset=utf-8`, and a body of
//! `YYYY-MM-DDTHH:MM:SS.mmm` on one line followed by the caption text on the next, per cue.
//! Nothing here has been tried against YouTube. [`format_body`] is the one place to change if the
//! real format differs. Embedded 608/708 ([`crate::caption`]) is the path with documented support.
//!
//! The delivery rules are what this module guarantees, and the tests pin them: a batch is sent
//! with one sequence number and retried unchanged until it is accepted, and the number moves on
//! only after success, so a dropped connection can neither lose a cue nor, with a server that
//! honours the sequence number, repeat one.

use crate::rtmp::{tcp_connect, RtmpError, Transport};
use std::collections::{HashSet, VecDeque};
use std::io::{Read, Write};
use std::time::Duration;
use studio_captions::Cue;

/// `1970-01-01T00:00:00.000` style UTC text for a Unix time in milliseconds.
pub fn iso_utc(unix_ms: u64) -> String {
    let (secs, ms) = (unix_ms / 1000, unix_ms % 1000);
    let (days, rem) = (secs / 86400, secs % 86400);
    // Civil date from days since the epoch (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The request body for a batch. `origin_unix_ms` is the wall-clock time of show time zero.
pub fn format_body(cues: &[Cue], origin_unix_ms: u64) -> String {
    let mut s = String::new();
    for c in cues {
        s.push_str(&iso_utc(origin_unix_ms + c.start_us / 1000));
        s.push('\n');
        s.push_str(&c.text.replace('\n', " "));
        s.push('\n');
    }
    s
}

struct Target {
    secure: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse(url: &str) -> Result<Target, RtmpError> {
    let bad = || RtmpError::BadUrl("not a caption address".into());
    let (secure, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(r), _) => (true, r),
        (_, Some(r)) => (false, r),
        _ => return Err(bad()),
    };
    let (hostport, path) = rest.split_once('/').ok_or_else(bad)?;
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().map_err(|_| bad())?),
        None => (hostport, if secure { 443 } else { 80 }),
    };
    Ok(Target {
        secure,
        host: host.into(),
        port,
        path_and_query: format!("/{path}"),
    })
}

/// Sends batches with sequence numbers and keeps the books.
pub struct CaptionOutbox {
    target: Target,
    secret_url: String,
    origin_unix_ms: u64,
    next_seq: u32,
    pending: VecDeque<Cue>,
    in_flight: Option<(u32, Vec<Cue>)>,
    seen: HashSet<u64>,
    timeout: Duration,
    tls: std::sync::Arc<rustls::ClientConfig>,
}

impl CaptionOutbox {
    pub fn new(ingestion_url: &str, origin_unix_ms: u64) -> Result<Self, RtmpError> {
        Ok(Self {
            target: parse(ingestion_url)?,
            secret_url: ingestion_url.to_owned(),
            origin_unix_ms,
            next_seq: 1,
            pending: VecDeque::new(),
            in_flight: None,
            seen: HashSet::new(),
            timeout: Duration::from_secs(5),
            tls: crate::tls::client_config(&[]),
        })
    }

    pub fn with_tls(mut self, tls: std::sync::Arc<rustls::ClientConfig>) -> Self {
        self.tls = tls;
        self
    }

    /// Queue a final cue (provisional and repeated cues are ignored).
    pub fn push_cue(&mut self, cue: Cue) -> bool {
        if cue.provisional || cue.text.trim().is_empty() || !self.seen.insert(cue.id) {
            return false;
        }
        self.pending.push_back(cue);
        true
    }

    /// How many cues have not been accepted yet.
    pub fn backlog(&self) -> usize {
        self.pending.len() + self.in_flight.as_ref().map_or(0, |(_, c)| c.len())
    }

    /// Try to deliver. A failed batch stays as it is for the next call. The error never contains
    /// the (secret) ingestion URL.
    pub fn flush(&mut self) -> Result<(), String> {
        if self.in_flight.is_none() {
            if self.pending.is_empty() {
                return Ok(());
            }
            let batch: Vec<Cue> = self.pending.drain(..).collect();
            self.in_flight = Some((self.next_seq, batch));
        }
        let (seq, batch) = self.in_flight.clone().expect("set above");
        let body = format_body(&batch, self.origin_unix_ms);
        match self.post(seq, &body) {
            Ok(()) => {
                self.in_flight = None;
                self.next_seq += 1;
                Ok(())
            }
            Err(e) => Err(crate::secrets::redact(
                &e,
                &[&self.secret_url, &self.target.path_and_query],
            )),
        }
    }

    fn post(&self, seq: u32, body: &str) -> Result<(), String> {
        let t = &self.target;
        let mut io: Box<dyn Transport> = if t.secure {
            crate::tls::connect(&t.host, t.port, self.timeout, self.tls.clone())
                .map_err(|e| e.to_string())?
        } else {
            Box::new(tcp_connect(&t.host, t.port, self.timeout).map_err(|e| e.to_string())?)
        };
        let sep = if t.path_and_query.contains('?') {
            '&'
        } else {
            '?'
        };
        let req = format!(
            "POST {}{sep}seq={seq} HTTP/1.1\r\nHost: {}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            t.path_and_query,
            t.host,
            body.len()
        );
        io.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        io.flush().map_err(|e| e.to_string())?;
        let mut head = Vec::new();
        let mut buf = [0u8; 512];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 8192 {
            match io.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => head.extend_from_slice(&buf[..n]),
                Err(e) => return Err(e.to_string()),
            }
        }
        let status = String::from_utf8_lossy(&head);
        match status.split_whitespace().nth(1) {
            Some(code) if code.starts_with('2') => Ok(()),
            Some(code) => Err(format!("the caption service answered {code}")),
            None => Err("the caption service closed the connection without answering".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_utc_iso() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00.000");
        assert_eq!(iso_utc(1_700_000_000_123), "2023-11-14T22:13:20.123");
        assert_eq!(iso_utc(951_782_400_000), "2000-02-29T00:00:00.000");
    }

    #[test]
    fn body_has_a_time_line_and_a_text_line_per_cue() {
        let c = |id, s, t: &str| Cue {
            id,
            start_us: s,
            end_us: s + 1,
            text: t.into(),
            provisional: false,
        };
        let b = format_body(
            &[c(1, 1_500_000, "Hello"), c(2, 2_000_000, "two\nlines")],
            1_700_000_000_000,
        );
        assert_eq!(
            b,
            "2023-11-14T22:13:21.500\nHello\n2023-11-14T22:13:22.000\ntwo lines\n"
        );
    }

    #[test]
    fn addresses_are_parsed_and_bad_ones_refused() {
        let t = parse("http://upload.example/closedcaption?cid=abc").unwrap();
        assert_eq!(
            (t.secure, t.port, t.path_and_query.as_str()),
            (false, 80, "/closedcaption?cid=abc")
        );
        assert_eq!(parse("https://h:8443/x").unwrap().port, 8443);
        assert!(parse("ftp://h/x").is_err());
        assert!(parse("http://h").is_err());
    }
}
