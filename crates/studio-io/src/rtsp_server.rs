//! A small RTSP camera for tests: serves a fixed list of pictures over TCP-interleaved or UDP RTP,
//! with optional Basic or Digest authentication, and can hang up on cue. It stands in for the
//! camera so the client's codec, size, frame rate, reconnect and credential handling are tested
//! without hardware. It speaks RTSP from the specification, so it shares our reading of the
//! standard with the client: a real camera or MediaMTX is the check that it is the right reading.

use crate::rtp::build_rtp;
use base64::Engine;
use md5::{Digest, Md5};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub enum Source {
    /// Annex B access units (with a keyframe flag) and the parameter sets for the SDP.
    H264 {
        sps: Vec<u8>,
        pps: Vec<u8>,
        aus: Vec<(Vec<u8>, bool)>,
    },
    H265 {
        vps: Vec<u8>,
        sps: Vec<u8>,
        pps: Vec<u8>,
        aus: Vec<(Vec<u8>, bool)>,
    },
    /// Complete baseline JFIF files.
    Mjpeg { frames: Vec<Vec<u8>> },
}

#[derive(Clone)]
pub struct ServerAuth {
    pub user: String,
    pub pass: String,
    pub digest: bool,
}

#[derive(Clone)]
pub struct ServerConfig {
    pub source: Source,
    pub fps: u32,
    pub auth: Option<ServerAuth>,
    /// Hang up this many pictures into the first play of a connection, once.
    pub drop_after: Option<usize>,
    /// Refuse TCP interleaving (answer 461) so a client must fall back to UDP.
    pub refuse_tcp: bool,
}

pub struct RtspTestServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    pub connections: Arc<AtomicU32>,
    pub unauthorized: Arc<AtomicU32>,
    drop_after: Arc<Mutex<Option<usize>>>,
    /// Everything the server was sent, lowercased, for "credentials never appear in logs" checks.
    pub seen_requests: Arc<Mutex<Vec<String>>>,
}

impl RtspTestServer {
    pub fn start(cfg: ServerConfig) -> std::io::Result<Self> {
        let l = TcpListener::bind("127.0.0.1:0")?;
        l.set_nonblocking(true)?;
        let addr = l.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(AtomicU32::new(0));
        let unauthorized = Arc::new(AtomicU32::new(0));
        let drop_after = Arc::new(Mutex::new(cfg.drop_after));
        let seen = Arc::new(Mutex::new(vec![]));
        let (st, c2, u2, d2, s2) = (
            stop.clone(),
            connections.clone(),
            unauthorized.clone(),
            drop_after.clone(),
            seen.clone(),
        );
        std::thread::spawn(move || {
            while !st.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let _ = s.set_nonblocking(false);
                        c2.fetch_add(1, Ordering::Relaxed);
                        let (cfg, st, u, d, seen) =
                            (cfg.clone(), st.clone(), u2.clone(), d2.clone(), s2.clone());
                        std::thread::spawn(move || {
                            let _ = serve(s, cfg, st, u, d, seen);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Ok(Self {
            addr,
            stop,
            connections,
            unauthorized,
            drop_after,
            seen_requests: seen,
        })
    }

    pub fn url(&self, path: &str) -> String {
        format!("rtsp://127.0.0.1:{}/{path}", self.addr.port())
    }

    pub fn set_drop_after(&self, n: Option<usize>) {
        *self.drop_after.lock().unwrap() = n;
    }
}

impl Drop for RtspTestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn md5_hex(s: &str) -> String {
    Md5::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn sdp(cfg: &ServerConfig) -> String {
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let media = match &cfg.source {
        Source::H264 { sps, pps, .. } => format!("m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1;sprop-parameter-sets={},{}\r\na=control:trackID=0\r\n", b64(sps), b64(pps)),
        Source::H265 { vps, sps, pps, .. } => format!("m=video 0 RTP/AVP 96\r\na=rtpmap:96 H265/90000\r\na=fmtp:96 sprop-vps={};sprop-sps={};sprop-pps={}\r\na=control:trackID=0\r\n", b64(vps), b64(sps), b64(pps)),
        Source::Mjpeg { .. } => "m=video 0 RTP/AVP 26\r\na=rtpmap:26 JPEG/90000\r\na=control:trackID=0\r\n".to_owned(),
    };
    format!("v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=Test camera\r\nt=0 0\r\na=control:*\r\n{media}")
}

struct Req {
    method: String,
    uri: String,
    headers: std::collections::HashMap<String, String>,
}

fn read_req(s: &mut TcpStream, buf: &mut Vec<u8>) -> std::io::Result<Option<Req>> {
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).into_owned();
            buf.drain(..end + 4);
            let mut lines = head.lines();
            let mut first = lines.next().unwrap_or("").split_whitespace();
            let (method, uri) = (
                first.next().unwrap_or("").to_owned(),
                first.next().unwrap_or("").to_owned(),
            );
            let headers = lines
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
                .collect();
            return Ok(Some(Req {
                method,
                uri,
                headers,
            }));
        }
        let mut tmp = [0u8; 2048];
        let n = s.read(&mut tmp)?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn authorized(cfg: &ServerConfig, r: &Req, nonce: &str) -> bool {
    let Some(a) = &cfg.auth else { return true };
    let Some(h) = r.headers.get("authorization") else {
        return false;
    };
    if !a.digest {
        let want = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", a.user, a.pass))
        );
        return *h == want;
    }
    let field = |k: &str| -> Option<String> {
        let i = h.find(&format!("{k}=\""))? + k.len() + 2;
        Some(h[i..i + h[i..].find('"')?].to_owned())
    };
    let (Some(user), Some(n), Some(uri), Some(resp)) = (
        field("username"),
        field("nonce"),
        field("uri"),
        field("response"),
    ) else {
        return false;
    };
    if user != a.user || n != nonce {
        return false;
    }
    let ha1 = md5_hex(&format!("{}:IPCam:{}", a.user, a.pass));
    let ha2 = md5_hex(&format!("{}:{uri}", r.method));
    let want = if h.contains("qop=auth") {
        let (nc, cn) = (
            h.split("nc=").nth(1).map_or("", |s| &s[..8]).to_owned(),
            field("cnonce").unwrap_or_default(),
        );
        md5_hex(&format!("{ha1}:{nonce}:{nc}:{cn}:auth:{ha2}"))
    } else {
        md5_hex(&format!("{ha1}:{nonce}:{ha2}"))
    };
    resp == want
}

/// What a client asked for in SETUP: TCP?, interleaved channel, UDP target and our socket.
type Setup = (bool, u8, Option<(SocketAddr, UdpSocket)>);

fn serve(
    mut s: TcpStream,
    cfg: ServerConfig,
    stop: Arc<AtomicBool>,
    unauth: Arc<AtomicU32>,
    drop_after: Arc<Mutex<Option<usize>>>,
    seen: Arc<Mutex<Vec<String>>>,
) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    let writer = Arc::new(Mutex::new(s.try_clone()?));
    let mut buf = vec![];
    // A fresh random digest nonce per connection, from the operating system's random source.
    let nonce = {
        let mut b = [0u8; 16];
        getrandom::fill(&mut b).map_err(|e| std::io::Error::other(e.to_string()))?;
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    };
    let session = "12345678";
    let streaming = Arc::new(AtomicBool::new(false));
    let mut setup: Option<Setup> = None;
    let reply = |w: &Arc<Mutex<TcpStream>>, cseq: &str, status: &str, extra: &str, body: &str| {
        let mut r = format!("RTSP/1.0 {status}\r\nCSeq: {cseq}\r\n{extra}");
        if !body.is_empty() {
            r.push_str(&format!(
                "Content-Type: application/sdp\r\nContent-Length: {}\r\n",
                body.len()
            ));
        }
        r.push_str("\r\n");
        r.push_str(body);
        let _ = w.lock().unwrap().write_all(r.as_bytes());
    };
    while !stop.load(Ordering::Relaxed) {
        let Some(r) = read_req(&mut s, &mut buf)? else {
            break;
        };
        seen.lock()
            .unwrap()
            .push(format!("{} {} {:?}", r.method, r.uri, r.headers).to_ascii_lowercase());
        let cseq = r.headers.get("cseq").cloned().unwrap_or_default();
        if !authorized(&cfg, &r, &nonce) {
            unauth.fetch_add(1, Ordering::Relaxed);
            let chall = match cfg.auth.as_ref().map(|a| a.digest) {
                Some(true) => format!(
                    "WWW-Authenticate: Digest realm=\"IPCam\", nonce=\"{nonce}\", qop=\"auth\"\r\n"
                ),
                _ => "WWW-Authenticate: Basic realm=\"IPCam\"\r\n".to_owned(),
            };
            reply(&writer, &cseq, "401 Unauthorized", &chall, "");
            continue;
        }
        match r.method.as_str() {
            "OPTIONS" => reply(
                &writer,
                &cseq,
                "200 OK",
                "Public: OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN, GET_PARAMETER\r\n",
                "",
            ),
            "DESCRIBE" => reply(
                &writer,
                &cseq,
                "200 OK",
                &format!("Content-Base: {}/\r\n", r.uri.trim_end_matches('/')),
                &sdp(&cfg),
            ),
            "SETUP" => {
                let t = r.headers.get("transport").cloned().unwrap_or_default();
                if t.contains("TCP") {
                    if cfg.refuse_tcp {
                        reply(&writer, &cseq, "461 Unsupported Transport", "", "");
                        continue;
                    }
                    let ch = t
                        .split("interleaved=")
                        .nth(1)
                        .and_then(|x| x.split(['-', ';']).next())
                        .and_then(|x| x.parse().ok())
                        .unwrap_or(0);
                    setup = Some((true, ch, None));
                    reply(&writer, &cseq, "200 OK", &format!("Session: {session};timeout=30\r\nTransport: RTP/AVP/TCP;unicast;interleaved={ch}-{}\r\n", ch + 1), "");
                } else {
                    let cp: u16 = t
                        .split("client_port=")
                        .nth(1)
                        .and_then(|x| x.split(['-', ';']).next())
                        .and_then(|x| x.parse().ok())
                        .unwrap_or(0);
                    let sock = UdpSocket::bind("127.0.0.1:0")?;
                    let sp = sock.local_addr()?.port();
                    setup = Some((
                        false,
                        0,
                        Some((SocketAddr::from(([127, 0, 0, 1], cp)), sock)),
                    ));
                    reply(&writer, &cseq, "200 OK", &format!("Session: {session};timeout=30\r\nTransport: RTP/AVP;unicast;client_port={cp}-{};server_port={sp}-{}\r\n", cp + 1, sp + 1), "");
                }
            }
            "PLAY" => {
                reply(
                    &writer,
                    &cseq,
                    "200 OK",
                    &format!("Session: {session}\r\nRange: npt=0.000-\r\n"),
                    "",
                );
                if let Some((tcp, ch, udp)) = setup.take() {
                    streaming.store(true, Ordering::Relaxed);
                    let (w, st, cfg2, drop) = (
                        writer.clone(),
                        stop.clone(),
                        cfg.clone(),
                        drop_after.lock().unwrap().take(),
                    );
                    let sw = s.try_clone()?;
                    std::thread::spawn(move || stream(w, sw, st, cfg2, tcp, ch, udp, drop));
                }
            }
            "TEARDOWN" => {
                reply(&writer, &cseq, "200 OK", "", "");
                break;
            }
            _ => reply(&writer, &cseq, "200 OK", "", ""),
        }
    }
    streaming.store(false, Ordering::Relaxed);
    let _ = s.shutdown(std::net::Shutdown::Both);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn stream(
    w: Arc<Mutex<TcpStream>>,
    sw: TcpStream,
    stop: Arc<AtomicBool>,
    cfg: ServerConfig,
    tcp: bool,
    ch: u8,
    udp: Option<(SocketAddr, UdpSocket)>,
    drop_after: Option<usize>,
) {
    let n_frames = match &cfg.source {
        Source::H264 { aus, .. } | Source::H265 { aus, .. } => aus.len(),
        Source::Mjpeg { frames } => frames.len(),
    };
    let mut seq: u16 = 1000;
    let tick = Duration::from_micros(1_000_000 / u64::from(cfg.fps));
    let mut sent = 0usize;
    let mut next = std::time::Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let i = sent % n_frames;
        let ts = (sent as u64 * 90_000 / u64::from(cfg.fps)) as u32;
        let payloads: Vec<Vec<u8>> = match &cfg.source {
            Source::H264 { aus, .. } => packetize_h264(&aus[i].0),
            Source::H265 { aus, .. } => packetize_h265(&aus[i].0),
            Source::Mjpeg { frames } => packetize_jpeg(&frames[i]),
        };
        let pt = if matches!(cfg.source, Source::Mjpeg { .. }) {
            26
        } else {
            96
        };
        let last = payloads.len() - 1;
        for (k, p) in payloads.iter().enumerate() {
            let pkt = build_rtp(pt, k == last, seq, ts, 0x1234_5678, p);
            seq = seq.wrapping_add(1);
            let ok = if tcp {
                let mut f = vec![b'$', ch];
                f.extend_from_slice(&(pkt.len() as u16).to_be_bytes());
                f.extend_from_slice(&pkt);
                w.lock().unwrap().write_all(&f).is_ok()
            } else if let Some((to, sock)) = &udp {
                sock.send_to(&pkt, to).is_ok()
            } else {
                false
            };
            if !ok {
                return;
            }
        }
        sent += 1;
        if drop_after.is_some_and(|d| sent >= d) {
            let _ = sw.shutdown(std::net::Shutdown::Both);
            return;
        }
        next += tick;
        let now = std::time::Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        }
    }
}

const MTU: usize = 1200;

fn nals(annexb: &[u8]) -> Vec<&[u8]> {
    crate::avc::split_annexb(annexb)
}

fn packetize_h264(au: &[u8]) -> Vec<Vec<u8>> {
    let mut out = vec![];
    for nal in nals(au) {
        if nal.len() <= MTU {
            out.push(nal.to_vec());
        } else {
            let (ind, ty) = (nal[0] & 0xe0, nal[0] & 0x1f);
            let body = &nal[1..];
            let n = body.len().div_ceil(MTU - 2);
            for (k, c) in body.chunks(MTU - 2).enumerate() {
                let flags = (u8::from(k == 0) << 7) | (u8::from(k == n - 1) << 6) | ty;
                let mut p = vec![ind | 28, flags];
                p.extend_from_slice(c);
                out.push(p);
            }
        }
    }
    out
}

fn packetize_h265(au: &[u8]) -> Vec<Vec<u8>> {
    let mut out = vec![];
    for nal in nals(au) {
        if nal.len() <= MTU {
            out.push(nal.to_vec());
        } else {
            let ty = (nal[0] >> 1) & 0x3f;
            let body = &nal[2..];
            let n = body.len().div_ceil(MTU - 3);
            for (k, c) in body.chunks(MTU - 3).enumerate() {
                let mut p = vec![
                    (nal[0] & 0x81) | (49 << 1),
                    nal[1],
                    (u8::from(k == 0) << 7) | (u8::from(k == n - 1) << 6) | ty,
                ];
                p.extend_from_slice(c);
                out.push(p);
            }
        }
    }
    out
}

/// RFC 2435 packets from a baseline JFIF: tables in-band (Q = 255) on the first packet.
fn packetize_jpeg(j: &[u8]) -> Vec<Vec<u8>> {
    let (mut tables, mut w, mut h, mut ty, mut data) = (vec![], 0u16, 0u16, 1u8, &j[0..0]);
    let mut i = 2;
    while i + 4 <= j.len() {
        let m = j[i + 1];
        let len = usize::from(u16::from_be_bytes([j[i + 2], j[i + 3]]));
        match m {
            0xdb => {
                let mut k = i + 4;
                while k + 65 <= i + 2 + len {
                    tables.push((j[k] & 0x0f, j[k + 1..k + 65].to_vec()));
                    k += 65;
                }
            }
            0xc0 => {
                h = u16::from_be_bytes([j[i + 5], j[i + 6]]);
                w = u16::from_be_bytes([j[i + 7], j[i + 8]]);
                ty = if j[i + 11] == 0x21 { 0 } else { 1 }; // Y sampling 2x1 is type 0, 2x2 type 1
            }
            0xda => {
                data = &j[i + 2 + len..j.len() - 2];
                break;
            }
            _ => {}
        }
        i += 2 + len;
    }
    tables.sort_by_key(|t| t.0);
    // RTP/JPEG always carries a luminance and a chrominance table; a JPEG that uses one table for
    // all components (as ffmpeg's encoder does) sends it twice.
    if tables.len() == 1 {
        let t = tables[0].clone();
        tables.push((1, t.1));
    }
    let q: Vec<u8> = tables.iter().flat_map(|t| t.1.clone()).collect();
    let mut out = vec![];
    let mut off = 0;
    while off < data.len() || off == 0 {
        let take = (MTU - 64).min(data.len() - off);
        let mut p = vec![
            0,
            (off >> 16) as u8,
            (off >> 8) as u8,
            off as u8,
            ty,
            255,
            (w / 8) as u8,
            (h / 8) as u8,
        ];
        if off == 0 {
            p.extend_from_slice(&[0, 0]);
            p.extend_from_slice(&(q.len() as u16).to_be_bytes());
            p.extend_from_slice(&q);
        }
        p.extend_from_slice(&data[off..off + take]);
        out.push(p);
        off += take;
        if take == 0 {
            break;
        }
    }
    out
}
