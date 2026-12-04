//! The connection code of `docs/app/phone.js`, readable and writable from the Studio side.
//!
//! A code is `1` (compressed) or `0` (plain) followed by URL-safe base64 (no padding) of the
//! JSON `{"t": "offer"|"answer", "s": <SDP>}`, deflated with raw deflate when compressed.
//! `tests/phone_code.rs` pins this against a code produced by the real `phone.js`.

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;
use serde_json::{json, Value};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CodeError {
    #[error("That doesn't look like a SnapEye code.")]
    NotACode,
    #[error("That code is damaged or incomplete. Copy it again in full.")]
    Damaged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    /// `"offer"` or `"answer"`.
    pub kind: String,
    pub sdp: String,
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const MAX_SDP: usize = 256 * 1024;

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..=c.len() {
            out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let vals: Option<Vec<u32>> = s
        .trim_end_matches('=')
        .bytes()
        .map(|b| ALPHABET.iter().position(|&a| a == b).map(|p| p as u32))
        .collect();
    let vals = vals?;
    if vals.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for c in vals.chunks(4) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |a, (i, v)| a | v << (18 - 6 * i));
        for i in 0..c.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

pub fn encode(d: &Description) -> String {
    let raw = json!({"t": d.kind, "s": d.sdp}).to_string().into_bytes();
    let small = compress_to_vec(&raw, 6);
    if small.len() < raw.len() {
        format!("1{}", b64_encode(&small))
    } else {
        format!("0{}", b64_encode(&raw))
    }
}

pub fn decode(code: &str) -> Result<Description, CodeError> {
    decode_with_name(code).map(|(d, _)| d)
}

/// As [`decode`], also returning the guest's name when the page put one in the code (the extra
/// field `n` of a guest page's answer).
pub fn decode_with_name(code: &str) -> Result<(Description, Option<String>), CodeError> {
    let text: String = code.split_whitespace().collect();
    // Like the browser, accept a code at the end of a longer pasted link.
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .map(|(i, _)| i)
        .last()
        .ok_or(CodeError::NotACode)?;
    let tail = &text[start..];
    let (flag, body) = match tail.split_at_checked(1) {
        Some((f @ ("0" | "1"), b)) if !b.is_empty() => (f, b),
        _ => return Err(CodeError::NotACode),
    };
    let mut bytes = b64_decode(body).ok_or(CodeError::Damaged)?;
    if flag == "1" {
        bytes = decompress_to_vec_with_limit(&bytes, MAX_SDP).map_err(|_| CodeError::Damaged)?;
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| CodeError::Damaged)?;
    match (
        v.get("t").and_then(Value::as_str),
        v.get("s").and_then(Value::as_str),
    ) {
        (Some(t), Some(s)) if !t.is_empty() && !s.is_empty() && s.len() <= MAX_SDP => {
            let name = v
                .get("n")
                .and_then(Value::as_str)
                .map(|n| n.trim().chars().take(40).collect::<String>())
                .filter(|n| !n.is_empty());
            Ok((
                Description {
                    kind: t.to_owned(),
                    sdp: s.to_owned(),
                },
                name,
            ))
        }
        _ => Err(CodeError::Damaged),
    }
}

/// The ICE candidates in an SDP, as `(address, port)` for host candidates: what Studio shows
/// ("the phone is at 192.168.1.20") and uses to sanity-check that a phone is on the same network.
pub fn host_candidates(sdp: &str) -> Vec<(String, u16)> {
    sdp.lines()
        .filter_map(|l| l.trim().strip_prefix("a=candidate:"))
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.get(6) == Some(&"typ") && f.get(7) == Some(&"host"))
                .then(|| Some((f.get(4)?.to_string(), f.get(5)?.parse().ok()?)))
                .flatten()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_round_trips_every_length() {
        for n in 0..40 {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(b64_decode(&b64_encode(&data)).unwrap(), data, "{n}");
        }
        assert_eq!(b64_encode(&[0xfb, 0xff]), "-_8");
        assert!(b64_decode("a").is_none());
        assert!(b64_decode("ab*d").is_none());
    }

    #[test]
    fn descriptions_round_trip_compressed_and_plain() {
        let big = Description {
            kind: "offer".into(),
            sdp: "v=0\r\n".repeat(200),
        };
        let c = encode(&big);
        assert!(c.starts_with('1') && c.len() < big.sdp.len());
        assert_eq!(decode(&c).unwrap(), big);
        let tiny = Description {
            kind: "answer".into(),
            sdp: "x".into(),
        };
        assert!(encode(&tiny).starts_with('0'));
        assert_eq!(decode(&encode(&tiny)).unwrap(), tiny);
    }

    #[test]
    fn bad_input_is_explained_not_panicked_on() {
        assert_eq!(decode(""), Err(CodeError::NotACode));
        assert!(decode("hello world!").is_err());
        assert_eq!(decode("1"), Err(CodeError::NotACode));
        assert_eq!(decode("1AAAA"), Err(CodeError::Damaged));
        assert_eq!(decode("0e30"), Err(CodeError::Damaged)); // {} has no description
    }

    #[test]
    fn accepts_a_code_pasted_after_a_link() {
        let d = Description {
            kind: "offer".into(),
            sdp: "v=0".into(),
        };
        let pasted = format!("http://192.168.1.2:7878/phone#offer=\n {}\n", encode(&d));
        assert_eq!(decode(&pasted).map(|x| x.kind), Ok("offer".into()));
    }

    #[test]
    fn finds_the_phones_address() {
        let sdp = "a=candidate:1 1 udp 2113937151 192.168.1.20 54321 typ host\r\na=candidate:2 1 udp 1 1.2.3.4 9 typ srflx raddr 0.0.0.0 rport 0\r\n";
        assert_eq!(
            host_candidates(sdp),
            vec![("192.168.1.20".to_owned(), 54321)]
        );
    }
}
