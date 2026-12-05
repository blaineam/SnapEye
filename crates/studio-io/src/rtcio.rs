//! WebRTC for Studio, on `webrtc-rs`: receiving a phone or browser as a source, and publishing
//! the program with WHIP (the HTTP offer/answer ingest used by WebRTC streaming services).
//!
//! - [`Receiver`] makes the offer (video and audio receive-only), gives it as a `phone.js` code,
//!   takes the answer code that comes back, and delivers H.264 access units and Opus packets.
//! - [`WhipPublisher`] sends H.264 video to a WHIP endpoint and implements
//!   [`Publisher`](crate::stream::Publisher), so the same supervisor, backup and reconnect logic
//!   drives it. WebRTC carries Opus, not AAC: audio is not sent until Studio has an Opus encoder
//!   (the packets of the mixer's AAC cannot be repackaged), and that is stated in the release gate.
//!
//! Peers use a private tokio runtime, so callers stay synchronous. ICE uses host candidates on
//! the interfaces given (and STUN only if asked): fine on a venue network, which is the point.

use crate::phone_code::{self, Description};
use crate::rtmp::RtmpError;
use crate::stream::{Packet, Publisher};
use async_trait::async_trait;
use bytes::Bytes;
use rtc::interceptor::Registry;
use rtc::media::io::h26x_writer::H26xWriter;
use rtc::media::io::Writer;
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors;
use rtc::peer_connection::configuration::media_engine::{
    MediaEngine, MIME_TYPE_H264, MIME_TYPE_OPUS,
};
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};
use rtc::rtp_transceiver::{RTCRtpTransceiverDirection, RTCRtpTransceiverInit};
use std::sync::mpsc::{channel as std_channel, Receiver as StdReceiver, Sender as StdSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCIceGatheringState,
    RTCPeerConnectionState,
};
use webrtc::runtime::{channel, Runtime, Sender};

const H264_FMTP: &str = "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f";

fn err(e: impl std::fmt::Display) -> RtmpError {
    RtmpError::Io(std::io::Error::other(e.to_string()))
}

/// What arrives from a remote peer.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// One H.264 access unit in Annex B form, with its RTP timestamp (90 kHz).
    Video {
        rtp_ts: u32,
        annexb: Vec<u8>,
    },
    /// One Opus packet, with its RTP timestamp (48 kHz).
    Audio {
        rtp_ts: u32,
        opus: Vec<u8>,
    },
    Connected,
    Closed,
}

/// A byte sink the RTP writer fills and the reader drains.
#[derive(Clone, Default)]
struct SharedBuf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for SharedBuf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn codecs() -> (RTCRtpCodecParameters, RTCRtpCodecParameters) {
    let video = RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: MIME_TYPE_H264.to_owned(),
            clock_rate: 90000,
            channels: 0,
            sdp_fmtp_line: H264_FMTP.to_owned(),
            rtcp_feedback: vec![],
        },
        payload_type: 102,
    };
    let audio = RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: MIME_TYPE_OPUS.to_owned(),
            clock_rate: 48000,
            channels: 2,
            sdp_fmtp_line: String::new(),
            rtcp_feedback: vec![],
        },
        payload_type: 111,
    };
    (video, audio)
}

#[derive(Clone)]
struct Handler {
    runtime: Arc<dyn Runtime>,
    gathered: Sender<()>,
    events: StdSender<Incoming>,
}

#[async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.gathered.try_send(());
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        match state {
            RTCPeerConnectionState::Connected => {
                let _ = self.events.send(Incoming::Connected);
            }
            RTCPeerConnectionState::Failed
            | RTCPeerConnectionState::Disconnected
            | RTCPeerConnectionState::Closed => {
                let _ = self.events.send(Incoming::Closed);
            }
            _ => {}
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        let kind = track.kind().await;
        let events = self.events.clone();
        if kind == RtpCodecKind::Video {
            self.runtime.spawn(Box::pin(async move {
                let buf = SharedBuf::default();
                let mut writer = H26xWriter::new(buf.clone(), false);
                let mut au: Vec<u8> = vec![];
                while let Some(evt) = track.poll().await {
                    if let TrackRemoteEvent::OnRtpPacket(p) = evt {
                        // The writer appends Annex B data to its buffer; take it per packet.
                        if writer.write_rtp(&p).is_err() {
                            continue;
                        }
                        au.extend(std::mem::take(&mut *buf.0.lock().unwrap()));
                        if p.header.marker && !au.is_empty() {
                            let _ = events.send(Incoming::Video {
                                rtp_ts: p.header.timestamp,
                                annexb: std::mem::take(&mut au),
                            });
                        }
                    }
                }
            }));
        } else {
            self.runtime.spawn(Box::pin(async move {
                while let Some(evt) = track.poll().await {
                    if let TrackRemoteEvent::OnRtpPacket(p) = evt {
                        let _ = events.send(Incoming::Audio {
                            rtp_ts: p.header.timestamp,
                            opus: p.payload.to_vec(),
                        });
                    }
                }
            }));
        }
    }
}

struct Core {
    rt: tokio::runtime::Runtime,
    pc: Arc<dyn PeerConnection>,
    gathered: Mutex<webrtc::runtime::Receiver<()>>,
    events: Mutex<StdReceiver<Incoming>>,
}

async fn build(
    want_video: bool,
    want_audio: bool,
    udp: &str,
    stun: Option<&str>,
) -> Result<
    (
        Arc<dyn PeerConnection>,
        webrtc::runtime::Receiver<()>,
        StdReceiver<Incoming>,
    ),
    RtmpError,
> {
    let (video, audio) = codecs();
    let mut engine = MediaEngine::default();
    if want_video {
        engine
            .register_codec(video, RtpCodecKind::Video)
            .map_err(err)?;
    }
    if want_audio {
        engine
            .register_codec(audio, RtpCodecKind::Audio)
            .map_err(err)?;
    }
    let registry = register_default_interceptors(Registry::new(), &mut engine).map_err(err)?;
    let mut cfg = RTCConfigurationBuilder::new();
    if let Some(s) = stun {
        cfg = cfg.with_ice_servers(vec![rtc::peer_connection::transport::RTCIceServer {
            urls: vec![s.to_owned()],
            ..Default::default()
        }]);
    }
    let (gtx, grx) = channel::<()>(1);
    let (etx, erx) = std_channel();
    let runtime = webrtc::runtime::default_runtime().ok_or_else(|| err("no async runtime"))?;
    let handler = Arc::new(Handler {
        runtime: runtime.clone(),
        gathered: gtx,
        events: etx,
    });
    let pc = PeerConnectionBuilder::new()
        .with_configuration(cfg.build())
        .with_media_engine(engine)
        .with_interceptor_registry(registry)
        .with_handler(handler)
        .with_runtime(runtime)
        .with_udp_addrs(vec![udp.to_owned()])
        .build()
        .await
        .map_err(err)?;
    Ok((Arc::new(pc), grx, erx))
}

fn new_rt() -> Result<tokio::runtime::Runtime, RtmpError> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(err)
}

impl Core {
    // Only one thread waits at a time (the owner of the peer), so holding the lock is fine.
    #[allow(clippy::await_holding_lock)]
    fn wait_gathered(&self, timeout: Duration) {
        let g = &self.gathered;
        self.rt.block_on(async {
            let mut g = g.lock().unwrap();
            let _ = tokio::time::timeout(timeout, g.recv()).await;
        });
    }
}

/// The computer's side of a phone or browser source.
pub struct Receiver {
    core: Core,
}

impl Receiver {
    /// Make an offer that receives one video and one audio track. `udp` is the local address
    /// to listen on (`"0.0.0.0:0"` for any interface, `"127.0.0.1:0"` in tests).
    pub fn offer(udp: &str) -> Result<(Self, String), RtmpError> {
        let rt = new_rt()?;
        let udp = udp.to_owned();
        let (pc, grx, erx) = rt.block_on(build(true, true, &udp, None))?;
        let core = Core {
            rt,
            pc,
            gathered: Mutex::new(grx),
            events: Mutex::new(erx),
        };
        let pc = core.pc.clone();
        core.rt.block_on(async {
            for kind in [RtpCodecKind::Video, RtpCodecKind::Audio] {
                pc.add_transceiver_from_kind(
                    kind,
                    Some(RTCRtpTransceiverInit {
                        direction: RTCRtpTransceiverDirection::Recvonly,
                        ..Default::default()
                    }),
                )
                .await
                .map_err(err)?;
            }
            let offer = pc.create_offer(None).await.map_err(err)?;
            pc.set_local_description(offer).await.map_err(err)?;
            Ok::<(), RtmpError>(())
        })?;
        core.wait_gathered(Duration::from_secs(5));
        let sdp = core
            .rt
            .block_on(core.pc.local_description())
            .ok_or_else(|| err("no local description"))?
            .sdp;
        let code = phone_code::encode(&Description {
            kind: "offer".into(),
            sdp,
        });
        Ok((Self { core }, code))
    }

    /// Be the answering side of an offer (WHIP server role, and tests): `offer_sdp` is the SDP
    /// text; returns the receiver and the answer's SDP text.
    pub fn answer(udp: &str, offer_sdp: &str) -> Result<(Self, String), RtmpError> {
        let rt = new_rt()?;
        let udp = udp.to_owned();
        let (pc, grx, erx) = rt.block_on(build(true, true, &udp, None))?;
        let core = Core {
            rt,
            pc,
            gathered: Mutex::new(grx),
            events: Mutex::new(erx),
        };
        let offer = RTCSessionDescription::offer(offer_sdp.to_owned()).map_err(err)?;
        let pc = core.pc.clone();
        core.rt.block_on(async {
            pc.set_remote_description(offer).await.map_err(err)?;
            let a = pc.create_answer(None).await.map_err(err)?;
            pc.set_local_description(a).await.map_err(err)
        })?;
        core.wait_gathered(Duration::from_secs(5));
        let sdp = core
            .rt
            .block_on(core.pc.local_description())
            .ok_or_else(|| err("no local description"))?
            .sdp;
        Ok((Self { core }, sdp))
    }

    /// The phone's answer code came back.
    pub fn accept_answer(&self, code: &str) -> Result<(), RtmpError> {
        let d = phone_code::decode(code).map_err(err)?;
        if d.kind != "answer" {
            return Err(err(
                "that is the computer's own code; paste the one the phone shows",
            ));
        }
        let answer = RTCSessionDescription::answer(d.sdp).map_err(err)?;
        self.core
            .rt
            .block_on(self.core.pc.set_remote_description(answer))
            .map_err(err)
    }

    /// Next thing from the phone, waiting up to `timeout`.
    pub fn next(&self, timeout: Duration) -> Option<Incoming> {
        self.core.events.lock().unwrap().recv_timeout(timeout).ok()
    }

    pub fn close(self) {
        let pc = self.core.pc.clone();
        let _ = self.core.rt.block_on(pc.close());
    }
}

/// A sending peer: the phone's role in tests (answering a code), and the WHIP publisher's engine.
pub struct PhoneSender {
    core: Core,
    video: Arc<TrackLocalStaticSample>,
    video_pt: u8,
    video_ssrc: u32,
    audio: Arc<TrackLocalStaticSample>,
    audio_pt: u8,
    audio_ssrc: u32,
    last_video: Option<Instant>,
}

fn track(
    kind: RtpCodecKind,
    codec: &RTCRtpCodecParameters,
    ssrc: u32,
) -> Result<Arc<TrackLocalStaticSample>, RtmpError> {
    let t = TrackLocalStaticSample::new(
        Instant::now(),
        MediaStreamTrack::new(
            format!("snapeye-stream-{kind}"),
            format!("snapeye-track-{kind}"),
            format!("snapeye-label-{kind}"),
            kind,
            vec![RTCRtpEncodingParameters {
                rtp_coding_parameters: RTCRtpCodingParameters {
                    ssrc: Some(ssrc),
                    ..Default::default()
                },
                codec: codec.rtp_codec.clone(),
                ..Default::default()
            }],
        ),
    )
    .map_err(err)?;
    Ok(Arc::new(t))
}

impl PhoneSender {
    async fn create(udp: &str) -> Result<Self, RtmpError> {
        let (pc, grx, erx) = build(true, true, udp, None).await?;
        let (vc, ac) = codecs();
        let (vs, as_) = random_ssrc_pair();
        let video = track(RtpCodecKind::Video, &vc, vs)?;
        let audio = track(RtpCodecKind::Audio, &ac, as_)?;
        pc.add_track(video.clone() as Arc<dyn TrackLocal>)
            .await
            .map_err(err)?;
        pc.add_track(audio.clone() as Arc<dyn TrackLocal>)
            .await
            .map_err(err)?;
        let rt = tokio::runtime::Handle::current();
        let _ = rt;
        Ok(Self {
            core: Core {
                rt: new_rt()?,
                pc,
                gathered: Mutex::new(grx),
                events: Mutex::new(erx),
            },
            video,
            video_pt: vc.payload_type,
            video_ssrc: vs,
            audio,
            audio_pt: ac.payload_type,
            audio_ssrc: as_,
            last_video: None,
        })
    }

    /// Answer a phone.js-style offer code (used by tests as the "phone"). Returns the answer code.
    pub fn answer(udp: &str, offer_code: &str) -> Result<(Self, String), RtmpError> {
        let rt = new_rt()?;
        let udp = udp.to_owned();
        let mut me = rt.block_on(Self::create(&udp))?;
        me.core.rt = rt;
        let d = phone_code::decode(offer_code).map_err(err)?;
        let offer = RTCSessionDescription::offer(d.sdp).map_err(err)?;
        let pc = me.core.pc.clone();
        me.core.rt.block_on(async {
            pc.set_remote_description(offer).await.map_err(err)?;
            let a = pc.create_answer(None).await.map_err(err)?;
            pc.set_local_description(a).await.map_err(err)
        })?;
        me.core.wait_gathered(Duration::from_secs(5));
        let sdp = me
            .core
            .rt
            .block_on(me.core.pc.local_description())
            .ok_or_else(|| err("no local description"))?
            .sdp;
        Ok((
            me,
            phone_code::encode(&Description {
                kind: "answer".into(),
                sdp,
            }),
        ))
    }

    /// Make an offer (WHIP: the endpoint answers it). Returns the SDP text.
    fn make_offer(&self) -> Result<String, RtmpError> {
        let pc = self.core.pc.clone();
        self.core.rt.block_on(async {
            let o = pc.create_offer(None).await.map_err(err)?;
            pc.set_local_description(o).await.map_err(err)
        })?;
        self.core.wait_gathered(Duration::from_secs(5));
        Ok(self
            .core
            .rt
            .block_on(self.core.pc.local_description())
            .ok_or_else(|| err("no local description"))?
            .sdp)
    }

    fn set_answer(&self, sdp: String) -> Result<(), RtmpError> {
        let a = RTCSessionDescription::answer(sdp).map_err(err)?;
        self.core
            .rt
            .block_on(self.core.pc.set_remote_description(a))
            .map_err(err)
    }

    /// Wait for the connection to come up.
    pub fn wait_connected(&self, timeout: Duration) -> bool {
        let t = Instant::now();
        while t.elapsed() < timeout {
            match self
                .core
                .events
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_millis(50))
            {
                Ok(Incoming::Connected) => return true,
                Ok(Incoming::Closed) => return false,
                _ => {}
            }
        }
        false
    }

    /// Send one H.264 access unit (Annex B, SPS/PPS included on keyframes).
    pub fn send_video(&mut self, annexb: &[u8], duration: Duration) -> Result<(), RtmpError> {
        let (track, pt, ssrc) = (self.video.clone(), self.video_pt, self.video_ssrc);
        let data = Bytes::copy_from_slice(annexb);
        self.last_video = Some(Instant::now());
        self.core
            .rt
            .block_on(async move {
                track
                    .sample_writer(ssrc, pt)
                    .write_sample(&Sample {
                        data,
                        duration,
                        ..Sample::new(Instant::now())
                    })
                    .await
            })
            .map_err(err)
    }

    pub fn send_audio(&mut self, opus: &[u8], duration: Duration) -> Result<(), RtmpError> {
        let (track, pt, ssrc) = (self.audio.clone(), self.audio_pt, self.audio_ssrc);
        let data = Bytes::copy_from_slice(opus);
        self.core
            .rt
            .block_on(async move {
                track
                    .sample_writer(ssrc, pt)
                    .write_sample(&Sample {
                        data,
                        duration,
                        ..Sample::new(Instant::now())
                    })
                    .await
            })
            .map_err(err)
    }

    pub fn closed(&self) -> bool {
        matches!(
            self.core.events.lock().unwrap().try_recv(),
            Ok(Incoming::Closed)
        )
    }

    pub fn close(self) {
        let pc = self.core.pc.clone();
        let _ = self.core.rt.block_on(pc.close());
    }
}

/// Two different random RTP stream identifiers (SSRCs) for one connection, from the operating
/// system's random source; neither is zero. They name the picture and sound streams and are not
/// secret: nothing is derived from a fixed value.
fn random_ssrc_pair() -> (u32, u32) {
    let one = || loop {
        let mut b = [0u8; 4];
        if getrandom::fill(&mut b).is_ok() {
            let v = u32::from_be_bytes(b);
            if v != 0 {
                return v;
            }
        }
    };
    let first = one();
    loop {
        let second = one();
        if second != first {
            return (first, second);
        }
    }
}

/// WHIP output: `POST` an SDP offer, apply the SDP answer, send media, `DELETE` the resource.
pub struct WhipPublisher {
    peer: Option<PhoneSender>,
    resource: Option<(String, String, u16, bool)>, // path, host, port, secure
    token: Option<String>,
    sps_pps: Option<Vec<u8>>,
    bytes: u64,
    last_pts: Option<u32>,
}

/// One HTTP request to a WHIP server.
struct HttpReq<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    method: &'a str,
    path: &'a str,
    token: Option<&'a str>,
    content_type: Option<&'a str>,
    body: &'a str,
}

struct HttpReply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

/// Minimal HTTP/1.1 request.
fn http(r: &HttpReq) -> Result<HttpReply, RtmpError> {
    use std::io::{Read, Write};
    let mut io: Box<dyn crate::rtmp::Transport> = if r.secure {
        crate::tls::connect(
            r.host,
            r.port,
            Duration::from_secs(10),
            crate::tls::client_config(&[]),
        )?
    } else {
        Box::new(crate::rtmp::tcp_connect(
            r.host,
            r.port,
            Duration::from_secs(10),
        )?)
    };
    let auth = r
        .token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let ct = r
        .content_type
        .map(|c| format!("Content-Type: {c}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\n{auth}{ct}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        r.method,
        r.path,
        r.host,
        r.body.len(),
        r.body
    );
    io.write_all(req.as_bytes())?;
    io.flush()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    // Read until the server closes (we asked it to) or stops talking.
    while let Ok(n) = io.read(&mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let text = String::from_utf8_lossy(&out).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .ok_or_else(|| err("the WHIP server did not answer"))?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    Ok(HttpReply {
        status,
        headers,
        body: body.to_owned(),
    })
}

struct Url {
    secure: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_url(u: &str) -> Result<Url, RtmpError> {
    let bad = || RtmpError::BadUrl("not a WHIP address".into());
    let (secure, rest) = match (u.strip_prefix("https://"), u.strip_prefix("http://")) {
        (Some(r), _) => (true, r),
        (_, Some(r)) => (false, r),
        _ => return Err(bad()),
    };
    let (hp, path) = rest
        .split_once('/')
        .map_or((rest, "/".to_owned()), |(h, p)| (h, format!("/{p}")));
    let (host, port) = match hp.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().map_err(|_| bad())?),
        None => (hp, if secure { 443 } else { 80 }),
    };
    Ok(Url {
        secure,
        host: host.into(),
        port,
        path,
    })
}

impl WhipPublisher {
    /// Connect to a WHIP endpoint (`token` is the bearer token, if the service wants one).
    /// `udp` is the local address for media (`"0.0.0.0:0"`).
    pub fn connect(endpoint: &str, token: Option<&str>, udp: &str) -> Result<Self, RtmpError> {
        let url = parse_url(endpoint)?;
        let rt = new_rt()?;
        let udp = udp.to_owned();
        let mut peer = rt.block_on(PhoneSender::create(&udp))?;
        peer.core.rt = rt;
        let offer = peer.make_offer()?;
        let reply = http(&HttpReq {
            secure: url.secure,
            host: &url.host,
            port: url.port,
            method: "POST",
            path: &url.path,
            token,
            content_type: Some("application/sdp"),
            body: &offer,
        })?;
        let (status, headers, body) = (reply.status, reply.headers, reply.body);
        if status == 401 || status == 403 {
            return Err(RtmpError::Refused(
                "Unauthorized: the WHIP service did not accept the token".into(),
            ));
        }
        if !(200..300).contains(&status) {
            return Err(err(format!("the WHIP service answered {status}")));
        }
        peer.set_answer(body)?;
        let location = headers
            .iter()
            .find(|(k, _)| k == "location")
            .map(|(_, v)| v.clone());
        let resource = location.map(|l| {
            if l.starts_with("http") {
                parse_url(&l)
                    .map(|u| (u.path, u.host, u.port, u.secure))
                    .unwrap_or((url.path.clone(), url.host.clone(), url.port, url.secure))
            } else {
                (l, url.host.clone(), url.port, url.secure)
            }
        });
        if !peer.wait_connected(Duration::from_secs(10)) {
            return Err(err("the WHIP connection did not come up"));
        }
        Ok(Self {
            peer: Some(peer),
            resource,
            token: token.map(str::to_owned),
            sps_pps: None,
            bytes: 0,
            last_pts: None,
        })
    }
}

impl Publisher for WhipPublisher {
    fn announce(&mut self, _info: &crate::rtmp::StreamInfo) -> Result<(), RtmpError> {
        Ok(())
    }

    fn send(&mut self, p: &Packet) -> Result<(), RtmpError> {
        let Some(peer) = self.peer.as_mut() else {
            return Err(err("closed"));
        };
        if peer.closed() {
            return Err(err("the WebRTC connection closed"));
        }
        match p {
            Packet::VideoConfig { sps, pps } => {
                let mut v = vec![];
                for ps in [sps, pps] {
                    v.extend_from_slice(&[0, 0, 0, 1]);
                    v.extend_from_slice(ps);
                }
                self.sps_pps = Some(v);
                Ok(())
            }
            Packet::AudioConfig { .. } | Packet::Audio { .. } => Ok(()), // WebRTC wants Opus; see the module docs
            Packet::Video { pts_ms, key, avcc } => {
                let mut au = if *key {
                    self.sps_pps.clone().unwrap_or_default()
                } else {
                    vec![]
                };
                let mut pos = 0;
                while pos + 4 <= avcc.len() {
                    let n = u32::from_be_bytes(avcc[pos..pos + 4].try_into().unwrap()) as usize;
                    let Some(nal) = avcc.get(pos + 4..pos + 4 + n) else {
                        break;
                    };
                    au.extend_from_slice(&[0, 0, 0, 1]);
                    au.extend_from_slice(nal);
                    pos += 4 + n;
                }
                let dur = self
                    .last_pts
                    .map_or(33, |l| pts_ms.saturating_sub(l).clamp(1, 1000));
                self.last_pts = Some(*pts_ms);
                self.bytes += au.len() as u64;
                peer.send_video(&au, Duration::from_millis(u64::from(dur)))
            }
        }
    }

    fn bytes_sent(&self) -> u64 {
        self.bytes
    }

    fn finish(mut self: Box<Self>) {
        if let (Some(peer), Some((path, host, port, secure))) =
            (self.peer.take(), self.resource.take())
        {
            let _ = http(&HttpReq {
                secure,
                host: &host,
                port,
                method: "DELETE",
                path: &path,
                token: self.token.as_deref(),
                content_type: None,
                body: "",
            });
            peer.close();
        }
    }
}
