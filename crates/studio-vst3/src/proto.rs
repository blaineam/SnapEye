//! The little binary protocol between the engine and a plugin worker process: a tag byte, a
//! 32-bit length, then that many bytes. Audio does not travel here: it goes through shared memory,
//! and these messages are the doorbell and the control.

use std::io::{self, Read, Write};

/// Engine to worker.
pub const PROCESS: u8 = b'P';
pub const GET_STATE: u8 = b'G';
pub const SET_STATE: u8 = b'S';
pub const QUIT: u8 = b'Q';
/// Worker to engine.
pub const READY: u8 = b'R';
pub const OK: u8 = b'K';
pub const DATA: u8 = b'D';
pub const ERR: u8 = b'E';

pub fn send(w: &mut impl Write, tag: u8, payload: &[u8]) -> io::Result<()> {
    let mut m = Vec::with_capacity(5 + payload.len());
    m.push(tag);
    m.extend((payload.len() as u32).to_le_bytes());
    m.extend(payload);
    w.write_all(&m)?;
    w.flush()
}

pub fn recv(r: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > 64 << 20 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message too large",
        ));
    }
    let mut p = vec![0u8; len];
    r.read_exact(&mut p)?;
    Ok((head[0], p))
}

/// Bytes of shared memory for a block size: input then output, `f32` each.
pub fn shm_len(max_block: usize) -> usize {
    max_block * 4 * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let mut buf = vec![];
        send(&mut buf, SET_STATE, &[1, 2, 3]).unwrap();
        send(&mut buf, QUIT, &[]).unwrap();
        let mut r = &buf[..];
        assert_eq!(recv(&mut r).unwrap(), (SET_STATE, vec![1, 2, 3]));
        assert_eq!(recv(&mut r).unwrap(), (QUIT, vec![]));
        assert!(recv(&mut r).is_err());
    }

    #[test]
    fn absurd_lengths_are_refused() {
        let mut m = vec![PROCESS];
        m.extend(u32::MAX.to_le_bytes());
        assert!(recv(&mut &m[..]).is_err());
    }
}
