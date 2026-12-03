//! A small RTMP ingest used by tests (and handy for trying a stream with no internet): accepts
//! publishers, answers the commands a real server answers, and records what arrived so a test
//! can state the codec, resolution, frame rate and audio of the received stream.

use crate::amf::{self, Amf};
use crate::avc;
use crate::rtmp::*;
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What one publishing session delivered.
#[derive(Debug, Default, Clone)]
pub struct Session {
    pub app: String,
    pub key: String,
    pub sps: Option<Vec<u8>>,
    pub pps: Option<Vec<u8>>,
    pub asc: Option<Vec<u8>>,
    pub metadata: Option<Amf>,
    /// (timestamp ms, keyframe, AVCC payload length)
    pub video: Vec<(u32, bool, usize)>,
    /// The access units themselves (after the 5-byte video tag header), for tests that read captions.
    pub video_data: Vec<Vec<u8>>,
    /// (timestamp ms, payload length)
    pub audio: Vec<(u32, usize)>,
    pub ended_cleanly: bool,
}

impl Session {
    pub fn resolution(&self) -> Option<(u32, u32)> {
        avc::sps_resolution(self.sps.as_ref()?)
    }
    /// Frames per second from the median spacing of video timestamps.
    pub fn fps(&self) -> Option<f64> {
        let mut d: Vec<u32> = self
            .video
            .windows(2)
            .map(|w| w[1].0 - w[0].0)
            .filter(|d| *d > 0)
            .collect();
        if d.is_empty() {
            return None;
        }
        d.sort_unstable();
        Some(1000.0 / d[d.len() / 2] as f64)
    }
    /// (sample rate, channels) from the AAC configuration.
    pub fn audio_format(&self) -> Option<(u32, u8)> {
        avc::parse_aac_config(self.asc.as_ref()?)
    }
}

#[derive(Default)]
pub struct Faults {
    /// Cut the connection after this many video frames in a session (then clear it).
    pub drop_after_video: Option<usize>,
    /// Refuse publishing with `NetStream.Publish.BadName`.
    pub reject_publish: bool,
}

pub struct RtmpTestServer {
    addr: SocketAddr,
    sessions: Arc<Mutex<Vec<Session>>>,
    faults: Arc<Mutex<Faults>>,
    stop: Arc<AtomicBool>,
}

impl RtmpTestServer {
    pub fn start() -> std::io::Result<Self> {
        Self::start_inner(None)
    }

    /// A server that speaks TLS (`rtmps://`) with the given certificate chain and key.
    pub fn start_tls(config: Arc<rustls::ServerConfig>) -> std::io::Result<Self> {
        Self::start_inner(Some(config))
    }

    fn start_inner(tls: Option<Arc<rustls::ServerConfig>>) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let sessions = Arc::new(Mutex::new(Vec::new()));
        let faults = Arc::new(Mutex::new(Faults::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (s2, f2, st2) = (sessions.clone(), faults.clone(), stop.clone());
        std::thread::spawn(move || {
            while !st2.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((sock, _)) => {
                        let _ = sock.set_nonblocking(false);
                        let (s, f, tls) = (s2.clone(), f2.clone(), tls.clone());
                        std::thread::spawn(move || {
                            let _ = sock.set_read_timeout(Some(Duration::from_secs(10)));
                            let io: Box<dyn Transport> = match tls {
                                Some(cfg) => match rustls::ServerConnection::new(cfg) {
                                    Ok(c) => Box::new(rustls::StreamOwned::new(c, sock)),
                                    Err(_) => return,
                                },
                                None => Box::new(sock),
                            };
                            let _ = serve(io, s, f);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Ok(Self {
            addr,
            sessions,
            faults,
            stop,
        })
    }

    pub fn url(&self, app: &str) -> String {
        format!("rtmp://127.0.0.1:{}/{app}", self.addr.port())
    }
    /// The same address with the secure scheme (for a server made with [`Self::start_tls`]).
    pub fn secure_url(&self, host: &str, app: &str) -> String {
        format!("rtmps://{host}:{}/{app}", self.addr.port())
    }
    pub fn sessions(&self) -> Vec<Session> {
        self.sessions.lock().unwrap().clone()
    }
    pub fn set_drop_after_video(&self, n: Option<usize>) {
        self.faults.lock().unwrap().drop_after_video = n;
    }
    pub fn set_reject_publish(&self, on: bool) {
        self.faults.lock().unwrap().reject_publish = on;
    }
}

impl Drop for RtmpTestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn reply(
    w: &ChunkWriter,
    io: &mut dyn Transport,
    csid: u32,
    sid: u32,
    vals: &[Amf],
) -> std::io::Result<()> {
    w.write_message(
        io,
        csid,
        &Message {
            kind: MSG_COMMAND_AMF0,
            stream_id: sid,
            timestamp: 0,
            payload: amf::encode(vals),
        },
    )
}

fn status(code: &str) -> Amf {
    Amf::Object(vec![
        (
            "level".into(),
            Amf::str(if code.contains("BadName") {
                "error"
            } else {
                "status"
            }),
        ),
        ("code".into(), Amf::str(code)),
        ("description".into(), Amf::str(code)),
    ])
}

fn serve(
    mut io: Box<dyn Transport>,
    sessions: Arc<Mutex<Vec<Session>>>,
    faults: Arc<Mutex<Faults>>,
) -> std::io::Result<()> {
    server_handshake(&mut io)?;
    let mut reader = ChunkReader::default();
    let writer = ChunkWriter::default();
    let mut me = Session::default();
    let mut idx: Option<usize> = None;
    loop {
        let m = reader.read_message(&mut *io)?;
        match m.kind {
            MSG_COMMAND_AMF0 => {
                let v = amf::decode(&m.payload);
                let txn = v.get(1).cloned().unwrap_or(Amf::Number(0.0));
                match v.first().and_then(Amf::as_str).unwrap_or("") {
                    "connect" => {
                        me.app = v
                            .get(2)
                            .and_then(|o| o.get("app"))
                            .and_then(Amf::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let mut ack = Vec::new();
                        ack.extend_from_slice(&5_000_000u32.to_be_bytes());
                        writer.write_message(
                            &mut io,
                            2,
                            &Message {
                                kind: MSG_WINDOW_ACK,
                                stream_id: 0,
                                timestamp: 0,
                                payload: ack,
                            },
                        )?;
                        reply(
                            &writer,
                            &mut io,
                            3,
                            0,
                            &[
                                Amf::str("_result"),
                                txn,
                                Amf::Object(vec![("fmsVer".into(), Amf::str("FMS/3,0,1,123"))]),
                                status("NetConnection.Connect.Success"),
                            ],
                        )?;
                    }
                    "createStream" => reply(
                        &writer,
                        &mut io,
                        3,
                        0,
                        &[Amf::str("_result"), txn, Amf::Null, Amf::Number(1.0)],
                    )?,
                    "publish" => {
                        if faults.lock().unwrap().reject_publish {
                            reply(
                                &writer,
                                &mut io,
                                3,
                                m.stream_id,
                                &[
                                    Amf::str("onStatus"),
                                    Amf::Number(0.0),
                                    Amf::Null,
                                    status("NetStream.Publish.BadName"),
                                ],
                            )?;
                            return Ok(());
                        }
                        me.key = v.get(3).and_then(Amf::as_str).unwrap_or("").to_owned();
                        let mut s = sessions.lock().unwrap();
                        s.push(me.clone());
                        idx = Some(s.len() - 1);
                        drop(s);
                        reply(
                            &writer,
                            &mut io,
                            3,
                            m.stream_id,
                            &[
                                Amf::str("onStatus"),
                                Amf::Number(0.0),
                                Amf::Null,
                                status("NetStream.Publish.Start"),
                            ],
                        )?;
                    }
                    "deleteStream" | "FCUnpublish" => me.ended_cleanly = true,
                    _ => {}
                }
            }
            MSG_DATA_AMF0 => {
                let v = amf::decode(&m.payload);
                if v.first().and_then(Amf::as_str) == Some("@setDataFrame") {
                    me.metadata = v.get(2).cloned();
                }
            }
            MSG_VIDEO if m.payload.len() > 5 => {
                let (kind, ptype) = (m.payload[0], m.payload[1]);
                if ptype == 0 {
                    if let Some((s, p)) = avc::parse_avc_config(&m.payload[5..]) {
                        me.sps = Some(s);
                        me.pps = Some(p);
                    }
                } else {
                    me.video
                        .push((m.timestamp, kind >> 4 == 1, m.payload.len() - 5));
                    me.video_data.push(m.payload[5..].to_vec());
                }
            }
            MSG_AUDIO if m.payload.len() > 2 => {
                if m.payload[1] == 0 {
                    me.asc = Some(m.payload[2..].to_vec());
                } else {
                    me.audio.push((m.timestamp, m.payload.len() - 2));
                }
            }
            _ => {}
        }
        if let Some(i) = idx {
            sessions.lock().unwrap()[i] = me.clone();
            let mut f = faults.lock().unwrap();
            if f.drop_after_video.is_some_and(|n| me.video.len() >= n) {
                f.drop_after_video = None;
                return Ok(()); // closes the socket abruptly
            }
        }
    }
}
