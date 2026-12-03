//! The small part of WebSocket (RFC 6455) the browser output needs: the opening handshake, server
//! frames (unmasked text/binary/ping/close), and reading client frames (masked) so pings, pongs and
//! closes are honoured. No extensions, no fragmentation of our own messages.

use std::io::{self, Read, Write};

use base64::Engine;
use sha1::{Digest, Sha1};

const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

pub fn accept_key(client_key: &str) -> String {
    let mut h = Sha1::new();
    h.update(client_key.trim().as_bytes());
    h.update(GUID.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(h.finalize())
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Opcode {
    Text,
    Binary,
    Close,
    Ping,
    Pong,
    Continuation,
}

impl Opcode {
    fn code(self) -> u8 {
        match self {
            Opcode::Continuation => 0,
            Opcode::Text => 1,
            Opcode::Binary => 2,
            Opcode::Close => 8,
            Opcode::Ping => 9,
            Opcode::Pong => 10,
        }
    }
    fn from(c: u8) -> Option<Opcode> {
        Some(match c {
            0 => Opcode::Continuation,
            1 => Opcode::Text,
            2 => Opcode::Binary,
            8 => Opcode::Close,
            9 => Opcode::Ping,
            10 => Opcode::Pong,
            _ => return None,
        })
    }
}

/// One unmasked server frame.
pub fn encode_frame(op: Opcode, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![0x80 | op.code()];
    match payload.len() {
        n if n < 126 => f.push(n as u8),
        n if n <= 0xFFFF => {
            f.push(126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            f.push(127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    f.extend_from_slice(payload);
    f
}

/// Read one client frame (masked). Frames over `max` bytes are refused so a client cannot make us
/// allocate without limit.
pub fn read_frame<R: Read>(r: &mut R, max: usize) -> io::Result<(Opcode, Vec<u8>)> {
    let mut h = [0u8; 2];
    r.read_exact(&mut h)?;
    let op = Opcode::from(h[0] & 0x0F)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad opcode"))?;
    let masked = h[1] & 0x80 != 0;
    let mut len = (h[1] & 0x7F) as u64;
    if len == 126 {
        let mut b = [0u8; 2];
        r.read_exact(&mut b)?;
        len = u16::from_be_bytes(b) as u64;
    } else if len == 127 {
        let mut b = [0u8; 8];
        r.read_exact(&mut b)?;
        len = u64::from_be_bytes(b);
    }
    if len as usize > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut mask = [0u8; 4];
    if masked {
        r.read_exact(&mut mask)?;
    }
    let mut data = vec![0u8; len as usize];
    r.read_exact(&mut data)?;
    if masked {
        for (i, b) in data.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Ok((op, data))
}

pub fn write_frame<W: Write>(w: &mut W, op: Opcode, payload: &[u8]) -> io::Result<()> {
    w.write_all(&encode_frame(op, payload))?;
    w.flush()
}

/// A masked client frame, for tests and the Rust-side test client.
pub fn encode_client_frame(op: Opcode, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut f = vec![0x80 | op.code()];
    match payload.len() {
        n if n < 126 => f.push(0x80 | n as u8),
        n if n <= 0xFFFF => {
            f.push(0x80 | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            f.push(0x80 | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}
