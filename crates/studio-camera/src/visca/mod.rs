//! VISCA: the command set Sony and most broadcast PTZ cameras speak, over serial or over IP
//! (UDP port 52381 with the 8-byte VISCA-over-IP header).
//!
//! Commands are built and replies parsed by pure functions (exact bytes asserted in tests); the
//! [`ViscaCamera`] drives them over a [`ViscaTransport`]. [`sim`] is a camera that implements the
//! protocol and keeps state, for tests.

pub mod sim;

use std::net::{ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use crate::control::*;

/// Camera address on the VISCA bus (1..7). The first byte of a command is `0x80 | addr`.
pub const DEFAULT_ADDR: u8 = 1;
pub const UDP_PORT: u16 = 52381;

/// Travel limits and zoom range, in VISCA units (they differ per camera model).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub pan: (i16, i16),
    pub tilt: (i16, i16),
    pub zoom_max: u16,
    pub max_pan_speed: u8,
    pub max_tilt_speed: u8,
    pub presets: u8,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            pan: (-2448, 2448),
            tilt: (-1296, 1296),
            zoom_max: 0x4000,
            max_pan_speed: 0x18,
            max_tilt_speed: 0x14,
            presets: 16,
        }
    }
}

// ---- command builders (pure) ----

fn hdr(addr: u8) -> u8 {
    0x80 | (addr & 7)
}

fn nibbles16(v: u16) -> [u8; 4] {
    [
        (v >> 12) as u8 & 0xF,
        (v >> 8) as u8 & 0xF,
        (v >> 4) as u8 & 0xF,
        v as u8 & 0xF,
    ]
}

fn from_nibbles(b: &[u8]) -> u16 {
    (u16::from(b[0] & 0xF) << 12)
        | (u16::from(b[1] & 0xF) << 8)
        | (u16::from(b[2] & 0xF) << 4)
        | u16::from(b[3] & 0xF)
}

/// Pan-tilt drive. `pan`: -1 left .. 1 right, `tilt`: -1 down .. 1 up, scaled to the speed limits.
pub fn pan_tilt_drive(addr: u8, pan: f32, tilt: f32, lim: &Limits) -> Vec<u8> {
    let speed =
        |v: f32, max: u8| ((v.abs().clamp(0.0, 1.0) * f32::from(max)).round() as u8).clamp(1, max);
    let dir = |v: f32, neg: u8, pos: u8| {
        if v < -0.001 {
            neg
        } else if v > 0.001 {
            pos
        } else {
            0x03
        }
    };
    vec![
        hdr(addr),
        0x01,
        0x06,
        0x01,
        speed(pan, lim.max_pan_speed),
        speed(tilt, lim.max_tilt_speed),
        dir(pan, 0x01, 0x02),
        dir(tilt, 0x02, 0x01),
        0xFF,
    ]
}

pub fn pan_tilt_absolute(addr: u8, pan: i16, tilt: i16, speed: (u8, u8)) -> Vec<u8> {
    let mut v = vec![hdr(addr), 0x01, 0x06, 0x02, speed.0, speed.1];
    v.extend_from_slice(&nibbles16(pan as u16));
    v.extend_from_slice(&nibbles16(tilt as u16));
    v.push(0xFF);
    v
}

/// Zoom at a speed 0..7: tele when positive, wide when negative, stop at 0.
pub fn zoom_drive(addr: u8, v: f32) -> Vec<u8> {
    let p = (v.abs().clamp(0.0, 1.0) * 7.0).round() as u8;
    let code = if v.abs() < 0.001 || p == 0 {
        0x00
    } else if v > 0.0 {
        0x20 | p
    } else {
        0x30 | p
    };
    vec![hdr(addr), 0x01, 0x04, 0x07, code, 0xFF]
}

pub fn zoom_direct(addr: u8, pos: u16) -> Vec<u8> {
    let n = nibbles16(pos);
    vec![hdr(addr), 0x01, 0x04, 0x47, n[0], n[1], n[2], n[3], 0xFF]
}

pub fn focus_direct(addr: u8, pos: u16) -> Vec<u8> {
    let n = nibbles16(pos);
    vec![hdr(addr), 0x01, 0x04, 0x48, n[0], n[1], n[2], n[3], 0xFF]
}

pub fn focus_auto(addr: u8, on: bool) -> Vec<u8> {
    vec![
        hdr(addr),
        0x01,
        0x04,
        0x38,
        if on { 0x02 } else { 0x03 },
        0xFF,
    ]
}

pub fn preset(addr: u8, action: PresetAction, slot: u8) -> Vec<u8> {
    vec![hdr(addr), 0x01, 0x04, 0x3F, action as u8, slot, 0xFF]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetAction {
    Reset = 0,
    Set = 1,
    Recall = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WbMode {
    Auto = 0x00,
    Indoor = 0x01,
    Outdoor = 0x02,
    OnePush = 0x03,
    Manual = 0x05,
}

pub fn wb_mode(addr: u8, m: WbMode) -> Vec<u8> {
    vec![hdr(addr), 0x01, 0x04, 0x35, m as u8, 0xFF]
}

/// Red (`blue = false`) or blue gain, 0..=255.
pub fn wb_gain(addr: u8, blue: bool, v: u8) -> Vec<u8> {
    vec![
        hdr(addr),
        0x01,
        0x04,
        if blue { 0x44 } else { 0x43 },
        0x00,
        0x00,
        v >> 4,
        v & 0xF,
        0xFF,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AeMode {
    Auto = 0x00,
    Manual = 0x03,
    ShutterPriority = 0x0A,
    IrisPriority = 0x0B,
    Bright = 0x0D,
}

pub fn ae_mode(addr: u8, m: AeMode) -> Vec<u8> {
    vec![hdr(addr), 0x01, 0x04, 0x39, m as u8, 0xFF]
}

/// Direct values for shutter (0x4A), iris (0x4B), gain (0x4C), bright (0x4D): a byte in two nibbles.
pub fn ae_direct(addr: u8, which: AeValue, v: u8) -> Vec<u8> {
    vec![
        hdr(addr),
        0x01,
        0x04,
        which as u8,
        0x00,
        0x00,
        v >> 4,
        v & 0xF,
        0xFF,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AeValue {
    Shutter = 0x4A,
    Iris = 0x4B,
    Gain = 0x4C,
    Bright = 0x4D,
}

pub fn inquiry(addr: u8, body: &[u8]) -> Vec<u8> {
    let mut v = vec![hdr(addr), 0x09];
    v.extend_from_slice(body);
    v.push(0xFF);
    v
}

pub const INQ_PAN_TILT_POS: [u8; 2] = [0x06, 0x12];
pub const INQ_ZOOM_POS: [u8; 2] = [0x04, 0x47];
pub const INQ_FOCUS_POS: [u8; 2] = [0x04, 0x48];
pub const INQ_FOCUS_AUTO: [u8; 2] = [0x04, 0x38];
pub const INQ_WB_MODE: [u8; 2] = [0x04, 0x35];
pub const INQ_AE_MODE: [u8; 2] = [0x04, 0x39];
pub const INQ_RGAIN: [u8; 2] = [0x04, 0x43];
pub const INQ_BGAIN: [u8; 2] = [0x04, 0x44];
pub const INQ_SHUTTER: [u8; 2] = [0x04, 0x4A];
pub const INQ_IRIS: [u8; 2] = [0x04, 0x4B];
pub const INQ_GAIN: [u8; 2] = [0x04, 0x4C];
pub const INQ_BRIGHT: [u8; 2] = [0x04, 0x4D];

// ---- replies (pure) ----

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Ack {
        socket: u8,
    },
    Completion {
        socket: u8,
    },
    /// An inquiry answer: the bytes between `90 50` and `FF`.
    Answer(Vec<u8>),
    Error {
        socket: u8,
        code: u8,
    },
    /// `88 30 0w FF` address set and similar; ignored by the driver.
    Other(Vec<u8>),
}

pub fn parse_reply(b: &[u8]) -> Result<Reply> {
    if b.len() < 3 || *b.last().unwrap_or(&0) != 0xFF {
        return Err(CamError::Protocol(format!(
            "a VISCA message ends in FF: {b:02X?}"
        )));
    }
    if b[0] & 0x80 == 0 {
        return Err(CamError::Protocol(format!(
            "a VISCA message starts with 8x/9x: {b:02X?}"
        )));
    }
    let (kind, socket) = (b[1] & 0xF0, b[1] & 0x0F);
    match (kind, b.len()) {
        (0x40, 3) => Ok(Reply::Ack { socket }),
        (0x50, 3) => Ok(Reply::Completion { socket }),
        (0x50, n) if n > 3 && b[1] == 0x50 => Ok(Reply::Answer(b[2..n - 1].to_vec())),
        (0x60, 4) => Ok(Reply::Error { socket, code: b[2] }),
        _ if b[0] == 0x88 => Ok(Reply::Other(b.to_vec())),
        _ => Err(CamError::Protocol(format!("unknown VISCA reply {b:02X?}"))),
    }
}

/// Plain words for a VISCA error code.
pub fn error_text(code: u8) -> &'static str {
    match code {
        0x01 => "message length error",
        0x02 => "the camera does not understand that command",
        0x03 => "the camera's command buffer is full",
        0x04 => "the command was cancelled",
        0x05 => "no such command socket",
        0x41 => "the camera cannot do that right now",
        _ => "an error",
    }
}

// ---- transports ----

pub trait ViscaTransport: Send {
    fn send(&mut self, msg: &[u8]) -> Result<()>;
    /// The next complete VISCA message, or `Ok(None)` if nothing arrived within `timeout`.
    fn recv(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>>;
    fn describe(&self) -> String;
    /// Forget stale replies (before a new command).
    fn flush(&mut self) {}
}

/// VISCA over IP (UDP). Header: payload type (0100 command, 0110 inquiry, 0200 control), payload
/// length, sequence number.
pub struct UdpTransport {
    sock: UdpSocket,
    seq: u32,
    peer: String,
}

impl UdpTransport {
    pub fn connect(host: &str, port: u16) -> Result<UdpTransport> {
        let addr = (host, port)
            .to_socket_addrs()
            .map_err(|e| CamError::Io(e.to_string()))?
            .next()
            .ok_or_else(|| CamError::Io(format!("no address for {host}")))?;
        let bind = if addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let sock = UdpSocket::bind(bind).map_err(|e| CamError::Io(e.to_string()))?;
        sock.connect(addr)
            .map_err(|e| CamError::Io(e.to_string()))?;
        Ok(UdpTransport {
            sock,
            seq: 1,
            peer: format!("{host}:{port}"),
        })
    }
}

/// Wrap a VISCA message in the IP header.
pub fn ip_frame(msg: &[u8], seq: u32) -> Vec<u8> {
    let ty: [u8; 2] = if msg.get(1) == Some(&0x09) {
        [0x01, 0x10]
    } else {
        [0x01, 0x00]
    };
    let mut v = Vec::with_capacity(8 + msg.len());
    v.extend_from_slice(&ty);
    v.extend_from_slice(&(msg.len() as u16).to_be_bytes());
    v.extend_from_slice(&seq.to_be_bytes());
    v.extend_from_slice(msg);
    v
}

/// Strip the IP header from a datagram: `(payload type, sequence, payload)`.
pub fn ip_unframe(d: &[u8]) -> Result<(u16, u32, &[u8])> {
    if d.len() < 8 {
        return Err(CamError::Protocol("short VISCA-over-IP packet".into()));
    }
    let len = usize::from(u16::from_be_bytes([d[2], d[3]]));
    if d.len() < 8 + len {
        return Err(CamError::Protocol(
            "VISCA-over-IP length does not match".into(),
        ));
    }
    Ok((
        u16::from_be_bytes([d[0], d[1]]),
        u32::from_be_bytes([d[4], d[5], d[6], d[7]]),
        &d[8..8 + len],
    ))
}

impl ViscaTransport for UdpTransport {
    fn send(&mut self, msg: &[u8]) -> Result<()> {
        let f = ip_frame(msg, self.seq);
        self.seq = self.seq.wrapping_add(1);
        self.sock
            .send(&f)
            .map_err(|e| CamError::Io(e.to_string()))?;
        Ok(())
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        self.sock
            .set_read_timeout(Some(timeout.max(Duration::from_millis(1))))
            .map_err(|e| CamError::Io(e.to_string()))?;
        let mut buf = [0u8; 256];
        match self.sock.recv(&mut buf) {
            Ok(n) => Ok(Some(ip_unframe(&buf[..n])?.2.to_vec())),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(CamError::Io(e.to_string())),
        }
    }

    fn describe(&self) -> String {
        format!("VISCA {}", self.peer)
    }

    fn flush(&mut self) {
        let _ = self.sock.set_nonblocking(true);
        let mut buf = [0u8; 256];
        while self.sock.recv(&mut buf).is_ok() {}
        let _ = self.sock.set_nonblocking(false);
    }
}

/// A byte stream (a serial port opened by the host, or any `Read + Write`): messages end at FF.
pub struct StreamTransport<T: std::io::Read + std::io::Write + Send> {
    io: T,
    name: String,
    pending: Vec<u8>,
}

impl<T: std::io::Read + std::io::Write + Send> StreamTransport<T> {
    /// `io` must return `TimedOut`/`WouldBlock` (or `Ok(0)`) from `read` when no byte is waiting;
    /// open the serial port with a short read timeout (and 9600/38400/115200 baud, 8N1).
    pub fn new(io: T, name: &str) -> Self {
        StreamTransport {
            io,
            name: name.into(),
            pending: vec![],
        }
    }
}

impl<T: std::io::Read + std::io::Write + Send> ViscaTransport for StreamTransport<T> {
    fn send(&mut self, msg: &[u8]) -> Result<()> {
        self.io
            .write_all(msg)
            .and_then(|()| self.io.flush())
            .map_err(|e| CamError::Io(e.to_string()))
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let end = Instant::now() + timeout;
        loop {
            if let Some(i) = self.pending.iter().position(|&b| b == 0xFF) {
                return Ok(Some(self.pending.drain(..=i).collect()));
            }
            let mut b = [0u8; 32];
            match self.io.read(&mut b) {
                Ok(0) => {}
                Ok(n) => self.pending.extend_from_slice(&b[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(e) => return Err(CamError::Io(e.to_string())),
            }
            if Instant::now() >= end {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn describe(&self) -> String {
        format!("VISCA {}", self.name)
    }

    fn flush(&mut self) {
        self.pending.clear();
    }
}

// ---- the driver ----

#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    pub ack: Duration,
    pub completion: Duration,
    /// How many times a command is sent again when the camera's buffer is full or no ACK comes.
    pub retries: u8,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts {
            ack: Duration::from_millis(400),
            completion: Duration::from_secs(5),
            retries: 2,
        }
    }
}

pub struct ViscaCamera<T: ViscaTransport> {
    t: T,
    addr: u8,
    pub limits: Limits,
    pub timeouts: Timeouts,
    caps: Option<Caps>,
}

impl<T: ViscaTransport> ViscaCamera<T> {
    pub fn new(t: T) -> Self {
        ViscaCamera {
            t,
            addr: DEFAULT_ADDR,
            limits: Limits::default(),
            timeouts: Timeouts::default(),
            caps: None,
        }
    }

    pub fn with_address(mut self, a: u8) -> Self {
        self.addr = a;
        self
    }

    pub fn transport(&mut self) -> &mut T {
        &mut self.t
    }

    /// Send a command and wait for ACK and completion. Retries when no ACK arrives or the
    /// camera's buffer is full; other errors map to [`CamError`].
    pub fn command(&mut self, msg: &[u8]) -> Result<()> {
        let mut attempt = 0;
        'send: loop {
            self.t.flush();
            self.t.send(msg)?;
            let end_ack = Instant::now() + self.timeouts.ack;
            // ACK
            let socket = loop {
                let left = end_ack.saturating_duration_since(Instant::now());
                match self.t.recv(left)? {
                    None => {
                        attempt += 1;
                        if attempt > self.timeouts.retries {
                            return Err(CamError::Timeout);
                        }
                        continue 'send;
                    }
                    Some(m) => match parse_reply(&m)? {
                        Reply::Ack { socket: s } => break s,
                        Reply::Completion { .. } => return Ok(()), // some cameras skip the ACK
                        Reply::Error { code, .. } => match code {
                            0x03 if attempt < self.timeouts.retries => {
                                attempt += 1;
                                std::thread::sleep(Duration::from_millis(20));
                                continue 'send;
                            }
                            0x03 => return Err(CamError::Busy),
                            0x04 => return Err(CamError::Rejected(error_text(code).into())),
                            c => return Err(CamError::Rejected(error_text(c).into())),
                        },
                        _ => continue,
                    },
                }
            };
            // Completion
            let end = Instant::now() + self.timeouts.completion;
            loop {
                let left = end.saturating_duration_since(Instant::now());
                match self.t.recv(left)? {
                    None => return Err(CamError::Timeout),
                    Some(m) => match parse_reply(&m)? {
                        Reply::Completion { socket: s } if s == socket => return Ok(()),
                        Reply::Error { socket: s, code } if s == socket => {
                            return Err(CamError::Rejected(error_text(code).into()))
                        }
                        _ => continue,
                    },
                }
            }
        }
    }

    /// Send an inquiry and return the answer bytes.
    pub fn ask(&mut self, body: &[u8]) -> Result<Vec<u8>> {
        let msg = inquiry(self.addr, body);
        let mut attempt = 0;
        loop {
            self.t.flush();
            self.t.send(&msg)?;
            match self
                .t
                .recv(self.timeouts.ack.max(Duration::from_millis(400)))?
            {
                None => {
                    attempt += 1;
                    if attempt > self.timeouts.retries {
                        return Err(CamError::Timeout);
                    }
                }
                Some(m) => match parse_reply(&m)? {
                    Reply::Answer(a) => return Ok(a),
                    Reply::Error { code: 0x02, .. } => return Err(CamError::Unsupported("that")),
                    Reply::Error { code, .. } => {
                        return Err(CamError::Rejected(error_text(code).into()))
                    }
                    other => {
                        return Err(CamError::Protocol(format!(
                            "expected an answer, got {other:?}"
                        )))
                    }
                },
            }
        }
    }

    fn pose_units(&self, p: Pose) -> (i16, i16, u16) {
        let l = &self.limits;
        let map = |v: f32, lo: i16, hi: i16| {
            let t = (v.clamp(-1.0, 1.0) + 1.0) / 2.0;
            (f32::from(lo) + t * (f32::from(hi) - f32::from(lo))).round() as i16
        };
        (
            map(p.pan, l.pan.0, l.pan.1),
            map(p.tilt, l.tilt.0, l.tilt.1),
            (p.zoom.clamp(0.0, 1.0) * f32::from(l.zoom_max)).round() as u16,
        )
    }

    fn ae_ranges() -> [(Control, AeValue, [u8; 2], Range); 4] {
        let r = |max| Range {
            min: 0.0,
            max,
            step: 1.0,
            default: 0.0,
        };
        [
            (Control::Exposure, AeValue::Shutter, INQ_SHUTTER, r(21.0)),
            (Control::Iris, AeValue::Iris, INQ_IRIS, r(17.0)),
            (Control::Gain, AeValue::Gain, INQ_GAIN, r(15.0)),
            (Control::Brightness, AeValue::Bright, INQ_BRIGHT, r(27.0)),
        ]
    }
}

fn ranged(max: f32) -> Range {
    Range {
        min: 0.0,
        max,
        step: 1.0,
        default: 0.0,
    }
}

impl<T: ViscaTransport> CameraControl for ViscaCamera<T> {
    fn name(&self) -> String {
        self.t.describe()
    }

    fn capabilities(&mut self) -> Result<Caps> {
        if let Some(c) = &self.caps {
            return Ok(c.clone());
        }
        let mut caps = Caps::default();
        let probe = |s: &mut Self, q: &[u8; 2]| match s.ask(q) {
            Ok(_) => Ok(true),
            Err(CamError::Unsupported(_)) | Err(CamError::Rejected(_)) => Ok(false),
            Err(e) => Err(e),
        };
        // The first inquiry decides whether anything answers at all (a timeout is an error).
        caps.ptz.zoom = probe(self, &INQ_ZOOM_POS)?;
        caps.ptz.pan_tilt = probe(self, &INQ_PAN_TILT_POS)?;
        caps.ptz.velocity = caps.ptz.pan_tilt || caps.ptz.zoom;
        caps.ptz.absolute = caps.ptz.velocity;
        if caps.ptz.velocity {
            caps.ptz.presets = self.limits.presets;
        }
        if caps.ptz.zoom {
            caps.controls.insert(
                Control::Zoom,
                Capability {
                    range: Range {
                        min: 0.0,
                        max: f32::from(self.limits.zoom_max),
                        step: 1.0,
                        default: 0.0,
                    },
                    auto: false,
                },
            );
        }
        if probe(self, &INQ_FOCUS_POS)? {
            caps.controls.insert(
                Control::Focus,
                Capability {
                    range: Range {
                        min: 0.0,
                        max: 65535.0,
                        step: 1.0,
                        default: 0.0,
                    },
                    auto: true,
                },
            );
        }
        let has_ae = probe(self, &INQ_AE_MODE)?;
        if has_ae {
            for (c, _, q, r) in Self::ae_ranges() {
                if probe(self, &q)? {
                    caps.controls.insert(
                        c,
                        Capability {
                            range: r,
                            auto: true,
                        },
                    );
                }
            }
        }
        if probe(self, &INQ_WB_MODE)? {
            for (c, q) in [
                (Control::WbRedGain, INQ_RGAIN),
                (Control::WbBlueGain, INQ_BGAIN),
            ] {
                if probe(self, &q)? {
                    caps.controls.insert(
                        c,
                        Capability {
                            range: ranged(255.0),
                            auto: true,
                        },
                    );
                }
            }
        }
        self.caps = Some(caps.clone());
        Ok(caps)
    }

    fn get(&mut self, c: Control) -> Result<Reading> {
        let a = self.addr;
        let _ = a;
        match c {
            Control::Zoom => {
                let r = self.ask(&INQ_ZOOM_POS)?;
                if r.len() < 4 {
                    return Err(CamError::Protocol("short zoom answer".into()));
                }
                Ok(Reading {
                    value: f32::from(from_nibbles(&r)),
                    auto: false,
                })
            }
            Control::Focus => {
                let p = self.ask(&INQ_FOCUS_POS)?;
                let m = self.ask(&INQ_FOCUS_AUTO)?;
                if p.len() < 4 || m.is_empty() {
                    return Err(CamError::Protocol("short focus answer".into()));
                }
                Ok(Reading {
                    value: f32::from(from_nibbles(&p)),
                    auto: m[0] == 0x02,
                })
            }
            Control::WbRedGain | Control::WbBlueGain => {
                let q = if c == Control::WbRedGain {
                    INQ_RGAIN
                } else {
                    INQ_BGAIN
                };
                let v = self.ask(&q)?;
                let m = self.ask(&INQ_WB_MODE)?;
                if v.len() < 4 || m.is_empty() {
                    return Err(CamError::Protocol("short white balance answer".into()));
                }
                Ok(Reading {
                    value: f32::from((v[2] << 4) | (v[3] & 0xF)),
                    auto: m[0] != WbMode::Manual as u8,
                })
            }
            Control::Exposure | Control::Iris | Control::Gain | Control::Brightness => {
                let (_, _, q, _) = Self::ae_ranges()
                    .into_iter()
                    .find(|(k, ..)| *k == c)
                    .ok_or(CamError::Unsupported(c.label()))?;
                let v = self.ask(&q)?;
                let m = self.ask(&INQ_AE_MODE)?;
                if v.len() < 4 || m.is_empty() {
                    return Err(CamError::Protocol("short exposure answer".into()));
                }
                Ok(Reading {
                    value: f32::from((v[2] << 4) | (v[3] & 0xF)),
                    auto: m[0] == AeMode::Auto as u8,
                })
            }
            other => Err(CamError::Unsupported(other.label())),
        }
    }

    fn set(&mut self, c: Control, value: f32) -> Result<()> {
        let caps = self.capabilities()?;
        let cap = caps
            .controls
            .get(&c)
            .ok_or(CamError::Unsupported(c.label()))?;
        if !cap.range.contains(value) {
            return Err(CamError::OutOfRange {
                what: c.label(),
                min: cap.range.min,
                max: cap.range.max,
                got: value,
            });
        }
        let v = cap.range.snap(value);
        let a = self.addr;
        match c {
            Control::Zoom => self.command(&zoom_direct(a, v as u16)),
            Control::Focus => {
                self.command(&focus_auto(a, false))?;
                self.command(&focus_direct(a, v as u16))
            }
            Control::WbRedGain | Control::WbBlueGain => {
                self.command(&wb_mode(a, WbMode::Manual))?;
                self.command(&wb_gain(a, c == Control::WbBlueGain, v as u8))
            }
            Control::Exposure | Control::Iris | Control::Gain | Control::Brightness => {
                let (_, which, _, _) = Self::ae_ranges()
                    .into_iter()
                    .find(|(k, ..)| *k == c)
                    .ok_or(CamError::Unsupported(c.label()))?;
                self.command(&ae_mode(a, AeMode::Manual))?;
                self.command(&ae_direct(a, which, v as u8))
            }
            other => Err(CamError::Unsupported(other.label())),
        }
    }

    fn set_auto(&mut self, c: Control, on: bool) -> Result<()> {
        let caps = self.capabilities()?;
        if !caps.has_auto(c) {
            return Err(CamError::Unsupported("auto"));
        }
        let a = self.addr;
        match c {
            Control::Focus => self.command(&focus_auto(a, on)),
            Control::WbRedGain | Control::WbBlueGain | Control::WhiteBalance => {
                self.command(&wb_mode(a, if on { WbMode::Auto } else { WbMode::Manual }))
            }
            _ => self.command(&ae_mode(a, if on { AeMode::Auto } else { AeMode::Manual })),
        }
    }

    fn ptz_velocity(&mut self, pan: f32, tilt: f32, zoom: f32) -> Result<()> {
        let caps = self.capabilities()?;
        if !caps.ptz.velocity {
            return Err(CamError::Unsupported("pan/tilt/zoom speed"));
        }
        let a = self.addr;
        if caps.ptz.pan_tilt {
            let m = pan_tilt_drive(a, pan, tilt, &self.limits);
            self.command(&m)?;
        }
        if caps.ptz.zoom {
            self.command(&zoom_drive(a, zoom))?;
        }
        Ok(())
    }

    fn ptz_goto(&mut self, pose: Pose) -> Result<()> {
        let caps = self.capabilities()?;
        if !caps.ptz.absolute {
            return Err(CamError::Unsupported("pan/tilt/zoom position"));
        }
        let (pan, tilt, zoom) = self.pose_units(pose);
        let a = self.addr;
        if caps.ptz.pan_tilt {
            let sp = (self.limits.max_pan_speed, self.limits.max_tilt_speed);
            self.command(&pan_tilt_absolute(a, pan, tilt, sp))?;
        }
        if caps.ptz.zoom {
            self.command(&zoom_direct(a, zoom))?;
        }
        Ok(())
    }

    fn ptz_position(&mut self) -> Result<Pose> {
        let caps = self.capabilities()?;
        let l = self.limits;
        let mut p = Pose::default();
        if caps.ptz.pan_tilt {
            let r = self.ask(&INQ_PAN_TILT_POS)?;
            if r.len() < 8 {
                return Err(CamError::Protocol("short pan/tilt answer".into()));
            }
            let (pan, tilt) = (from_nibbles(&r[0..4]) as i16, from_nibbles(&r[4..8]) as i16);
            let unmap = |v: i16, lo: i16, hi: i16| {
                (f32::from(v) - f32::from(lo)) / (f32::from(hi) - f32::from(lo)) * 2.0 - 1.0
            };
            p.pan = unmap(pan, l.pan.0, l.pan.1);
            p.tilt = unmap(tilt, l.tilt.0, l.tilt.1);
        }
        if caps.ptz.zoom {
            let r = self.ask(&INQ_ZOOM_POS)?;
            if r.len() < 4 {
                return Err(CamError::Protocol("short zoom answer".into()));
            }
            p.zoom = f32::from(from_nibbles(&r)) / f32::from(l.zoom_max);
        }
        Ok(p)
    }

    fn preset_store(&mut self, slot: u8) -> Result<()> {
        if slot >= self.limits.presets {
            return Err(CamError::OutOfRange {
                what: "preset",
                min: 0.0,
                max: f32::from(self.limits.presets - 1),
                got: f32::from(slot),
            });
        }
        let a = self.addr;
        self.command(&preset(a, PresetAction::Set, slot))
    }

    fn preset_recall(&mut self, slot: u8) -> Result<()> {
        if slot >= self.limits.presets {
            return Err(CamError::OutOfRange {
                what: "preset",
                min: 0.0,
                max: f32::from(self.limits.presets - 1),
                got: f32::from(slot),
            });
        }
        let a = self.addr;
        self.command(&preset(a, PresetAction::Recall, slot))
    }
}
