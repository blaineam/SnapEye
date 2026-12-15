//! Strict unpadded base64url, the licence format's only alphabet. Anything else (padding, `+`, `/`,
//! whitespace, non-canonical trailing bits) is refused, exactly as the other verifiers do.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = match chunk.len() {
            3 => u32::from(chunk[0]) << 16 | u32::from(chunk[1]) << 8 | u32::from(chunk[2]),
            2 => u32::from(chunk[0]) << 16 | u32::from(chunk[1]) << 8,
            _ => u32::from(chunk[0]) << 16,
        };
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

/// `None` unless `s` is canonical unpadded base64url.
pub fn decode_strict(s: &str) -> Option<Vec<u8>> {
    if s.is_empty() || s.len() % 4 == 1 {
        return None;
    }
    let mut vals = Vec::with_capacity(s.len());
    for b in s.bytes() {
        vals.push(ALPHABET.iter().position(|&a| a == b)? as u32);
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in vals.chunks(4) {
        let mut n = 0u32;
        for (i, v) in chunk.iter().enumerate() {
            n |= v << (18 - 6 * i);
        }
        let bytes = chunk.len() * 6 / 8;
        for i in 0..bytes {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    // canonical: the encoding of what we decoded is the input (rejects non-zero trailing bits)
    (encode(&out) == s).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_length() {
        for n in 0..40u8 {
            let data: Vec<u8> = (0..n)
                .map(|i| i.wrapping_mul(37).wrapping_add(250))
                .collect();
            if data.is_empty() {
                assert_eq!(decode_strict(&encode(&data)), None);
                continue;
            }
            assert_eq!(
                decode_strict(&encode(&data)).as_deref(),
                Some(&data[..]),
                "len {n}"
            );
        }
    }

    #[test]
    fn refuses_everything_that_is_not_canonical() {
        assert_eq!(decode_strict("QQ").as_deref(), Some(&b"A"[..]));
        for bad in ["QQ==", "QR", "Q", "QQ Q", "Q+Q/", "QQ\n", "é", ""] {
            assert!(decode_strict(bad).is_none(), "{bad:?}");
        }
    }
}
