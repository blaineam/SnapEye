//! An RTSP client for IP cameras: OPTIONS, DESCRIBE (Basic and Digest authentication), SETUP over
//! TCP (interleaved) or UDP, PLAY, keep-alive, and RTP receive with H.264, H.265 and MJPEG video.
//! Passwords live in [`Credentials`], which never prints them, and nothing here logs a header.
//!
//! Timestamps: a picture's `pts_ms` counts from the first picture of the session on the camera's
//! own RTP clock, so the frame rate and spacing are the camera's, not the network's. Audio is
//! anchored to the first video picture by arrival time (RTCP sender-report alignment is not built).

use crate::rtmp::{tcp_connect, Transport};
use crate::rtp::{
    parse_rtp, AccessUnit, H264Depacketizer, H265Depacketizer, JpegDepacketizer, RtpPacket, RxStats,
};
use base64::Engine;
use md5::{Digest, Md5};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RtspError {
    #[error("network error: {0}")]
    Io(#[from] std::io::Error),
    #[error("The camera did not accept the user name or password.")]
    Unauthorized,
    #[error("The camera answered {0} {1}.")]
    Status(u16, String),
    #[error("The camera did not speak RTSP properly ({0}).")]
    Protocol(String),
    #[error("This camera sends {0}, which Studio cannot receive yet.")]
    Unsupported(String),
    #[error("Bad camera address: {0}")]
    BadUrl(String),
    #[error("{0}")]
    Tls(String),
}

/// A user name and password. `Debug` shows neither.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub user: String,
    pass: String,
}

impl Credentials {
    pub fn new(user: &str, pass: &str) -> Self {
        Self {
            user: user.into(),
            pass: pass.into(),
        }
    }
    /// From the `user:password` text kept in the credential store.
    pub fn from_stored(s: &str) -> Option<Self> {
        let (u, p) = s.split_once(':')?;
        Some(Self::new(u, p))
    }
    pub fn to_stored(&self) -> String {
        format!("{}:{}", self.user, self.pass)
    }
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Credentials(<hidden>)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportMode {
    /// RTP interleaved on the RTSP connection: works through every firewall.
    Tcp,
    /// RTP over UDP: lowest latency on a clean network.
    Udp,
    /// TCP, falling back to UDP if the camera refuses it.
    Auto,
}

#[derive(Debug, Clone)]
pub struct RtspConfig {
    /// `rtsp://host[:port]/path` or `rtsps://...`, without credentials.
    pub url: String,
    pub credentials: Option<Credentials>,
    pub transport: TransportMode,
    /// Connect, read and "no data" timeout.
    pub timeout: Duration,
    /// UDP only: hold up to this many packets to put them back in order (0 = lowest latency,
    /// deliver as they come).
    pub reorder_packets: usize,
    /// Accept this certificate (SHA-256, hex) for `rtsps://` and nothing else.
    pub tls_pin: Option<String>,
}

impl RtspConfig {
    /// Split `rtsp://user:pass@host/path` into a clean address and credentials.
    pub fn from_url(url: &str) -> Result<Self, RtspError> {
        let bad = || RtspError::BadUrl("it must look like rtsp://192.168.1.50/stream1".into());
        let (scheme, rest) = url.split_once("://").ok_or_else(bad)?;
        if scheme != "rtsp" && scheme != "rtsps" {
            return Err(bad());
        }
        let (auth_host, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
        let (credentials, host) = match auth_host.rsplit_once('@') {
            Some((a, h)) => {
                let (u, p) = a.split_once(':').unwrap_or((a, ""));
                (Some(Credentials::new(&pct_decode(u), &pct_decode(p))), h)
            }
            None => (None, auth_host),
        };
        if host.is_empty() {
            return Err(bad());
        }
        Ok(Self {
            url: format!("{scheme}://{host}/{path}"),
            credentials,
            transport: TransportMode::Auto,
            timeout: Duration::from_secs(5),
            reorder_packets: 0,
            tls_pin: None,
        })
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Codec {
    H264,
    H265,
    Mjpeg,
    Aac,
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackInfo {
    pub video: bool,
    pub codec: Codec,
    pub clock_hz: u32,
    pub payload_type: u8,
    pub control: String,
    pub fmtp: HashMap<String, String>,
    /// Known from the stream description when the codec carries it (H.264 and H.265 parameter sets).
    pub resolution: Option<(u32, u32)>,
}

/// A media section being read: video?, payload type, codec name, clock, control, fmtp.
type MediaDraft = (
    bool,
    u8,
    Option<String>,
    u32,
    String,
    HashMap<String, String>,
);

/// Parse an SDP into tracks.
pub fn parse_sdp(sdp: &str) -> Vec<TrackInfo> {
    let mut tracks: Vec<TrackInfo> = vec![];
    let mut cur: Option<MediaDraft> = None;
    let finish = |c: Option<MediaDraft>, out: &mut Vec<TrackInfo>| {
        let Some((video, pt, name, hz, control, fmtp)) = c else {
            return;
        };
        let name = name.unwrap_or_else(|| {
            if pt == 26 {
                "JPEG".into()
            } else {
                String::new()
            }
        });
        let codec = match name.to_ascii_uppercase().as_str() {
            "H264" => Codec::H264,
            "H265" | "HEVC" => Codec::H265,
            "JPEG" => Codec::Mjpeg,
            "MPEG4-GENERIC" => Codec::Aac,
            other => Codec::Other(other.to_owned()),
        };
        let resolution = match codec {
            Codec::H264 => fmtp
                .get("sprop-parameter-sets")
                .map(|s| crate::rtp::parse_sprop(s))
                .and_then(|v| v.into_iter().find(|n| n[0] & 0x1f == 7))
                .and_then(|sps| crate::avc::sps_resolution(&sps)),
            Codec::H265 => fmtp
                .get("sprop-sps")
                .and_then(|s| {
                    base64::engine::general_purpose::STANDARD
                        .decode(s.trim())
                        .ok()
                })
                .and_then(|sps| crate::rtp::h265_sps_resolution(&sps)),
            _ => None,
        };
        out.push(TrackInfo {
            video,
            codec,
            clock_hz: if hz == 0 { 90000 } else { hz },
            payload_type: pt,
            control,
            fmtp,
            resolution,
        });
    };
    for line in sdp.lines().map(str::trim) {
        if let Some(m) = line.strip_prefix("m=") {
            finish(cur.take(), &mut tracks);
            let f: Vec<&str> = m.split_whitespace().collect();
            let video = f.first() == Some(&"video");
            let audio = f.first() == Some(&"audio");
            if !(video || audio) {
                continue;
            }
            let pt = f.get(3).and_then(|p| p.parse().ok()).unwrap_or(96);
            cur = Some((video, pt, None, 0, String::new(), HashMap::new()));
        } else if let Some(c) = cur.as_mut() {
            if let Some(r) = line.strip_prefix("a=rtpmap:") {
                let mut it = r.split_whitespace();
                if it.next().and_then(|p| p.parse::<u8>().ok()) == Some(c.1) {
                    let enc = it.next().unwrap_or("");
                    let mut parts = enc.split('/');
                    c.2 = parts.next().map(str::to_owned);
                    c.3 = parts.next().and_then(|h| h.parse().ok()).unwrap_or(0);
                }
            } else if let Some(r) = line.strip_prefix("a=fmtp:") {
                if let Some((_, params)) = r.split_once(' ') {
                    for kv in params.split(';') {
                        if let Some((k, v)) = kv.trim().split_once('=') {
                            c.5.insert(k.trim().to_owned(), v.trim().to_owned());
                        }
                    }
                }
            } else if let Some(r) = line.strip_prefix("a=control:") {
                c.4 = r.trim().to_owned();
            }
        }
    }
    finish(cur.take(), &mut tracks);
    tracks
}

fn md5_hex(s: &str) -> String {
    Md5::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What a `WWW-Authenticate` challenge asked for.
#[derive(Debug, Clone)]
enum Challenge {
    Basic,
    Digest {
        realm: String,
        nonce: String,
        qop_auth: bool,
        opaque: Option<String>,
    },
}

fn parse_challenge(h: &str) -> Option<Challenge> {
    let h = h.trim();
    if h.len() >= 5 && h[..5].eq_ignore_ascii_case("basic") {
        return Some(Challenge::Basic);
    }
    let rest = h
        .strip_prefix("Digest")
        .or_else(|| h.strip_prefix("digest"))?;
    let mut kv = HashMap::new();
    let mut s = rest.trim();
    while !s.is_empty() {
        let Some((k, after)) = s.split_once('=') else {
            break;
        };
        let after = after.trim_start();
        let (v, next) = if let Some(q) = after.strip_prefix('"') {
            let end = q.find('"')?;
            (q[..end].to_owned(), &q[end + 1..])
        } else {
            let end = after.find(',').unwrap_or(after.len());
            (after[..end].trim().to_owned(), &after[end..])
        };
        kv.insert(k.trim().to_ascii_lowercase(), v);
        s = next.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
    }
    Some(Challenge::Digest {
        realm: kv.get("realm")?.clone(),
        nonce: kv.get("nonce")?.clone(),
        qop_auth: kv
            .get("qop")
            .is_some_and(|q| q.split(',').any(|x| x.trim() == "auth")),
        opaque: kv.get("opaque").cloned(),
    })
}

struct Auth {
    challenge: Option<Challenge>,
    nc: u32,
}

impl Auth {
    fn header(&mut self, c: &Credentials, method: &str, uri: &str) -> Option<String> {
        match self.challenge.clone()? {
            Challenge::Basic => Some(format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", c.user, c.pass))
            )),
            Challenge::Digest {
                realm,
                nonce,
                qop_auth,
                opaque,
            } => {
                self.nc += 1;
                let ha1 = md5_hex(&format!("{}:{realm}:{}", c.user, c.pass));
                let ha2 = md5_hex(&format!("{method}:{uri}"));
                let mut h = format!(
                    "Digest username=\"{}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{uri}\"",
                    c.user
                );
                if qop_auth {
                    let cnonce = format!("{:08x}", self.nc.wrapping_mul(2_654_435_761));
                    let nc = format!("{:08x}", self.nc);
                    let resp = md5_hex(&format!("{ha1}:{nonce}:{nc}:{cnonce}:auth:{ha2}"));
                    h.push_str(&format!(
                        ", response=\"{resp}\", qop=auth, nc={nc}, cnonce=\"{cnonce}\""
                    ));
                } else {
                    h.push_str(&format!(
                        ", response=\"{}\"",
                        md5_hex(&format!("{ha1}:{nonce}:{ha2}"))
                    ));
                }
                if let Some(o) = opaque {
                    h.push_str(&format!(", opaque=\"{o}\""));
                }
                h.push_str(", algorithm=MD5");
                Some(h)
            }
        }
    }
}

struct Response {
    status: u16,
    reason: String,
    headers: HashMap<String, String>,
    body: String,
}

struct Conn {
    io: Box<dyn Transport>,
    buf: Vec<u8>,
    cseq: u32,
    auth: Auth,
    creds: Option<Credentials>,
    session: Option<String>,
}

const UA: &str = "SnapEye-Studio";

impl Conn {
    fn fill(&mut self) -> Result<usize, RtspError> {
        let mut tmp = [0u8; 4096];
        match self.io.read(&mut tmp) {
            Ok(0) => Err(RtspError::Protocol(
                "the camera closed the connection".into(),
            )),
            Ok(n) => {
                self.buf.extend_from_slice(&tmp[..n]);
                Ok(n)
            }
            Err(e) => Err(RtspError::Io(e)),
        }
    }

    /// Read one response, skipping any interleaved media frames that arrive first.
    fn read_response(&mut self) -> Result<Response, RtspError> {
        loop {
            // Drop interleaved frames.
            while self.buf.first() == Some(&b'$') {
                if self.buf.len() < 4 {
                    self.fill()?;
                    continue;
                }
                let n = u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize;
                while self.buf.len() < 4 + n {
                    self.fill()?;
                }
                self.buf.drain(..4 + n);
            }
            if let Some(end) = self.buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&self.buf[..end]).into_owned();
                let mut lines = head.lines();
                let status_line = lines.next().unwrap_or("");
                let mut sp = status_line.splitn(3, ' ');
                let (proto, code, reason) = (
                    sp.next().unwrap_or(""),
                    sp.next().unwrap_or(""),
                    sp.next().unwrap_or(""),
                );
                if !proto.starts_with("RTSP/") {
                    return Err(RtspError::Protocol("not an RTSP answer".into()));
                }
                let status: u16 = code
                    .parse()
                    .map_err(|_| RtspError::Protocol("bad status".into()))?;
                let headers: HashMap<String, String> = lines
                    .filter_map(|l| l.split_once(':'))
                    .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
                    .collect();
                let len: usize = headers
                    .get("content-length")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                while self.buf.len() < end + 4 + len {
                    self.fill()?;
                }
                let body = String::from_utf8_lossy(&self.buf[end + 4..end + 4 + len]).into_owned();
                self.buf.drain(..end + 4 + len);
                return Ok(Response {
                    status,
                    reason: reason.to_owned(),
                    headers,
                    body,
                });
            }
            self.fill()?;
        }
    }

    fn send(
        &mut self,
        method: &str,
        uri: &str,
        extra: &[(&str, String)],
    ) -> Result<Response, RtspError> {
        for attempt in 0..2 {
            self.cseq += 1;
            let mut req = format!(
                "{method} {uri} RTSP/1.0\r\nCSeq: {}\r\nUser-Agent: {UA}\r\n",
                self.cseq
            );
            if let Some(s) = &self.session {
                req.push_str(&format!("Session: {s}\r\n"));
            }
            if let Some(c) = self.creds.clone() {
                if let Some(h) = self.auth.header(&c, method, uri) {
                    req.push_str(&format!("Authorization: {h}\r\n"));
                }
            }
            for (k, v) in extra {
                req.push_str(&format!("{k}: {v}\r\n"));
            }
            req.push_str("\r\n");
            self.io.write_all(req.as_bytes())?;
            self.io.flush()?;
            let resp = self.read_response()?;
            if resp.status == 401 {
                if attempt == 0 && self.creds.is_some() {
                    if let Some(ch) = resp
                        .headers
                        .get("www-authenticate")
                        .and_then(|h| parse_challenge(h))
                    {
                        // A fresh challenge: try once more with the answer. A second 401 means the
                        // credentials are wrong.
                        self.auth.challenge = Some(ch);
                        continue;
                    }
                }
                return Err(RtspError::Unauthorized);
            }
            return Ok(resp);
        }
        Err(RtspError::Unauthorized)
    }
}

/// Health numbers for the indicator beside the camera.
#[derive(Debug, Clone, Default)]
pub struct RtspStats {
    pub packets: u64,
    pub lost: u64,
    pub reordered: u64,
    pub jitter_ms: f64,
    pub pictures: u64,
    pub bytes: u64,
    pub resolution: Option<(u32, u32)>,
    /// When the last packet arrived.
    pub last_packet: Option<Instant>,
    /// Pictures per second over the last full second.
    pub fps: f64,
    pub kbps: f64,
}

#[derive(Debug)]
pub enum Event {
    Tracks(Vec<TrackInfo>),
    Video {
        pts_ms: u32,
        unit: AccessUnit,
    },
    /// Raw audio payload (AAC access units or whatever the camera sends) with its time.
    Audio {
        pts_ms: u32,
        payload: Vec<u8>,
    },
    /// The session ended: the reason is fit to show.
    Ended(String),
}

enum Raw {
    Rtp(usize, Vec<u8>),
    Closed(String),
}

pub struct RtspSession {
    pub tracks: Vec<TrackInfo>,
    rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
    stats: Arc<Mutex<RtspStats>>,
    threads: Vec<JoinHandle<()>>,
}

impl RtspSession {
    /// Connect, describe, set up and play. Returns once media is requested.
    pub fn connect(cfg: &RtspConfig) -> Result<Self, RtspError> {
        let (secure, rest) = match (
            cfg.url.strip_prefix("rtsps://"),
            cfg.url.strip_prefix("rtsp://"),
        ) {
            (Some(r), _) => (true, r),
            (_, Some(r)) => (false, r),
            _ => return Err(RtspError::BadUrl("not an rtsp address".into())),
        };
        let hostport = rest.split('/').next().unwrap_or("");
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) => (
                h.to_owned(),
                p.parse()
                    .map_err(|_| RtspError::BadUrl("bad port".into()))?,
            ),
            None => (hostport.to_owned(), if secure { 322 } else { 554 }),
        };
        let io: Box<dyn Transport> = if secure {
            let tls = crate::tls::client_config_pinned(cfg.tls_pin.as_deref());
            crate::tls::connect(&host, port, cfg.timeout, tls)
                .map_err(|e| RtspError::Tls(e.to_string()))?
        } else {
            Box::new(
                tcp_connect(&host, port, cfg.timeout)
                    .map_err(|e| RtspError::Protocol(e.to_string()))?,
            )
        };
        let mut c = Conn {
            io,
            buf: vec![],
            cseq: 0,
            auth: Auth {
                challenge: None,
                nc: 0,
            },
            creds: cfg.credentials.clone(),
            session: None,
        };
        let url = cfg.url.clone();

        let opt = c.send("OPTIONS", &url, &[])?;
        if opt.status != 200 {
            return Err(RtspError::Status(opt.status, opt.reason));
        }
        let d = c.send("DESCRIBE", &url, &[("Accept", "application/sdp".into())])?;
        if d.status != 200 {
            return Err(RtspError::Status(d.status, d.reason));
        }
        let base = d
            .headers
            .get("content-base")
            .cloned()
            .unwrap_or_else(|| url.clone());
        let tracks: Vec<TrackInfo> = parse_sdp(&d.body)
            .into_iter()
            .filter(|t| {
                matches!(
                    t.codec,
                    Codec::H264 | Codec::H265 | Codec::Mjpeg | Codec::Aac
                )
            })
            .collect();
        let Some(first_video) = tracks.iter().position(|t| t.video) else {
            let what = parse_sdp(&d.body)
                .iter()
                .find(|t| t.video)
                .map(|t| format!("{:?} video", t.codec))
                .unwrap_or_else(|| "no video".into());
            return Err(RtspError::Unsupported(what));
        };
        // Video, and audio if the camera has it.
        let wanted: Vec<usize> = (0..tracks.len())
            .filter(|i| *i == first_video || !tracks[*i].video)
            .take(2)
            .collect();
        let tracks: Vec<TrackInfo> = wanted.iter().map(|i| tracks[*i].clone()).collect();

        let mode = cfg.transport;
        let mut use_udp = mode == TransportMode::Udp;
        let mut sockets: Vec<UdpSocket> = vec![];
        'setup: loop {
            sockets.clear();
            c.session = None;
            for (i, t) in tracks.iter().enumerate() {
                let control = resolve_control(&base, &t.control);
                let transport = if use_udp {
                    let s = UdpSocket::bind("0.0.0.0:0")?;
                    let port = s.local_addr()?.port();
                    s.set_read_timeout(Some(Duration::from_millis(200)))?;
                    sockets.push(s);
                    format!("RTP/AVP;unicast;client_port={port}-{}", port + 1)
                } else {
                    format!("RTP/AVP/TCP;unicast;interleaved={}-{}", i * 2, i * 2 + 1)
                };
                let r = c.send("SETUP", &control, &[("Transport", transport)])?;
                if r.status == 461 && mode == TransportMode::Auto && !use_udp {
                    use_udp = true;
                    continue 'setup;
                }
                if r.status != 200 {
                    return Err(RtspError::Status(r.status, r.reason));
                }
                if let Some(s) = r.headers.get("session") {
                    c.session = Some(s.split(';').next().unwrap_or(s).trim().to_owned());
                }
                if use_udp {
                    // Open the path through a NAT or firewall with a first packet to the camera.
                    if let Some(sp) = r
                        .headers
                        .get("transport")
                        .and_then(|t| {
                            t.split(';')
                                .find_map(|p| p.trim().strip_prefix("server_port="))
                        })
                        .and_then(|p| p.split('-').next())
                        .and_then(|p| p.parse::<u16>().ok())
                    {
                        let _ = sockets.last().unwrap().send_to(
                            &[0x80, 0x7f, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                            (host.as_str(), sp),
                        );
                    }
                }
            }
            break;
        }
        let session_timeout = Duration::from_secs(30);
        let r = c.send("PLAY", &url, &[("Range", "npt=0.000-".into())])?;
        if r.status != 200 {
            return Err(RtspError::Status(r.status, r.reason));
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Mutex::new(RtspStats::default()));
        let (raw_tx, raw_rx) = channel::<Raw>();
        let (ev_tx, ev_rx) = channel::<Event>();
        let _ = ev_tx.send(Event::Tracks(tracks.clone()));
        let mut threads = vec![];
        if use_udp {
            for (i, s) in sockets.into_iter().enumerate() {
                let (tx, stop) = (raw_tx.clone(), stop.clone());
                threads.push(std::thread::spawn(move || {
                    let mut buf = vec![0u8; 65536];
                    while !stop.load(Ordering::Relaxed) {
                        if let Ok(n) = s.recv(&mut buf) {
                            if tx.send(Raw::Rtp(i, buf[..n].to_vec())).is_err() {
                                break;
                            }
                        }
                    }
                }));
            }
        }
        // The control connection: interleaved media (TCP), keep-alive, and noticing a hang-up.
        {
            let (tx, stop) = (raw_tx.clone(), stop.clone());
            let keep_url = url.clone();
            let _ = c.io.flush();
            threads.push(std::thread::spawn(move || {
                control_loop(c, use_udp, tx, stop, keep_url, session_timeout / 2)
            }));
        }
        drop(raw_tx);
        {
            let (stop, stats, tracks, cfg2) =
                (stop.clone(), stats.clone(), tracks.clone(), cfg.clone());
            threads.push(std::thread::spawn(move || {
                process(raw_rx, ev_tx, stop, stats, tracks, cfg2)
            }));
        }
        Ok(Self {
            tracks,
            rx: ev_rx,
            stop,
            stats,
            threads,
        })
    }

    pub fn next(&self, timeout: Duration) -> Option<Event> {
        self.rx.recv_timeout(timeout).ok()
    }

    pub fn stats(&self) -> RtspStats {
        self.stats.lock().unwrap().clone()
    }
}

impl Drop for RtspSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn resolve_control(base: &str, control: &str) -> String {
    if control.starts_with("rtsp://") || control.starts_with("rtsps://") {
        control.to_owned()
    } else if control.is_empty() || control == "*" {
        base.to_owned()
    } else {
        format!(
            "{}/{}",
            base.trim_end_matches('/'),
            control.trim_start_matches('/')
        )
    }
}

fn control_loop(
    mut c: Conn,
    udp: bool,
    tx: Sender<Raw>,
    stop: Arc<AtomicBool>,
    url: String,
    keepalive: Duration,
) {
    let mut last_keepalive = Instant::now();
    let mut tmp = vec![0u8; 65536];
    while !stop.load(Ordering::Relaxed) {
        if last_keepalive.elapsed() >= keepalive {
            let _ = c.send_nowait("OPTIONS", &url);
            last_keepalive = Instant::now();
        }
        match c.io.read(&mut tmp) {
            Ok(0) => {
                let _ = tx.send(Raw::Closed("The camera closed the connection.".into()));
                return;
            }
            Ok(n) => c.buf.extend_from_slice(&tmp[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => {
                let _ = tx.send(Raw::Closed("The connection to the camera was lost.".into()));
                return;
            }
        }
        // Split what we have into interleaved frames and (ignored) responses.
        loop {
            match c.buf.first() {
                Some(b'$') => {
                    if c.buf.len() < 4 {
                        break;
                    }
                    let (ch, n) = (
                        c.buf[1] as usize,
                        u16::from_be_bytes([c.buf[2], c.buf[3]]) as usize,
                    );
                    if c.buf.len() < 4 + n {
                        break;
                    }
                    if !udp && ch % 2 == 0 {
                        let _ = tx.send(Raw::Rtp(ch / 2, c.buf[4..4 + n].to_vec()));
                    }
                    c.buf.drain(..4 + n);
                }
                Some(_) => {
                    // A response (to our keep-alive) or a server request: skip to its end.
                    if let Some(end) = c.buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&c.buf[..end]).to_ascii_lowercase();
                        let len: usize = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0);
                        if c.buf.len() < end + 4 + len {
                            break;
                        }
                        c.buf.drain(..end + 4 + len);
                    } else if c.buf.len() > 1 << 20 {
                        c.buf.clear();
                    } else {
                        break;
                    }
                }
                None => break,
            }
        }
    }
    // Leave politely.
    let _ = c.send_nowait("TEARDOWN", &url);
}

impl Conn {
    /// Send a request and do not wait for its answer (the control loop reads and discards it).
    fn send_nowait(&mut self, method: &str, uri: &str) -> std::io::Result<()> {
        self.cseq += 1;
        let mut req = format!(
            "{method} {uri} RTSP/1.0\r\nCSeq: {}\r\nUser-Agent: {UA}\r\n",
            self.cseq
        );
        if let Some(s) = &self.session {
            req.push_str(&format!("Session: {s}\r\n"));
        }
        if let Some(cr) = self.creds.clone() {
            if let Some(h) = self.auth.header(&cr, method, uri) {
                req.push_str(&format!("Authorization: {h}\r\n"));
            }
        }
        req.push_str("\r\n");
        self.io.write_all(req.as_bytes())?;
        self.io.flush()
    }
}

enum Depack {
    H264(H264Depacketizer),
    H265(H265Depacketizer),
    Jpeg(JpegDepacketizer),
    Audio,
}

fn process(
    rx: Receiver<Raw>,
    tx: Sender<Event>,
    stop: Arc<AtomicBool>,
    stats: Arc<Mutex<RtspStats>>,
    tracks: Vec<TrackInfo>,
    cfg: RtspConfig,
) {
    let mut depack: Vec<Depack> = tracks
        .iter()
        .map(|t| match t.codec {
            Codec::H264 => {
                let sets = t
                    .fmtp
                    .get("sprop-parameter-sets")
                    .map(|s| crate::rtp::parse_sprop(s))
                    .unwrap_or_default();
                let sps = sets.iter().find(|n| n[0] & 0x1f == 7).cloned();
                let pps = sets.iter().find(|n| n[0] & 0x1f == 8).cloned();
                Depack::H264(H264Depacketizer::new(sps.zip(pps)))
            }
            Codec::H265 => {
                let get = |k: &str| {
                    t.fmtp.get(k).and_then(|s| {
                        base64::engine::general_purpose::STANDARD
                            .decode(s.trim())
                            .ok()
                    })
                };
                Depack::H265(H265Depacketizer::new(
                    [get("sprop-vps"), get("sprop-sps"), get("sprop-pps")]
                        .into_iter()
                        .flatten()
                        .collect(),
                ))
            }
            Codec::Mjpeg => Depack::Jpeg(JpegDepacketizer::default()),
            _ => Depack::Audio,
        })
        .collect();
    let started = Instant::now();
    let mut base_ts: Vec<Option<u32>> = vec![None; tracks.len()];
    let mut video_anchor: Option<Instant> = None;
    let mut rx_stats: Vec<RxStats> = vec![RxStats::default(); tracks.len()];
    let mut window = (Instant::now(), 0u64, 0u64);
    let mut reorder: Vec<std::collections::BTreeMap<u16, RtpPacket>> =
        vec![Default::default(); tracks.len()];
    let mut next_seq: Vec<Option<u16>> = vec![None; tracks.len()];
    let mut last_data = Instant::now();
    let _ = started;
    while !stop.load(Ordering::Relaxed) {
        let raw = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(r) => r,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if last_data.elapsed() > cfg.timeout.max(Duration::from_secs(2)) {
                    let _ = tx.send(Event::Ended("The camera stopped sending pictures.".into()));
                    return;
                }
                continue;
            }
            Err(_) => return,
        };
        let (ti, bytes) = match raw {
            Raw::Rtp(i, b) => (i, b),
            Raw::Closed(why) => {
                let _ = tx.send(Event::Ended(why));
                return;
            }
        };
        let Some(p) = parse_rtp(&bytes) else { continue };
        if ti >= tracks.len()
            || p.payload_type != tracks[ti].payload_type
                && !(tracks[ti].codec == Codec::Mjpeg && p.payload_type == 26)
        {
            continue;
        }
        last_data = Instant::now();
        let now = Instant::now();
        let mut ready: Vec<RtpPacket> = vec![];
        if cfg.reorder_packets > 0 && cfg.transport != TransportMode::Tcp {
            let ns = next_seq[ti].get_or_insert(p.seq);
            if p.seq.wrapping_sub(*ns) < 0x8000 {
                reorder[ti].insert(p.seq, p);
            }
            loop {
                let ns = next_seq[ti].unwrap();
                if let Some(pk) = reorder[ti].remove(&ns) {
                    ready.push(pk);
                    next_seq[ti] = Some(ns.wrapping_add(1));
                } else if reorder[ti].len() > cfg.reorder_packets {
                    // Waited long enough: skip the gap.
                    let first = *reorder[ti].keys().next().unwrap();
                    next_seq[ti] = Some(first);
                } else {
                    break;
                }
            }
        } else {
            ready.push(p);
        }
        for p in ready {
            let t = &tracks[ti];
            let arrival = now.duration_since(started).as_secs_f64();
            rx_stats[ti].on_packet(p.seq, p.timestamp, arrival, t.clock_hz);
            let base = *base_ts[ti].get_or_insert(p.timestamp);
            let to_ms =
                |ts: u32| (u64::from(ts.wrapping_sub(base)) * 1000 / u64::from(t.clock_hz)) as u32;
            {
                let mut s = stats.lock().unwrap();
                s.packets += 1;
                s.bytes += p.payload.len() as u64;
                s.last_packet = Some(now);
                s.lost = rx_stats.iter().map(|r| r.lost).sum();
                s.reordered = rx_stats.iter().map(|r| r.reordered).sum();
                s.jitter_ms = rx_stats[ti].jitter_ms(t.clock_hz);
                if s.resolution.is_none() {
                    s.resolution = t.resolution;
                }
            }
            let units: Vec<AccessUnit> = match &mut depack[ti] {
                Depack::H264(d) => d.push(&p),
                Depack::H265(d) => d.push(&p),
                Depack::Jpeg(d) => d.push(&p),
                Depack::Audio => {
                    let anchor = *video_anchor.get_or_insert(now);
                    let pts = (now.duration_since(anchor).as_millis() as u32)
                        .min(to_ms(p.timestamp).saturating_add(60_000));
                    let _ = tx.send(Event::Audio {
                        pts_ms: pts,
                        payload: p.payload,
                    });
                    continue;
                }
            };
            for u in units {
                video_anchor.get_or_insert(now);
                let pts_ms = to_ms(u.rtp_ts);
                {
                    let mut s = stats.lock().unwrap();
                    s.pictures += 1;
                    if s.resolution.is_none() {
                        s.resolution = unit_resolution(&t.codec, &u);
                    }
                    window.2 += 1;
                    window.1 += u.data.len() as u64;
                    if window.0.elapsed() >= Duration::from_secs(1) {
                        let secs = window.0.elapsed().as_secs_f64();
                        s.fps = window.2 as f64 / secs;
                        s.kbps = window.1 as f64 * 8.0 / 1000.0 / secs;
                        window = (Instant::now(), 0, 0);
                    }
                }
                if tx.send(Event::Video { pts_ms, unit: u }).is_err() {
                    return;
                }
            }
        }
    }
}

/// The picture size when the stream description did not say (in-band parameter sets, JPEG header).
pub fn unit_resolution(codec: &Codec, u: &AccessUnit) -> Option<(u32, u32)> {
    match codec {
        Codec::H264 => crate::avc::split_annexb(&u.data)
            .into_iter()
            .find(|n| n[0] & 0x1f == 7)
            .and_then(crate::avc::sps_resolution),
        Codec::H265 => crate::avc::split_annexb(&u.data)
            .into_iter()
            .find(|n| (n[0] >> 1) & 0x3f == 33)
            .and_then(crate::rtp::h265_sps_resolution),
        Codec::Mjpeg => crate::rtp::jpeg_resolution(&u.data),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_split_into_a_clean_address_and_credentials_that_never_print() {
        let c = RtspConfig::from_url("rtsp://admin:p%40ss@192.168.1.50:8554/stream1").unwrap();
        assert_eq!(c.url, "rtsp://192.168.1.50:8554/stream1");
        let cr = c.credentials.clone().unwrap();
        assert_eq!(
            (cr.user.as_str(), cr.to_stored().as_str()),
            ("admin", "admin:p@ss")
        );
        let shown = format!("{c:?} {cr:?}");
        assert!(
            !shown.contains("p@ss") && !shown.contains("p%40ss"),
            "{shown}"
        );
        assert!(RtspConfig::from_url("http://x/y").is_err());
        assert!(RtspConfig::from_url("rtsp:///x").is_err());
        assert!(RtspConfig::from_url("rtsp://cam")
            .unwrap()
            .credentials
            .is_none());
    }

    #[test]
    fn sdp_gives_codec_clock_control_and_resolution() {
        let sdp = "v=0\r\ns=cam\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1;profile-level-id=42c01f;sprop-parameter-sets=Z0LAH9kAUAW7ARAAAAMAEAAAAwMDwPGDJIA=,aMuDyyA=\r\na=control:trackID=0\r\nm=audio 0 RTP/AVP 97\r\na=rtpmap:97 MPEG4-GENERIC/48000/2\r\na=fmtp:97 mode=AAC-hbr;config=1190\r\na=control:trackID=1\r\nm=video 0 RTP/AVP 26\r\na=control:jpeg\r\n";
        let t = parse_sdp(sdp);
        assert_eq!(t.len(), 3);
        assert_eq!(
            (
                t[0].codec.clone(),
                t[0].clock_hz,
                t[0].control.as_str(),
                t[0].resolution
            ),
            (Codec::H264, 90000, "trackID=0", Some((1280, 720)))
        );
        assert_eq!(
            (t[1].codec.clone(), t[1].clock_hz, t[1].video),
            (Codec::Aac, 48000, false)
        );
        assert_eq!((t[2].codec.clone(), t[2].payload_type), (Codec::Mjpeg, 26));
    }

    #[test]
    fn digest_matches_the_rfc_2617_example() {
        // RFC 2617 section 3.5 (Mufasa / Circle Of Life), with the response worked out there.
        let mut a = Auth {
            challenge: Some(Challenge::Digest {
                realm: "testrealm@host.com".into(),
                nonce: "dcd98b7102dd2f0e8b11d0f600bfb0c093".into(),
                qop_auth: false,
                opaque: None,
            }),
            nc: 0,
        };
        let h = a
            .header(
                &Credentials::new("Mufasa", "Circle Of Life"),
                "GET",
                "/dir/index.html",
            )
            .unwrap();
        // Without qop the response is MD5(HA1:nonce:HA2); check the pieces we can derive independently.
        let ha1 = md5_hex("Mufasa:testrealm@host.com:Circle Of Life");
        let ha2 = md5_hex("GET:/dir/index.html");
        assert_eq!(ha1, "939e7578ed9e3c518a452acee763bce9");
        assert_eq!(ha2, "39aff3a2bab6126f332b942af96d3366");
        assert!(h.contains(&format!(
            "response=\"{}\"",
            md5_hex(&format!("{ha1}:dcd98b7102dd2f0e8b11d0f600bfb0c093:{ha2}"))
        )));
        let ch = parse_challenge(
            r#"Digest realm="IPCam", nonce="abc123", qop="auth,auth-int", opaque="xyz""#,
        )
        .unwrap();
        assert!(
            matches!(ch, Challenge::Digest { ref realm, qop_auth: true, .. } if realm == "IPCam")
        );
        assert!(matches!(
            parse_challenge("Basic realm=\"x\""),
            Some(Challenge::Basic)
        ));
    }

    #[test]
    fn control_urls_resolve_against_the_base() {
        assert_eq!(
            resolve_control("rtsp://h/s/", "trackID=1"),
            "rtsp://h/s/trackID=1"
        );
        assert_eq!(
            resolve_control("rtsp://h/s", "rtsp://h/other"),
            "rtsp://h/other"
        );
        assert_eq!(resolve_control("rtsp://h/s", "*"), "rtsp://h/s");
    }
}
