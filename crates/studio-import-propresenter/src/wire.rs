//! A tiny protobuf wire walker used only to *notice* fields the typed definitions do not know, so
//! they can be listed in the import report instead of vanishing. It never allocates per field and
//! stops at the first malformed byte (no panics, no loops).

/// One unknown top-level field: its number, wire type and payload size in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownField {
    pub number: u32,
    pub wire_type: u8,
    pub len: usize,
}

fn varint(b: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for i in 0..10 {
        let byte = *b.get(*pos)?;
        *pos += 1;
        v |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Top-level fields of `bytes` whose number is not in `known`. Stops silently at malformed data.
pub fn unknown_fields(bytes: &[u8], known: &[u32]) -> Vec<UnknownField> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let Some(key) = varint(bytes, &mut pos) else {
            break;
        };
        let number = (key >> 3) as u32;
        let wt = (key & 7) as u8;
        let len = match wt {
            0 => {
                let s = pos;
                if varint(bytes, &mut pos).is_none() {
                    break;
                }
                pos - s
            }
            1 => {
                pos += 8;
                8
            }
            2 => {
                let Some(l) = varint(bytes, &mut pos) else {
                    break;
                };
                let l = usize::try_from(l).unwrap_or(usize::MAX);
                if l > bytes.len().saturating_sub(pos) {
                    break;
                }
                pos += l;
                l
            }
            5 => {
                pos += 4;
                4
            }
            _ => break,
        };
        if pos > bytes.len() {
            break;
        }
        if number == 0 {
            break;
        }
        if !known.contains(&number) {
            out.push(UnknownField {
                number,
                wire_type: wt,
                len,
            });
        }
    }
    out
}
