//! Chromecast through the Google Cast CASTV2 protocol: the sender side for the Default Media
//! Receiver (app id CC1AD845). Messages are protobuf `CastMessage` frames, 4-byte big-endian length
//! first, over TLS to port 8009. A slide is sent by pointing the receiver at a picture URL served by
//! our own [`crate::browser::BrowserServer`] (`LOAD` with `image/png`).
//!
//! Device authentication: [`crate::cast_auth`] challenges the TV and checks its answer against this
//! connection's certificate; Google's Cast root certificates are supplied by the host, so without them
//! the result is "signature only". Plain `connect_tls` still accepts the certificate unchecked.
//!
//! Latency: each slide change is a `LOAD`, so the TV updates in roughly half a second to a second. With
//! [`CastOutput::start_preloading`] the next slide is queued ahead (`QUEUE_INSERT`: the TV downloads it
//! without showing it) and the change is one `QUEUE_UPDATE` jump; a TV that refuses queue messages is
//! detected and driven with plain loads. This is not video streaming: there is no Cast mirroring sender,
//! so animations and motion backgrounds on a Chromecast are limited to slide-by-slide pictures. How fast
//! a particular TV jumps is a manual check.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use studio_slides::output::{OutputError, PresentationOutput};
use studio_slides::Frame;

use crate::browser::BrowserOutput;

pub const DEFAULT_MEDIA_RECEIVER: &str = "CC1AD845";
pub const NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
pub const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
pub const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
pub const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";
pub const SENDER_ID: &str = "sender-snapeye";
pub const PLATFORM_RECEIVER: &str = "receiver-0";
const MAX_MESSAGE: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    Text(String),
    Binary(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastMessage {
    pub source: String,
    pub destination: String,
    pub namespace: String,
    pub payload: Payload,
}

pub(crate) fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

pub(crate) fn put_bytes(out: &mut Vec<u8>, field: u32, data: &[u8]) {
    put_varint(out, ((field << 3) | 2) as u64);
    put_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

impl CastMessage {
    pub fn text(source: &str, dest: &str, ns: &str, v: &Value) -> Self {
        CastMessage {
            source: source.into(),
            destination: dest.into(),
            namespace: ns.into(),
            payload: Payload::Text(v.to_string()),
        }
    }

    /// The protobuf bytes (no length prefix).
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::new();
        put_varint(&mut o, 1 << 3); // protocol_version = CASTV2_1_0 (0)
        put_varint(&mut o, 0);
        put_bytes(&mut o, 2, self.source.as_bytes());
        put_bytes(&mut o, 3, self.destination.as_bytes());
        put_bytes(&mut o, 4, self.namespace.as_bytes());
        put_varint(&mut o, 5 << 3);
        match &self.payload {
            Payload::Text(t) => {
                put_varint(&mut o, 0);
                put_bytes(&mut o, 6, t.as_bytes());
            }
            Payload::Binary(b) => {
                put_varint(&mut o, 1);
                put_bytes(&mut o, 7, b);
            }
        }
        o
    }

    pub fn decode(mut b: &[u8]) -> Result<CastMessage, CastError> {
        fn varint(b: &mut &[u8]) -> Result<u64, CastError> {
            let (mut v, mut shift) = (0u64, 0);
            loop {
                let (&x, rest) = b
                    .split_first()
                    .ok_or(CastError::Protocol("truncated varint".into()))?;
                *b = rest;
                v |= ((x & 0x7F) as u64) << shift;
                if x & 0x80 == 0 {
                    return Ok(v);
                }
                shift += 7;
                if shift > 63 {
                    return Err(CastError::Protocol("varint too long".into()));
                }
            }
        }
        let (mut source, mut dest, mut ns) = (String::new(), String::new(), String::new());
        let (mut ptype, mut text, mut bin) = (0u64, None, None);
        while !b.is_empty() {
            let key = varint(&mut b)?;
            let (field, wire) = (key >> 3, key & 7);
            match wire {
                0 => {
                    let v = varint(&mut b)?;
                    if field == 5 {
                        ptype = v;
                    }
                }
                2 => {
                    let n = varint(&mut b)? as usize;
                    if n > b.len() {
                        return Err(CastError::Protocol("field longer than message".into()));
                    }
                    let (data, rest) = b.split_at(n);
                    b = rest;
                    let s = || String::from_utf8_lossy(data).into_owned();
                    match field {
                        2 => source = s(),
                        3 => dest = s(),
                        4 => ns = s(),
                        6 => text = Some(s()),
                        7 => bin = Some(data.to_vec()),
                        _ => {}
                    }
                }
                _ => return Err(CastError::Protocol(format!("unsupported wire type {wire}"))),
            }
        }
        let payload = if ptype == 1 {
            Payload::Binary(bin.unwrap_or_default())
        } else {
            Payload::Text(text.unwrap_or_default())
        };
        Ok(CastMessage {
            source,
            destination: dest,
            namespace: ns,
            payload,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CastError {
    #[error("the TV did not answer in time")]
    Timeout,
    #[error("connection problem: {0}")]
    Io(String),
    #[error("unexpected Cast data: {0}")]
    Protocol(String),
    #[error("the TV refused: {0}")]
    Refused(String),
}

impl From<io::Error> for CastError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => CastError::Timeout,
            _ => CastError::Io(e.to_string()),
        }
    }
}

pub fn write_message<W: Write>(w: &mut W, m: &CastMessage) -> io::Result<()> {
    let body = m.encode();
    let mut buf = (body.len() as u32).to_be_bytes().to_vec();
    buf.extend_from_slice(&body);
    w.write_all(&buf)?;
    w.flush()
}

pub fn read_message<R: Read>(r: &mut R) -> Result<CastMessage, CastError> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_be_bytes(len) as usize;
    if n > MAX_MESSAGE {
        return Err(CastError::Protocol(format!("message of {n} bytes refused")));
    }
    let mut body = vec![0u8; n];
    r.read_exact(&mut body)?;
    CastMessage::decode(&body)
}

/// A sender session on a connected stream (TLS in production, plain in tests).
pub struct CastSession<S: Read + Write> {
    stream: S,
    request_id: u32,
    pub transport_id: String,
    pub session_id: String,
    media_session_id: Option<u64>,
}

impl<S: Read + Write> CastSession<S> {
    pub(crate) fn stream_mut(&mut self) -> &mut S {
        &mut self.stream
    }

    /// The underlying stream (to read the TLS peer certificate from).
    pub fn stream_ref(&self) -> &S {
        &self.stream
    }

    /// A session on a connected stream without launching the receiver app: for the device-authentication
    /// check, which happens on the platform connection before anything else.
    pub fn open_raw(stream: S) -> Self {
        CastSession {
            stream,
            request_id: 0,
            transport_id: String::new(),
            session_id: String::new(),
            media_session_id: None,
        }
    }

    /// Open the platform connection (`CONNECT` to the platform receiver); the first write also
    /// completes a TLS handshake.
    pub fn touch(&mut self) -> Result<(), CastError> {
        self.send(PLATFORM_RECEIVER, NS_CONNECTION, json!({"type": "CONNECT"}))
    }

    fn send(&mut self, dest: &str, ns: &str, v: Value) -> Result<(), CastError> {
        write_message(
            &mut self.stream,
            &CastMessage::text(SENDER_ID, dest, ns, &v),
        )?;
        Ok(())
    }

    fn next_id(&mut self) -> u32 {
        self.request_id += 1;
        self.request_id
    }

    /// Read until a message of `ty` in `ns` arrives, answering heartbeat pings on the way.
    fn wait_for(
        &mut self,
        ns: &str,
        ty: &str,
        request_id: Option<u32>,
    ) -> Result<Value, CastError> {
        for _ in 0..64 {
            let m = read_message(&mut self.stream)?;
            let Payload::Text(t) = &m.payload else {
                continue;
            };
            let v: Value =
                serde_json::from_str(t).map_err(|e| CastError::Protocol(e.to_string()))?;
            let mty = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
            if m.namespace == NS_HEARTBEAT && mty == "PING" {
                self.send(&m.source, NS_HEARTBEAT, json!({"type": "PONG"}))?;
                continue;
            }
            if m.namespace == NS_CONNECTION && mty == "CLOSE" {
                return Err(CastError::Refused("the TV closed the connection".into()));
            }
            if matches!(
                mty,
                "LAUNCH_ERROR" | "LOAD_FAILED" | "LOAD_CANCELLED" | "INVALID_REQUEST"
            ) {
                return Err(CastError::Refused(
                    v.get("reason")
                        .and_then(|r| r.as_str())
                        .unwrap_or(mty)
                        .to_owned(),
                ));
            }
            if m.namespace == ns
                && mty == ty
                && request_id
                    .map(|r| v.get("requestId").and_then(|x| x.as_u64()) == Some(r as u64))
                    .unwrap_or(true)
            {
                return Ok(v);
            }
        }
        Err(CastError::Protocol(format!("no {ty} after many messages")))
    }

    /// Connect to the platform, launch the Default Media Receiver and connect to its transport.
    pub fn open(stream: S) -> Result<Self, CastError> {
        let mut s = CastSession::open_raw(stream);
        s.touch()?;
        s.launch()?;
        Ok(s)
    }

    /// Launch the Default Media Receiver on an already connected platform session.
    pub(crate) fn launch(&mut self) -> Result<(), CastError> {
        let s = self;
        let id = s.next_id();
        s.send(
            PLATFORM_RECEIVER,
            NS_RECEIVER,
            json!({"type": "LAUNCH", "appId": DEFAULT_MEDIA_RECEIVER, "requestId": id}),
        )?;
        let status = loop {
            let st = s.wait_for(NS_RECEIVER, "RECEIVER_STATUS", None)?;
            if let Some(app) = st["status"]["applications"]
                .as_array()
                .and_then(|a| a.iter().find(|x| x["appId"] == DEFAULT_MEDIA_RECEIVER))
            {
                break app.clone();
            }
        };
        s.transport_id = status["transportId"]
            .as_str()
            .ok_or(CastError::Protocol("no transportId".into()))?
            .to_owned();
        s.session_id = status["sessionId"].as_str().unwrap_or("").to_owned();
        let t = s.transport_id.clone();
        s.send(&t, NS_CONNECTION, json!({"type": "CONNECT"}))?;
        Ok(())
    }

    /// Show a picture the receiver fetches from `url`.
    pub fn load_image(&mut self, url: &str, content_type: &str) -> Result<(), CastError> {
        let id = self.next_id();
        let t = self.transport_id.clone();
        self.send(
            &t,
            NS_MEDIA,
            json!({
                "type": "LOAD", "requestId": id, "sessionId": self.session_id, "autoplay": true, "currentTime": 0,
                "media": {"contentId": url, "streamType": "NONE", "contentType": content_type}
            }),
        )?;
        self.wait_for(NS_MEDIA, "MEDIA_STATUS", None)?;
        Ok(())
    }

    fn media_session_id(v: &Value) -> Option<u64> {
        v["status"].get(0)?["mediaSessionId"].as_u64()
    }

    fn queue_item_ids(&mut self) -> Result<Vec<u64>, CastError> {
        let id = self.next_id();
        let t = self.transport_id.clone();
        self.send(
            &t,
            NS_MEDIA,
            json!({"type": "QUEUE_GET_ITEM_IDS", "requestId": id, "mediaSessionId": self.media_session_id.unwrap_or(0)}),
        )?;
        let v = self.wait_for(NS_MEDIA, "QUEUE_ITEM_IDS", Some(id))?;
        Ok(v["itemIds"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_u64()).collect())
            .unwrap_or_default())
    }

    fn queue_item(url: &str, content_type: &str) -> Value {
        json!({"media": {"contentId": url, "streamType": "NONE", "contentType": content_type},
               "autoplay": true, "preloadTime": 0})
    }

    /// Start a queue with one picture, shown now. Returns its item id. The queue lets the next slide
    /// be loaded ahead and shown by a jump (see [`CastSession::queue_insert`], [`CastSession::queue_jump`]).
    pub fn queue_load(&mut self, url: &str, content_type: &str) -> Result<u64, CastError> {
        let id = self.next_id();
        let t = self.transport_id.clone();
        self.send(
            &t,
            NS_MEDIA,
            json!({"type": "QUEUE_LOAD", "requestId": id, "sessionId": self.session_id,
                   "items": [Self::queue_item(url, content_type)], "startIndex": 0, "repeatMode": "REPEAT_OFF"}),
        )?;
        let st = self.wait_for(NS_MEDIA, "MEDIA_STATUS", None)?;
        self.media_session_id = Self::media_session_id(&st);
        self.queue_item_ids()?
            .last()
            .copied()
            .ok_or_else(|| CastError::Protocol("the TV listed no queue items".into()))
    }

    /// Add a picture at the end of the queue so the TV fetches it now, without showing it.
    pub fn queue_insert(&mut self, url: &str, content_type: &str) -> Result<u64, CastError> {
        let id = self.next_id();
        let t = self.transport_id.clone();
        self.send(
            &t,
            NS_MEDIA,
            json!({"type": "QUEUE_INSERT", "requestId": id, "sessionId": self.session_id,
                   "mediaSessionId": self.media_session_id.unwrap_or(0),
                   "items": [Self::queue_item(url, content_type)]}),
        )?;
        self.wait_for(NS_MEDIA, "MEDIA_STATUS", None)?;
        self.queue_item_ids()?
            .last()
            .copied()
            .ok_or_else(|| CastError::Protocol("the TV listed no queue items".into()))
    }

    /// Show a queued picture now.
    pub fn queue_jump(&mut self, item_id: u64) -> Result<(), CastError> {
        let id = self.next_id();
        let t = self.transport_id.clone();
        self.send(
            &t,
            NS_MEDIA,
            json!({"type": "QUEUE_UPDATE", "requestId": id, "sessionId": self.session_id,
                   "mediaSessionId": self.media_session_id.unwrap_or(0), "currentItemId": item_id}),
        )?;
        self.wait_for(NS_MEDIA, "MEDIA_STATUS", None)?;
        Ok(())
    }

    /// Drop pictures already shown so the queue stays short.
    pub fn queue_remove(&mut self, item_ids: &[u64]) -> Result<(), CastError> {
        if item_ids.is_empty() {
            return Ok(());
        }
        let id = self.next_id();
        let t = self.transport_id.clone();
        self.send(
            &t,
            NS_MEDIA,
            json!({"type": "QUEUE_REMOVE", "requestId": id, "sessionId": self.session_id,
                   "mediaSessionId": self.media_session_id.unwrap_or(0), "itemIds": item_ids}),
        )?;
        self.wait_for(NS_MEDIA, "MEDIA_STATUS", None)?;
        Ok(())
    }

    /// Answer heartbeat and send our own so the TV keeps the session; call about every 5 seconds.
    pub fn heartbeat(&mut self) -> Result<(), CastError> {
        self.send(PLATFORM_RECEIVER, NS_HEARTBEAT, json!({"type": "PING"}))
    }

    /// Leave politely.
    pub fn close(mut self) {
        let t = self.transport_id.clone();
        let _ = self.send(&t, NS_CONNECTION, json!({"type": "CLOSE"}));
        let _ = self.send(PLATFORM_RECEIVER, NS_CONNECTION, json!({"type": "CLOSE"}));
    }
}

#[derive(Debug)]
struct AcceptAny(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

pub type TlsStream = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

/// Connect to a Cast device over TLS (certificate not verified; see the module notes).
pub fn connect_tls(addr: SocketAddr, timeout: Duration) -> Result<TlsStream, CastError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| CastError::Io(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
        .with_no_client_auth();
    let tcp = TcpStream::connect_timeout(&addr, timeout)?;
    tcp.set_read_timeout(Some(timeout))?;
    tcp.set_write_timeout(Some(timeout))?;
    let name = rustls::pki_types::ServerName::IpAddress(addr.ip().into());
    let conn = rustls::ClientConnection::new(Arc::new(cfg), name)
        .map_err(|e| CastError::Io(e.to_string()))?;
    Ok(rustls::StreamOwned::new(conn, tcp))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CastDevice {
    pub name: String,
    pub model: String,
    pub id: String,
    pub addr: IpAddr,
    pub port: u16,
}

/// A Cast output: publishes each slide as a picture through the picture server and tells the TV to
/// load the new URL. A worker thread owns the TV connection and always loads the newest slide, so a
/// slow TV skips ahead instead of falling behind.
///
/// With [`CastOutput::start_preloading`] the TV is also given the *next* slide's picture ahead of time
/// (a queue item it fetches but does not show), and the change is one jump message. A TV that refuses
/// queue messages is detected on the first refusal and driven with plain loads from then on.
pub struct CastOutput<S: Read + Write + Send + 'static> {
    pic: BrowserOutput,
    next: Option<(BrowserOutput, String)>,
    shared: Arc<(Mutex<Pending>, Condvar)>,
    label: String,
    frame_base: String,
    _marker: std::marker::PhantomData<S>,
}

#[derive(Default)]
struct Pending {
    /// (url, picture hash) to show now
    show: Option<(String, u64)>,
    /// (url, picture hash) of the next slide, to load ahead
    prefetch: Option<(String, u64)>,
    stop: bool,
    last_error: Option<String>,
    loaded: u64,
    jumped: u64,
    queue_refused: bool,
}

fn picture_hash(f: &Frame) -> u64 {
    f.rgba.iter().fold(
        0xcbf29ce484222325u64 ^ ((f.width as u64) << 32 | f.height as u64),
        |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3),
    )
}

/// What the worker knows about the TV's queue.
#[derive(Default)]
struct QueueState {
    /// the item on screen
    shown: Option<u64>,
    /// the loaded-ahead item: (picture hash, item id)
    staged: Option<(u64, u64)>,
    refused: bool,
}

fn worker<S: Read + Write + Send + 'static>(
    mut session: CastSession<S>,
    sh: Arc<(Mutex<Pending>, Condvar)>,
    preload: bool,
) {
    let mut q = QueueState {
        refused: !preload,
        ..Default::default()
    };
    loop {
        enum Job {
            Show(String, u64),
            Prefetch(String, u64),
        }
        let job = {
            let (m, cv) = &*sh;
            let mut p = m.lock().expect("pending");
            while p.show.is_none() && p.prefetch.is_none() && !p.stop {
                let (g, t) = cv.wait_timeout(p, Duration::from_secs(5)).expect("pending");
                p = g;
                if t.timed_out() && p.show.is_none() && p.prefetch.is_none() {
                    if let Err(e) = session.heartbeat() {
                        p.last_error = Some(e.to_string());
                        return;
                    }
                }
            }
            if p.stop {
                break;
            }
            // showing the newest slide comes before loading ahead
            if let Some((u, h)) = p.show.take() {
                Job::Show(u, h)
            } else {
                let (u, h) = p.prefetch.take().expect("a job");
                Job::Prefetch(u, h)
            }
        };
        let result: Result<bool, CastError> = match job {
            Job::Show(url, hash) => show(&mut session, &mut q, &url, hash).map(|jumped| {
                let (m, _) = &*sh;
                let mut p = m.lock().expect("pending");
                p.loaded += 1;
                if jumped {
                    p.jumped += 1;
                }
                p.queue_refused = q.refused && preload;
                true
            }),
            Job::Prefetch(url, hash) => {
                if q.refused || q.shown.is_none() {
                    Ok(false)
                } else {
                    match session.queue_insert(&url, "image/png") {
                        Ok(id) => {
                            // anything staged before is stale
                            let old = q.staged.replace((hash, id)).map(|x| x.1);
                            if let Some(old) = old {
                                let _ = session.queue_remove(&[old]);
                            }
                            Ok(true)
                        }
                        Err(CastError::Refused(_)) => {
                            q.refused = true;
                            sh.0.lock().expect("pending").queue_refused = true;
                            Ok(false)
                        }
                        Err(e) => Err(e),
                    }
                }
            }
        };
        if let Err(e) = result {
            sh.0.lock().expect("pending").last_error = Some(e.to_string());
            return;
        }
    }
    session.close();
}

/// Put a picture on the TV: jump to it if it is already staged, else load it. Returns whether it was a jump.
fn show<S: Read + Write>(
    session: &mut CastSession<S>,
    q: &mut QueueState,
    url: &str,
    hash: u64,
) -> Result<bool, CastError> {
    if !q.refused {
        if let Some((h, id)) = q.staged {
            if h == hash {
                match session.queue_jump(id) {
                    Ok(()) => {
                        if let Some(old) = q.shown.replace(id) {
                            let _ = session.queue_remove(&[old]);
                        }
                        q.staged = None;
                        return Ok(true);
                    }
                    Err(CastError::Refused(_)) => q.refused = true,
                    Err(e) => return Err(e),
                }
            }
        }
        if !q.refused {
            match session.queue_load(url, "image/png") {
                Ok(id) => {
                    q.shown = Some(id);
                    q.staged = None;
                    return Ok(false);
                }
                Err(CastError::Refused(_)) => q.refused = true,
                Err(e) => return Err(e),
            }
        }
    }
    session.load_image(url, "image/png")?;
    Ok(false)
}

impl<S: Read + Write + Send + 'static> CastOutput<S> {
    /// `frame_url` is the picture server's URL for the view `pic` publishes to, reachable from the TV.
    pub fn start(
        label: &str,
        session: CastSession<S>,
        pic: BrowserOutput,
        frame_url: String,
    ) -> Self {
        Self::build(label, session, pic, frame_url, None)
    }

    /// Like [`CastOutput::start`], and also loads the next slide ahead through a second picture view
    /// (`next_pic`, published at `next_url`), so a slide change is a jump instead of a fetch.
    pub fn start_preloading(
        label: &str,
        session: CastSession<S>,
        pic: BrowserOutput,
        frame_url: String,
        next_pic: BrowserOutput,
        next_url: String,
    ) -> Self {
        Self::build(label, session, pic, frame_url, Some((next_pic, next_url)))
    }

    fn build(
        label: &str,
        session: CastSession<S>,
        pic: BrowserOutput,
        frame_url: String,
        next: Option<(BrowserOutput, String)>,
    ) -> Self {
        let shared: Arc<(Mutex<Pending>, Condvar)> = Arc::default();
        let sh = shared.clone();
        let preload = next.is_some();
        std::thread::spawn(move || worker(session, sh, preload));
        CastOutput {
            pic,
            next,
            shared,
            label: label.into(),
            frame_base: frame_url,
            _marker: std::marker::PhantomData,
        }
    }

    /// How many slides the TV confirmed.
    pub fn loaded(&self) -> u64 {
        self.shared.0.lock().expect("pending").loaded
    }

    /// How many of those were a jump to a slide the TV already had.
    pub fn jumped(&self) -> u64 {
        self.shared.0.lock().expect("pending").jumped
    }

    /// The TV refused queue messages, so slides are sent as plain loads.
    pub fn queue_refused(&self) -> bool {
        self.shared.0.lock().expect("pending").queue_refused
    }
}

/// The URL for slide `seq`: a fresh query value so the TV never reuses a cached picture.
pub fn frame_url_for(base: &str, seq: u64) -> String {
    format!("{base}&n={seq}")
}

impl<S: Read + Write + Send + 'static> Drop for CastOutput<S> {
    fn drop(&mut self) {
        let (m, cv) = &*self.shared;
        m.lock().expect("pending").stop = true;
        cv.notify_all();
    }
}

impl<S: Read + Write + Send + 'static> PresentationOutput for CastOutput<S> {
    fn label(&self) -> String {
        format!("Chromecast {}", self.label)
    }
    fn size(&self) -> (u32, u32) {
        self.pic.size()
    }
    fn present(&mut self, frame: &Frame, seq: u64) -> Result<(), OutputError> {
        self.pic.present(frame, seq)?;
        let hash = picture_hash(frame);
        let (m, cv) = &*self.shared;
        let mut p = m.lock().expect("pending");
        if let Some(e) = &p.last_error {
            return Err(OutputError::Failed(e.clone()));
        }
        p.show = Some((frame_url_for(&self.frame_base, seq), hash));
        drop(p);
        cv.notify_all();
        Ok(())
    }
    fn wants_prefetch(&self) -> bool {
        self.next.is_some()
    }
    fn prefetch(&mut self, next: &Frame) {
        let Some((pic, base)) = &mut self.next else {
            return;
        };
        let hash = picture_hash(next);
        if pic.present(next, hash).is_err() {
            return;
        }
        let (m, cv) = &*self.shared;
        m.lock().expect("pending").prefetch = Some((frame_url_for(base, hash), hash));
        cv.notify_all();
    }
}
