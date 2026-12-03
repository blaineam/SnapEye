//! The small part of AMF0 that RTMP commands use.

#[derive(Debug, Clone, PartialEq)]
pub enum Amf {
    Number(f64),
    Bool(bool),
    String(String),
    Object(Vec<(String, Amf)>),
    EcmaArray(Vec<(String, Amf)>),
    Null,
    Undefined,
}

impl Amf {
    pub fn str(s: &str) -> Self {
        Amf::String(s.to_owned())
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Amf::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_num(&self) -> Option<f64> {
        match self {
            Amf::Number(n) => Some(*n),
            _ => None,
        }
    }
    pub fn get(&self, key: &str) -> Option<&Amf> {
        match self {
            Amf::Object(v) | Amf::EcmaArray(v) => v.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

pub fn encode(values: &[Amf]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in values {
        enc(&mut out, v);
    }
    out
}

fn enc(out: &mut Vec<u8>, v: &Amf) {
    match v {
        Amf::Number(n) => {
            out.push(0);
            out.extend_from_slice(&n.to_be_bytes());
        }
        Amf::Bool(b) => {
            out.push(1);
            out.push(*b as u8);
        }
        Amf::String(s) => {
            out.push(2);
            put_str(out, s);
        }
        Amf::Object(props) => {
            out.push(3);
            for (k, v) in props {
                put_str(out, k);
                enc(out, v);
            }
            out.extend_from_slice(&[0, 0, 9]);
        }
        Amf::EcmaArray(props) => {
            out.push(8);
            out.extend_from_slice(&(props.len() as u32).to_be_bytes());
            for (k, v) in props {
                put_str(out, k);
                enc(out, v);
            }
            out.extend_from_slice(&[0, 0, 9]);
        }
        Amf::Null => out.push(5),
        Amf::Undefined => out.push(6),
    }
}

/// Decode every value in `buf`. Stops quietly at a marker it does not know.
pub fn decode(buf: &[u8]) -> Vec<Amf> {
    let mut pos = 0;
    let mut out = Vec::new();
    while pos < buf.len() {
        match dec(buf, &mut pos) {
            Some(v) => out.push(v),
            None => break,
        }
    }
    out
}

fn take<'a>(b: &'a [u8], pos: &mut usize, n: usize) -> Option<&'a [u8]> {
    let s = b.get(*pos..pos.checked_add(n)?)?;
    *pos += n;
    Some(s)
}

fn get_str(b: &[u8], pos: &mut usize) -> Option<String> {
    let l = u16::from_be_bytes(take(b, pos, 2)?.try_into().ok()?) as usize;
    Some(String::from_utf8_lossy(take(b, pos, l)?).into_owned())
}

fn props(b: &[u8], pos: &mut usize) -> Option<Vec<(String, Amf)>> {
    let mut v = Vec::new();
    loop {
        if b.get(*pos..*pos + 3)? == [0, 0, 9] {
            *pos += 3;
            return Some(v);
        }
        let k = get_str(b, pos)?;
        v.push((k, dec(b, pos)?));
    }
}

fn dec(b: &[u8], pos: &mut usize) -> Option<Amf> {
    let m = *take(b, pos, 1)?.first()?;
    Some(match m {
        0 => Amf::Number(f64::from_be_bytes(take(b, pos, 8)?.try_into().ok()?)),
        1 => Amf::Bool(*take(b, pos, 1)?.first()? != 0),
        2 => Amf::String(get_str(b, pos)?),
        3 => Amf::Object(props(b, pos)?),
        8 => {
            take(b, pos, 4)?;
            Amf::EcmaArray(props(b, pos)?)
        }
        5 => Amf::Null,
        6 => Amf::Undefined,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_connect_command() {
        let v = vec![
            Amf::str("connect"),
            Amf::Number(1.0),
            Amf::Object(vec![
                ("app".into(), Amf::str("live")),
                ("flag".into(), Amf::Bool(true)),
            ]),
            Amf::Null,
        ];
        assert_eq!(decode(&encode(&v)), v);
    }

    #[test]
    fn ecma_arrays_and_truncation() {
        let a = Amf::EcmaArray(vec![("width".into(), Amf::Number(1920.0))]);
        let bytes = encode(std::slice::from_ref(&a));
        assert_eq!(decode(&bytes), vec![a]);
        // A cut-off buffer yields what was complete, never a panic.
        assert!(decode(&bytes[..bytes.len() - 2]).is_empty());
        assert!(decode(&[0xff, 1, 2]).is_empty());
    }

    #[test]
    fn known_bytes() {
        // "connect" as the spec writes it: marker 2, length 7, text.
        assert_eq!(
            encode(&[Amf::str("connect")]),
            [2, 0, 7, b'c', b'o', b'n', b'n', b'e', b'c', b't']
        );
        assert_eq!(
            encode(&[Amf::Number(1.0)]),
            [0, 0x3f, 0xf0, 0, 0, 0, 0, 0, 0]
        );
    }
}
