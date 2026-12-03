//! The little binary protocol between the engine and a plugin worker process: a tag byte, a
//! 32-bit length, then that many bytes. Audio does not travel here: it goes through shared memory,
//! and these messages are the doorbell and the control.

use std::io::{self, Read, Write};

/// Engine to worker.
pub const PROCESS: u8 = b'P';
pub const GET_STATE: u8 = b'G';
pub const SET_STATE: u8 = b'S';
pub const QUIT: u8 = b'Q';
pub const LIST_PARAMS: u8 = b'L';
pub const SET_PARAM: u8 = b'M';
pub const GET_PARAM: u8 = b'N';
pub const OPEN_EDITOR: u8 = b'O';
pub const CLOSE_EDITOR: u8 = b'C';
pub const POLL_RESIZE: u8 = b'Z';
pub const EDITOR_SIZE: u8 = b'z';
/// Show or hide the worker's own editor window and place it: visible u8, x i32, y i32.
pub const SET_WINDOW: u8 = b'V';
/// Ask what the worker's own editor window looks like (for tests and diagnostics).
pub const WINDOW_INFO: u8 = b'I';
/// `OPEN_EDITOR` with this parent asks the worker to make a window of its own (macOS, where a
/// plug-in cannot be embedded in another process's view).
pub const OWN_WINDOW: u64 = u64::MAX;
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

/// One parameter as sent in a `LIST_PARAMS` reply: id, default, steps, name length, name.
pub fn encode_param(id: u32, default: f64, steps: u32, name: &str) -> Vec<u8> {
    let mut v = vec![];
    v.extend(id.to_le_bytes());
    v.extend(default.to_le_bytes());
    v.extend(steps.to_le_bytes());
    let n = name.len().min(u16::MAX as usize);
    v.extend((n as u16).to_le_bytes());
    v.extend(&name.as_bytes()[..n]);
    v
}

/// The inverse of repeated [`encode_param`].
pub fn decode_params(mut b: &[u8]) -> Vec<(u32, f64, u32, String)> {
    let mut out = vec![];
    while b.len() >= 18 {
        let id = u32::from_le_bytes(b[0..4].try_into().unwrap());
        let default = f64::from_le_bytes(b[4..12].try_into().unwrap());
        let steps = u32::from_le_bytes(b[12..16].try_into().unwrap());
        let n = u16::from_le_bytes(b[16..18].try_into().unwrap()) as usize;
        if b.len() < 18 + n {
            break;
        }
        out.push((
            id,
            default,
            steps,
            String::from_utf8_lossy(&b[18..18 + n]).into_owned(),
        ));
        b = &b[18 + n..];
    }
    out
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
    fn parameter_lists_round_trip() {
        let mut b = encode_param(7, 0.5, 0, "Gain");
        b.extend(encode_param(9, 0.0, 1, "On"));
        assert_eq!(
            decode_params(&b),
            vec![
                (7, 0.5, 0, "Gain".to_string()),
                (9, 0.0, 1, "On".to_string())
            ]
        );
    }

    #[test]
    fn absurd_lengths_are_refused() {
        let mut m = vec![PROCESS];
        m.extend(u32::MAX.to_le_bytes());
        assert!(recv(&mut &m[..]).is_err());
    }
}
