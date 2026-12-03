//! A simulated VISCA camera: implements the command set, keeps state, records every message it
//! receives (so tests can assert exact bytes) and can be told to misbehave (no ACK, buffer full,
//! errors, never completing, unsupported commands).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::UdpSocket;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;

#[derive(Clone, Debug, Default)]
pub struct Faults {
    /// Never reply to anything.
    pub silent: bool,
    /// Answer the next n commands with "buffer full" (03).
    pub busy: u32,
    /// Answer the next command with this error code instead of completing.
    pub error_next: Option<u8>,
    /// ACK but never send the completion.
    pub never_complete: bool,
    /// Drop the ACK of the next n commands (the command still takes effect).
    pub drop_ack: u32,
}

pub struct SimCamera {
    pub addr: u8,
    pub limits: Limits,
    pub pan: i16,
    pub tilt: i16,
    pub zoom: u16,
    pub focus: u16,
    pub focus_auto: bool,
    pub wb_mode: u8,
    pub r_gain: u8,
    pub b_gain: u8,
    pub ae_mode: u8,
    pub shutter: u8,
    pub iris: u8,
    pub gain: u8,
    pub bright: u8,
    pub presets: BTreeMap<u8, (i16, i16, u16)>,
    /// Current speed demand: pan, tilt (-1..1 of max) and zoom (-1..1).
    pub vel: (f32, f32, f32),
    /// Inquiry bodies and command prefixes (after the 8x 01/09) the camera does not understand.
    pub unsupported: BTreeSet<Vec<u8>>,
    pub faults: Faults,
    /// Every message received, in order.
    pub received: Vec<Vec<u8>>,
}

impl SimCamera {
    pub fn new() -> SimCamera {
        SimCamera {
            addr: 1,
            limits: Limits::default(),
            pan: 0,
            tilt: 0,
            zoom: 0,
            focus: 0x1000,
            focus_auto: true,
            wb_mode: 0,
            r_gain: 0x80,
            b_gain: 0x80,
            ae_mode: 0,
            shutter: 8,
            iris: 8,
            gain: 4,
            bright: 14,
            presets: BTreeMap::new(),
            vel: (0.0, 0.0, 0.0),
            unsupported: BTreeSet::new(),
            faults: Faults::default(),
            received: vec![],
        }
    }

    /// Integrate speed moves over `dt` seconds (full pan speed crosses the range in 10 s).
    pub fn advance(&mut self, dt: f32) {
        let l = self.limits;
        let step = |cur: i16, lo: i16, hi: i16, v: f32| {
            (f32::from(cur) + v * dt * (f32::from(hi) - f32::from(lo)) / 10.0)
                .clamp(f32::from(lo), f32::from(hi)) as i16
        };
        self.pan = step(self.pan, l.pan.0, l.pan.1, self.vel.0);
        self.tilt = step(self.tilt, l.tilt.0, l.tilt.1, self.vel.1);
        self.zoom = (f32::from(self.zoom) + self.vel.2 * dt * f32::from(l.zoom_max) / 8.0)
            .clamp(0.0, f32::from(l.zoom_max)) as u16;
    }

    fn reply_ok(&mut self) -> Vec<Vec<u8>> {
        let mut out = vec![];
        if self.faults.drop_ack > 0 {
            self.faults.drop_ack -= 1;
        } else {
            out.push(vec![0x90, 0x41, 0xFF]);
        }
        if !self.faults.never_complete {
            out.push(vec![0x90, 0x51, 0xFF]);
        }
        out
    }

    fn err(&self, code: u8) -> Vec<Vec<u8>> {
        vec![vec![0x90, 0x60, code, 0xFF]]
    }

    fn answer(&self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut m = vec![0x90, 0x50];
        m.extend_from_slice(bytes);
        m.push(0xFF);
        vec![m]
    }

    /// Handle one VISCA message and return the replies, in order.
    pub fn handle(&mut self, msg: &[u8]) -> Vec<Vec<u8>> {
        self.received.push(msg.to_vec());
        if self.faults.silent {
            return vec![];
        }
        if msg.len() < 4 || msg.last() != Some(&0xFF) || msg[0] != (0x80 | self.addr) {
            return self.err(0x01);
        }
        let body = &msg[2..msg.len() - 1];
        if self.unsupported.iter().any(|p| body.starts_with(p)) {
            return self.err(0x02);
        }
        match msg[1] {
            0x09 => self.inquiry(body),
            0x01 => {
                if self.faults.busy > 0 {
                    self.faults.busy -= 1;
                    return self.err(0x03);
                }
                if let Some(c) = self.faults.error_next.take() {
                    return self.err(c);
                }
                if self.command(body) {
                    self.reply_ok()
                } else {
                    self.err(0x02)
                }
            }
            _ => self.err(0x02),
        }
    }

    fn inquiry(&mut self, b: &[u8]) -> Vec<Vec<u8>> {
        let n = |v: u16| nibbles16(v);
        match b {
            [0x06, 0x12] => {
                let mut v = n(self.pan as u16).to_vec();
                v.extend_from_slice(&n(self.tilt as u16));
                self.answer(&v)
            }
            [0x04, 0x47] => self.answer(&n(self.zoom)),
            [0x04, 0x48] => self.answer(&n(self.focus)),
            [0x04, 0x38] => self.answer(&[if self.focus_auto { 0x02 } else { 0x03 }]),
            [0x04, 0x35] => self.answer(&[self.wb_mode]),
            [0x04, 0x39] => self.answer(&[self.ae_mode]),
            [0x04, 0x43] => self.answer(&[0, 0, self.r_gain >> 4, self.r_gain & 0xF]),
            [0x04, 0x44] => self.answer(&[0, 0, self.b_gain >> 4, self.b_gain & 0xF]),
            [0x04, 0x4A] => self.answer(&[0, 0, self.shutter >> 4, self.shutter & 0xF]),
            [0x04, 0x4B] => self.answer(&[0, 0, self.iris >> 4, self.iris & 0xF]),
            [0x04, 0x4C] => self.answer(&[0, 0, self.gain >> 4, self.gain & 0xF]),
            [0x04, 0x4D] => self.answer(&[0, 0, self.bright >> 4, self.bright & 0xF]),
            _ => self.err(0x02),
        }
    }

    /// Execute a command body (the bytes after `8x 01`); false if it is not understood.
    fn command(&mut self, b: &[u8]) -> bool {
        let l = self.limits;
        match b {
            [0x06, 0x01, vv, ww, p, q] => {
                let sign = |code: u8, neg: u8, pos: u8| match code {
                    c if c == neg => -1.0,
                    c if c == pos => 1.0,
                    _ => 0.0,
                };
                self.vel.0 = sign(*p, 0x01, 0x02) * f32::from(*vv) / f32::from(l.max_pan_speed);
                self.vel.1 = sign(*q, 0x02, 0x01) * f32::from(*ww) / f32::from(l.max_tilt_speed);
                true
            }
            [0x06, 0x02, _, _, p0, p1, p2, p3, t0, t1, t2, t3] => {
                self.vel = (0.0, 0.0, self.vel.2);
                self.pan = (from_nibbles(&[*p0, *p1, *p2, *p3]) as i16).clamp(l.pan.0, l.pan.1);
                self.tilt = (from_nibbles(&[*t0, *t1, *t2, *t3]) as i16).clamp(l.tilt.0, l.tilt.1);
                true
            }
            [0x06, 0x04] => {
                self.pan = 0;
                self.tilt = 0;
                true
            }
            [0x04, 0x07, code] => {
                self.vel.2 = match code >> 4 {
                    0x2 => f32::from(code & 7) / 7.0,
                    0x3 => -f32::from(code & 7) / 7.0,
                    _ => 0.0,
                };
                true
            }
            [0x04, 0x47, a, b2, c, d] => {
                self.zoom = from_nibbles(&[*a, *b2, *c, *d]).min(l.zoom_max);
                true
            }
            [0x04, 0x48, a, b2, c, d] => {
                self.focus = from_nibbles(&[*a, *b2, *c, *d]);
                true
            }
            [0x04, 0x38, m] => {
                self.focus_auto = *m == 0x02;
                true
            }
            [0x04, 0x3F, act, slot] if *slot < l.presets => {
                match act {
                    0 => {
                        self.presets.remove(slot);
                    }
                    1 => {
                        self.presets.insert(*slot, (self.pan, self.tilt, self.zoom));
                    }
                    2 => {
                        if let Some((p, t, z)) = self.presets.get(slot) {
                            (self.pan, self.tilt, self.zoom) = (*p, *t, *z);
                            self.vel = (0.0, 0.0, 0.0);
                        }
                    }
                    _ => return false,
                }
                true
            }
            [0x04, 0x35, m] => {
                self.wb_mode = *m;
                true
            }
            [0x04, 0x43, 0, 0, h, lo] => {
                self.r_gain = (h << 4) | lo;
                true
            }
            [0x04, 0x44, 0, 0, h, lo] => {
                self.b_gain = (h << 4) | lo;
                true
            }
            [0x04, 0x39, m] => {
                self.ae_mode = *m;
                true
            }
            [0x04, 0x4A, 0, 0, h, lo] => {
                self.shutter = (h << 4) | lo;
                true
            }
            [0x04, 0x4B, 0, 0, h, lo] => {
                self.iris = (h << 4) | lo;
                true
            }
            [0x04, 0x4C, 0, 0, h, lo] => {
                self.gain = (h << 4) | lo;
                true
            }
            [0x04, 0x4D, 0, 0, h, lo] => {
                self.bright = (h << 4) | lo;
                true
            }
            _ => false,
        }
    }
}

impl Default for SimCamera {
    fn default() -> Self {
        SimCamera::new()
    }
}

/// A shared handle so the test can inspect the camera the driver is talking to.
pub type Shared = Arc<Mutex<SimCamera>>;

pub fn shared() -> Shared {
    Arc::new(Mutex::new(SimCamera::new()))
}

/// In-process transport straight into a [`SimCamera`].
pub struct SimTransport {
    pub cam: Shared,
    queue: VecDeque<Vec<u8>>,
}

impl SimTransport {
    pub fn new(cam: Shared) -> SimTransport {
        SimTransport {
            cam,
            queue: VecDeque::new(),
        }
    }
}

impl ViscaTransport for SimTransport {
    fn send(&mut self, msg: &[u8]) -> Result<()> {
        let replies = self
            .cam
            .lock()
            .map_err(|_| CamError::Io("sim poisoned".into()))?
            .handle(msg);
        self.queue.extend(replies);
        Ok(())
    }

    fn recv(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>> {
        Ok(self.queue.pop_front())
    }

    fn describe(&self) -> String {
        "simulated VISCA camera".into()
    }

    fn flush(&mut self) {
        self.queue.clear();
    }
}

/// A UDP server speaking VISCA-over-IP on localhost, backed by a [`SimCamera`], so the real
/// [`UdpTransport`] is exercised end to end.
pub struct UdpServer {
    pub port: u16,
    pub cam: Shared,
    stop: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    /// Every datagram received, raw (header included).
    pub datagrams: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl UdpServer {
    pub fn start(cam: Shared) -> UdpServer {
        let sock = UdpSocket::bind("127.0.0.1:0").expect("bind");
        sock.set_read_timeout(Some(Duration::from_millis(20)))
            .expect("timeout");
        let port = sock.local_addr().expect("addr").port();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let datagrams = Arc::new(Mutex::new(Vec::new()));
        let (c2, s2, d2) = (cam.clone(), stop.clone(), datagrams.clone());
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            while !s2.load(std::sync::atomic::Ordering::Relaxed) {
                let Ok((n, from)) = sock.recv_from(&mut buf) else {
                    continue;
                };
                if let Ok(mut d) = d2.lock() {
                    d.push(buf[..n].to_vec());
                }
                let Ok((_ty, seq, payload)) = ip_unframe(&buf[..n]) else {
                    continue;
                };
                let replies = match c2.lock() {
                    Ok(mut c) => c.handle(payload),
                    Err(_) => continue,
                };
                for r in replies {
                    let mut f = vec![0x01, 0x11];
                    f.extend_from_slice(&(r.len() as u16).to_be_bytes());
                    f.extend_from_slice(&seq.to_be_bytes());
                    f.extend_from_slice(&r);
                    let _ = sock.send_to(&f, from);
                }
            }
        });
        UdpServer {
            port,
            cam,
            stop,
            handle: Some(handle),
            datagrams,
        }
    }
}

impl Drop for UdpServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
