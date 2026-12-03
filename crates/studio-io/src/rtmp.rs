//! RTMP publishing: the handshake, the chunk stream, the connect/createStream/publish commands,
//! and FLV-style audio and video messages. Enough to publish to YouTube-style endpoints; the
//! matching receiving side used by tests is in [`crate::rtmp_server`].
//!
//! RTMPS (TLS) is provided by wrapping the transport; see [`Transport`].

use crate::amf::{self, Amf};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;
use thiserror::Error;

pub const MSG_SET_CHUNK_SIZE: u8 = 1;
pub const MSG_ACK: u8 = 3;
pub const MSG_USER_CONTROL: u8 = 4;
pub const MSG_WINDOW_ACK: u8 = 5;
pub const MSG_SET_PEER_BW: u8 = 6;
pub const MSG_AUDIO: u8 = 8;
pub const MSG_VIDEO: u8 = 9;
pub const MSG_DATA_AMF0: u8 = 18;
pub const MSG_COMMAND_AMF0: u8 = 20;

#[derive(Debug, Error)]
pub enum RtmpError {
    #[error("network error: {0}")]
    Io(#[from] io::Error),
    #[error("the server did not speak RTMP: {0}")]
    Protocol(String),
    #[error("the server refused the stream: {0}")]
    Refused(String),
    #[error("bad stream address: {0}")]
    BadUrl(String),
}

/// Connect to `host:port`, trying every address the name has (a name may list IPv6 first and
/// only serve IPv4), with the timeouts every RTMP socket needs.
pub fn tcp_connect(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, RtmpError> {
    let mut last: Option<io::Error> = None;
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(tcp) => {
                tcp.set_read_timeout(Some(timeout))?;
                tcp.set_write_timeout(Some(timeout))?;
                tcp.set_nodelay(true)?;
                return Ok(tcp);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last
        .map(RtmpError::Io)
        .unwrap_or_else(|| RtmpError::BadUrl("host not found".into())))
}

/// Anything RTMP can run over: plain TCP, or TLS for `rtmps://`.
pub trait Transport: Read + Write + Send {}
impl<T: Read + Write + Send> Transport for T {}

/// A parsed `rtmp://host[:port]/app[/more]/key` address. The key is never printed by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct RtmpUrl {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub app: String,
    key: String,
}

impl std::fmt::Debug for RtmpUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "RtmpUrl({}://{}:{}/{}/<key hidden>)",
            if self.secure { "rtmps" } else { "rtmp" },
            self.host,
            self.port,
            self.app
        )
    }
}

impl RtmpUrl {
    /// Split a server address (`rtmps://a.rtmp.youtube.com/live2`) and a stream key.
    pub fn new(server: &str, key: &str) -> Result<Self, RtmpError> {
        let bad = |m: &str| RtmpError::BadUrl(m.to_owned());
        let (secure, rest) = if let Some(r) = server.strip_prefix("rtmps://") {
            (true, r)
        } else if let Some(r) = server.strip_prefix("rtmp://") {
            (false, r)
        } else {
            return Err(bad("must start with rtmp:// or rtmps://"));
        };
        let (hostport, app) = rest
            .split_once('/')
            .ok_or_else(|| bad("missing the application name"))?;
        let app = app.trim_matches('/');
        if app.is_empty() || key.is_empty() {
            return Err(bad("missing the application name or the stream key"));
        }
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) => (h, p.parse().map_err(|_| bad("bad port"))?),
            None => (hostport, if secure { 443 } else { 1935 }),
        };
        if host.is_empty() {
            return Err(bad("missing host"));
        }
        Ok(Self {
            secure,
            host: host.to_owned(),
            port,
            app: app.to_owned(),
            key: key.to_owned(),
        })
    }
    pub fn key(&self) -> &str {
        &self.key
    }
    fn tc_url(&self) -> String {
        format!(
            "{}://{}:{}/{}",
            if self.secure { "rtmps" } else { "rtmp" },
            self.host,
            self.port,
            self.app
        )
    }
}

/// One RTMP message: type, stream id, timestamp and payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub kind: u8,
    pub stream_id: u32,
    pub timestamp: u32,
    pub payload: Vec<u8>,
}

#[derive(Clone, Default)]
struct ChunkState {
    timestamp: u32,
    delta: u32,
    length: usize,
    kind: u8,
    stream_id: u32,
    ext: bool,
    buf: Vec<u8>,
}

/// Reads chunks and yields whole messages. Applies Set Chunk Size itself.
pub struct ChunkReader {
    chunk_size: usize,
    streams: std::collections::HashMap<u32, ChunkState>,
}

impl Default for ChunkReader {
    fn default() -> Self {
        Self {
            chunk_size: 128,
            streams: Default::default(),
        }
    }
}

fn read_u(r: &mut dyn Read, n: usize) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b[4 - n..])?;
    Ok(u32::from_be_bytes(b))
}

impl ChunkReader {
    pub fn read_message(&mut self, r: &mut dyn Read) -> io::Result<Message> {
        loop {
            let mut b0 = [0u8; 1];
            r.read_exact(&mut b0)?;
            let fmt = b0[0] >> 6;
            let csid = match b0[0] & 0x3f {
                0 => 64 + read_u(r, 1)?,
                1 => 64 + u32::from_le_bytes([read_u(r, 1)? as u8, read_u(r, 1)? as u8, 0, 0]),
                n => n as u32,
            };
            let st = self.streams.entry(csid).or_default();
            if fmt <= 2 {
                let ts = read_u(r, 3)?;
                if fmt <= 1 {
                    st.length = read_u(r, 3)? as usize;
                    st.kind = read_u(r, 1)? as u8;
                    if fmt == 0 {
                        let mut s = [0u8; 4];
                        r.read_exact(&mut s)?;
                        st.stream_id = u32::from_le_bytes(s);
                    }
                }
                st.ext = ts == 0xFF_FFFF;
                let v = if st.ext { read_u(r, 4)? } else { ts };
                if fmt == 0 {
                    st.timestamp = v;
                    st.delta = 0;
                } else {
                    st.delta = v;
                    st.timestamp = st.timestamp.wrapping_add(v);
                }
            } else if st.ext {
                read_u(r, 4)?; // extended timestamp repeated on continuation chunks
            }
            if st.length > (1 << 24) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "message too large",
                ));
            }
            let want = (st.length - st.buf.len()).min(self.chunk_size);
            let at = st.buf.len();
            st.buf.resize(at + want, 0);
            r.read_exact(&mut st.buf[at..])?;
            if st.buf.len() == st.length {
                let m = Message {
                    kind: st.kind,
                    stream_id: st.stream_id,
                    timestamp: st.timestamp,
                    payload: std::mem::take(&mut st.buf),
                };
                if m.kind == MSG_SET_CHUNK_SIZE && m.payload.len() >= 4 {
                    self.chunk_size = (u32::from_be_bytes(m.payload[..4].try_into().unwrap())
                        & 0x7fff_ffff)
                        .max(1) as usize;
                }
                return Ok(m);
            }
        }
    }
}

/// Writes messages as chunks.
pub struct ChunkWriter {
    chunk_size: usize,
}

impl Default for ChunkWriter {
    fn default() -> Self {
        Self { chunk_size: 128 }
    }
}

impl ChunkWriter {
    pub fn set_chunk_size(&mut self, n: usize) {
        self.chunk_size = n.max(1);
    }

    pub fn write_message(&self, w: &mut dyn Write, csid: u32, m: &Message) -> io::Result<()> {
        let mut out = Vec::with_capacity(m.payload.len() + 32);
        let ext = m.timestamp >= 0xFF_FFFF;
        out.push(csid as u8 & 0x3f); // fmt 0
        let ts24 = if ext { 0xFF_FFFF } else { m.timestamp };
        out.extend_from_slice(&ts24.to_be_bytes()[1..]);
        out.extend_from_slice(&(m.payload.len() as u32).to_be_bytes()[1..]);
        out.push(m.kind);
        out.extend_from_slice(&m.stream_id.to_le_bytes());
        if ext {
            out.extend_from_slice(&m.timestamp.to_be_bytes());
        }
        let mut chunks = m.payload.chunks(self.chunk_size);
        out.extend_from_slice(chunks.next().unwrap_or(&[]));
        for c in chunks {
            out.push(0xC0 | (csid as u8 & 0x3f)); // fmt 3
            if ext {
                out.extend_from_slice(&m.timestamp.to_be_bytes());
            }
            out.extend_from_slice(c);
        }
        w.write_all(&out)
    }
}

/// What a publisher tells viewers about the stream (the `onMetaData` message).
#[derive(Debug, Clone, PartialEq)]
pub struct StreamInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub video_kbps: u32,
    pub sample_rate: u32,
    pub channels: u8,
    pub audio_kbps: u32,
}

/// A connected publisher.
pub struct RtmpPublisher {
    io: Box<dyn Transport>,
    reader: ChunkReader,
    writer: ChunkWriter,
    stream_id: u32,
    bytes_sent: u64,
}

impl RtmpPublisher {
    /// Connect: plain TCP for `rtmp://`, TLS with the system's trusted roots for `rtmps://`.
    pub fn connect(url: &RtmpUrl, timeout: Duration) -> Result<Self, RtmpError> {
        Self::connect_with(url, timeout, crate::tls::client_config(&[]))
    }

    /// As [`Self::connect`], with an explicit TLS configuration for `rtmps://` (tests trust a
    /// self-signed certificate this way).
    pub fn connect_with(
        url: &RtmpUrl,
        timeout: Duration,
        tls: std::sync::Arc<rustls::ClientConfig>,
    ) -> Result<Self, RtmpError> {
        if url.secure {
            return Self::over(crate::tls::connect(&url.host, url.port, timeout, tls)?, url);
        }
        let tcp = tcp_connect(&url.host, url.port, timeout)?;
        Self::over(Box::new(tcp), url)
    }

    /// Run the handshake and publish handshake over an already-open transport.
    pub fn over(mut io: Box<dyn Transport>, url: &RtmpUrl) -> Result<Self, RtmpError> {
        client_handshake(&mut io)?;
        let mut me = Self {
            io,
            reader: ChunkReader::default(),
            writer: ChunkWriter::default(),
            stream_id: 0,
            bytes_sent: 0,
        };
        me.send_control(MSG_SET_CHUNK_SIZE, &4096u32.to_be_bytes())?;
        me.writer.set_chunk_size(4096);
        me.command(
            3,
            0,
            &[
                Amf::str("connect"),
                Amf::Number(1.0),
                Amf::Object(vec![
                    ("app".into(), Amf::str(&url.app)),
                    ("type".into(), Amf::str("nonprivate")),
                    (
                        "flashVer".into(),
                        Amf::str("FMLE/3.0 (compatible; SnapEye)"),
                    ),
                    ("tcUrl".into(), Amf::String(url.tc_url())),
                ]),
            ],
        )?;
        me.expect_result(1.0, "connect")?;
        me.command(
            3,
            0,
            &[Amf::str("createStream"), Amf::Number(2.0), Amf::Null],
        )?;
        let r = me.expect_result(2.0, "createStream")?;
        me.stream_id = r.get(3).and_then(Amf::as_num).unwrap_or(1.0) as u32;
        me.command(
            4,
            me.stream_id,
            &[
                Amf::str("publish"),
                Amf::Number(3.0),
                Amf::Null,
                Amf::str(url.key()),
                Amf::str("live"),
            ],
        )?;
        me.expect_status("NetStream.Publish.Start")?;
        Ok(me)
    }

    fn send(&mut self, csid: u32, m: &Message) -> Result<(), RtmpError> {
        self.writer.write_message(&mut self.io, csid, m)?;
        self.bytes_sent += m.payload.len() as u64;
        Ok(())
    }

    fn send_control(&mut self, kind: u8, payload: &[u8]) -> Result<(), RtmpError> {
        self.send(
            2,
            &Message {
                kind,
                stream_id: 0,
                timestamp: 0,
                payload: payload.to_vec(),
            },
        )
    }

    fn command(&mut self, csid: u32, stream_id: u32, values: &[Amf]) -> Result<(), RtmpError> {
        let m = Message {
            kind: MSG_COMMAND_AMF0,
            stream_id,
            timestamp: 0,
            payload: amf::encode(values),
        };
        self.send(csid, &m)?;
        self.io.flush()?;
        Ok(())
    }

    /// Read until a `_result` for transaction `txn`; `_error` is a refusal.
    fn expect_result(&mut self, txn: f64, what: &str) -> Result<Vec<Amf>, RtmpError> {
        loop {
            let m = self.reader.read_message(&mut self.io)?;
            if m.kind != MSG_COMMAND_AMF0 {
                continue;
            }
            let v = amf::decode(&m.payload);
            let name = v.first().and_then(Amf::as_str).unwrap_or("");
            if v.get(1).and_then(Amf::as_num) != Some(txn) {
                continue;
            }
            return match name {
                "_result" => Ok(v),
                "_error" => Err(RtmpError::Refused(format!("{what} was refused"))),
                _ => continue,
            };
        }
    }

    fn expect_status(&mut self, code: &str) -> Result<(), RtmpError> {
        loop {
            let m = self.reader.read_message(&mut self.io)?;
            if m.kind != MSG_COMMAND_AMF0 {
                continue;
            }
            let v = amf::decode(&m.payload);
            if v.first().and_then(Amf::as_str) != Some("onStatus") {
                continue;
            }
            let got = v
                .get(3)
                .and_then(|o| o.get("code"))
                .and_then(Amf::as_str)
                .unwrap_or("");
            if got == code {
                return Ok(());
            }
            if got.contains("Failed")
                || got.contains("BadName")
                || got.contains("Rejected")
                || got.contains("Unauthorized")
            {
                return Err(RtmpError::Refused(got.to_owned()));
            }
        }
    }

    pub fn send_metadata(&mut self, info: &StreamInfo) -> Result<(), RtmpError> {
        let props = vec![
            ("width".to_owned(), Amf::Number(info.width as f64)),
            ("height".into(), Amf::Number(info.height as f64)),
            ("framerate".into(), Amf::Number(info.fps)),
            ("videodatarate".into(), Amf::Number(info.video_kbps as f64)),
            ("videocodecid".into(), Amf::Number(7.0)),
            (
                "audiosamplerate".into(),
                Amf::Number(info.sample_rate as f64),
            ),
            ("audiochannels".into(), Amf::Number(info.channels as f64)),
            ("audiodatarate".into(), Amf::Number(info.audio_kbps as f64)),
            ("audiocodecid".into(), Amf::Number(10.0)),
        ];
        let payload = amf::encode(&[
            Amf::str("@setDataFrame"),
            Amf::str("onMetaData"),
            Amf::EcmaArray(props),
        ]);
        self.send(
            5,
            &Message {
                kind: MSG_DATA_AMF0,
                stream_id: self.stream_id,
                timestamp: 0,
                payload,
            },
        )
    }

    /// The H.264 decoder configuration (sent once before the first frame, and again after a reconnect).
    pub fn send_video_config(&mut self, sps: &[u8], pps: &[u8]) -> Result<(), RtmpError> {
        let mut p = vec![0x17, 0, 0, 0, 0];
        p.extend_from_slice(&crate::avc::avc_config(sps, pps));
        self.send(
            6,
            &Message {
                kind: MSG_VIDEO,
                stream_id: self.stream_id,
                timestamp: 0,
                payload: p,
            },
        )
    }

    /// One access unit in AVCC form (length-prefixed NAL units).
    pub fn send_video(
        &mut self,
        timestamp_ms: u32,
        keyframe: bool,
        avcc: &[u8],
        cts_ms: i32,
    ) -> Result<(), RtmpError> {
        let mut p = vec![if keyframe { 0x17 } else { 0x27 }, 1];
        p.extend_from_slice(&cts_ms.to_be_bytes()[1..]);
        p.extend_from_slice(avcc);
        self.send(
            6,
            &Message {
                kind: MSG_VIDEO,
                stream_id: self.stream_id,
                timestamp: timestamp_ms,
                payload: p,
            },
        )
    }

    pub fn send_audio_config(&mut self, asc: &[u8]) -> Result<(), RtmpError> {
        let mut p = vec![0xAF, 0];
        p.extend_from_slice(asc);
        self.send(
            4,
            &Message {
                kind: MSG_AUDIO,
                stream_id: self.stream_id,
                timestamp: 0,
                payload: p,
            },
        )
    }

    /// One raw AAC frame.
    pub fn send_audio(&mut self, timestamp_ms: u32, raw_aac: &[u8]) -> Result<(), RtmpError> {
        let mut p = vec![0xAF, 1];
        p.extend_from_slice(raw_aac);
        self.send(
            4,
            &Message {
                kind: MSG_AUDIO,
                stream_id: self.stream_id,
                timestamp: timestamp_ms,
                payload: p,
            },
        )
    }

    pub fn flush(&mut self) -> Result<(), RtmpError> {
        Ok(self.io.flush()?)
    }

    /// Payload bytes sent so far (for a bitrate display).
    pub fn bytes_sent(&self) -> u64 {
        self.bytes_sent
    }

    /// Tell the server we are done, politely.
    pub fn finish(mut self) {
        let _ = self.command(
            4,
            self.stream_id,
            &[
                Amf::str("FCUnpublish"),
                Amf::Number(4.0),
                Amf::Null,
                Amf::str(""),
            ],
        );
        let _ = self.command(
            3,
            0,
            &[
                Amf::str("deleteStream"),
                Amf::Number(5.0),
                Amf::Null,
                Amf::Number(self.stream_id as f64),
            ],
        );
    }
}

fn client_handshake(io: &mut dyn Transport) -> Result<(), RtmpError> {
    let mut c1 = vec![0u8; 1536];
    // Time zero, zero field, then bytes that need not be random.
    for (i, b) in c1.iter_mut().enumerate().skip(8) {
        *b = (i * 7 + 13) as u8;
    }
    io.write_all(&[3])?;
    io.write_all(&c1)?;
    io.flush()?;
    let mut s0 = [0u8; 1];
    io.read_exact(&mut s0)?;
    if s0[0] != 3 {
        return Err(RtmpError::Protocol(format!("unexpected version {}", s0[0])));
    }
    let mut s1 = vec![0u8; 1536];
    io.read_exact(&mut s1)?;
    let mut s2 = vec![0u8; 1536];
    io.read_exact(&mut s2)?;
    io.write_all(&s1)?; // C2 echoes S1
    io.flush()?;
    Ok(())
}

/// The server's half of the handshake (used by tests and the local ingest).
pub fn server_handshake(io: &mut dyn Transport) -> io::Result<()> {
    let mut c0 = [0u8; 1];
    io.read_exact(&mut c0)?;
    let mut c1 = vec![0u8; 1536];
    io.read_exact(&mut c1)?;
    let s1: Vec<u8> = (0..1536).map(|i| (i * 3 + 1) as u8).collect();
    io.write_all(&[3])?;
    io.write_all(&s1)?;
    io.write_all(&c1)?; // S2 echoes C1
    io.flush()?;
    let mut c2 = vec![0u8; 1536];
    io.read_exact(&mut c2)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_addresses_and_hides_the_key() {
        let u = RtmpUrl::new("rtmps://a.rtmp.youtube.com/live2", "abcd-1234").unwrap();
        assert_eq!(
            (u.secure, u.host.as_str(), u.port, u.app.as_str()),
            (true, "a.rtmp.youtube.com", 443, "live2")
        );
        let u2 = RtmpUrl::new("rtmp://10.0.0.5:1936/app/sub/", "k").unwrap();
        assert_eq!((u2.port, u2.app.as_str()), (1936, "app/sub"));
        assert!(!format!("{u:?}").contains("abcd-1234"));
        for bad in [
            "http://x/y",
            "rtmp://x",
            "rtmp:///app",
            "rtmp://x:99999/app",
        ] {
            assert!(RtmpUrl::new(bad, "k").is_err(), "{bad}");
        }
        assert!(RtmpUrl::new("rtmp://x/app", "").is_err());
    }

    #[test]
    fn chunking_round_trips_large_messages_and_extended_timestamps() {
        let mut w = ChunkWriter::default();
        let mut buf = Vec::new();
        let small = Message {
            kind: MSG_VIDEO,
            stream_id: 1,
            timestamp: 40,
            payload: (0..300).map(|i| i as u8).collect(),
        };
        let big_ts = Message {
            kind: MSG_AUDIO,
            stream_id: 1,
            timestamp: 0x0200_0000,
            payload: vec![7; 5000],
        };
        w.write_message(&mut buf, 6, &small).unwrap();
        w.set_chunk_size(4096);
        let size_msg = Message {
            kind: MSG_SET_CHUNK_SIZE,
            stream_id: 0,
            timestamp: 0,
            payload: 4096u32.to_be_bytes().to_vec(),
        };
        // The reader must see the chunk-size message before the 4096-byte chunks that follow it.
        let mut buf2 = Vec::new();
        ChunkWriter::default()
            .write_message(&mut buf2, 2, &size_msg)
            .unwrap();
        let mut stream = buf;
        stream.extend(buf2);
        w.write_message(&mut stream, 4, &big_ts).unwrap();
        let mut r = ChunkReader::default();
        let mut cur = io::Cursor::new(stream);
        assert_eq!(r.read_message(&mut cur).unwrap(), small);
        assert_eq!(r.read_message(&mut cur).unwrap().kind, MSG_SET_CHUNK_SIZE);
        assert_eq!(r.read_message(&mut cur).unwrap(), big_ts);
    }

    #[test]
    fn first_chunk_header_matches_the_spec() {
        let mut buf = Vec::new();
        let m = Message {
            kind: MSG_AUDIO,
            stream_id: 1,
            timestamp: 0x010203,
            payload: vec![1, 2],
        };
        ChunkWriter::default()
            .write_message(&mut buf, 4, &m)
            .unwrap();
        // fmt 0 + csid 4, ts, length, type 8, stream id little endian, payload.
        assert_eq!(buf, [4, 1, 2, 3, 0, 0, 2, 8, 1, 0, 0, 0, 1, 2]);
    }
}
