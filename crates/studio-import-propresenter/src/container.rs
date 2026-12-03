//! Reading the zip containers ProPresenter writes (`.probundle`, `.proplaylist`, `.pro6x`).
//!
//! ProPresenter's ZIP64 output is known to carry a mis-pointed end-of-archive record, which strict
//! readers reject. We try a normal zip reader first and fall back to scanning local file headers.
//! All sizes are bounded so a hostile archive cannot exhaust memory.

use crate::ImportError;
use std::io::{Cursor, Read};

/// Entry names that must never be trusted as paths. The importer never writes archive entries to
/// disk (entries are only looked up by name in memory, and `extract()` is not used), but a hostile
/// name is still refused so it cannot reach any later code that might.
pub fn name_is_safe(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('\0')
        && !name.split(['/', '\\']).any(|c| c == "..")
        && !(name.len() > 1 && name.as_bytes()[1] == b':')
}

pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
}

const MAX_ENTRIES: usize = 100_000;
const MAX_ENTRY: u64 = 1 << 30;
const MAX_TOTAL: u64 = 4 << 30;

pub fn is_zip(b: &[u8]) -> bool {
    b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06")
}

pub fn read_zip(bytes: &[u8]) -> Result<Vec<Entry>, ImportError> {
    match read_with_crate(bytes) {
        Ok(v) => Ok(v),
        Err(e) => {
            let v = scan_local_headers(bytes);
            if v.is_empty() {
                Err(e)
            } else {
                Ok(v)
            }
        }
    }
}

fn read_with_crate(bytes: &[u8]) -> Result<Vec<Entry>, ImportError> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| ImportError::Corrupt(format!("not a readable zip archive: {e}")))?;
    if z.len() > MAX_ENTRIES {
        return Err(ImportError::Corrupt("archive has too many entries".into()));
    }
    let mut out = Vec::new();
    let mut total = 0u64;
    for i in 0..z.len() {
        let f = match z.by_index(i) {
            Ok(f) => f,
            Err(e) => return Err(ImportError::Corrupt(format!("zip entry unreadable: {e}"))),
        };
        if f.is_dir() {
            continue;
        }
        let Ok(name) = f.name().map(|n| n.into_owned()) else {
            continue;
        };
        // Symlink entries (Unix mode S_IFLNK) carry a link target, not file data: never imported.
        if f.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            continue;
        }
        if !name_is_safe(&name) {
            continue;
        }
        if f.size() > MAX_ENTRY {
            continue;
        }
        let mut data = Vec::new();
        f.take(MAX_ENTRY)
            .read_to_end(&mut data)
            .map_err(|e| ImportError::Corrupt(format!("zip entry '{name}' is damaged: {e}")))?;
        total += data.len() as u64;
        if total > MAX_TOTAL {
            return Err(ImportError::Corrupt(
                "archive is too large to import".into(),
            ));
        }
        out.push(Entry { name, data });
    }
    Ok(out)
}

fn u16le(b: &[u8], p: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(p..p + 2)?.try_into().ok()?))
}
fn u32le(b: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(p..p + 4)?.try_into().ok()?))
}

/// Fallback: walk local file headers front to back. Handles stored and deflated entries whose
/// sizes are in the header, and deflated entries with a trailing data descriptor.
fn scan_local_headers(b: &[u8]) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut total = 0u64;
    while pos + 30 <= b.len() && out.len() < MAX_ENTRIES {
        if u32le(b, pos) != Some(0x0403_4b50) {
            break;
        }
        let (Some(flags), Some(method), Some(csize), Some(usize_), Some(nlen), Some(elen)) = (
            u16le(b, pos + 6),
            u16le(b, pos + 8),
            u32le(b, pos + 18),
            u32le(b, pos + 22),
            u16le(b, pos + 26),
            u16le(b, pos + 28),
        ) else {
            break;
        };
        // Encrypted entries (traditional or AES, method 99) are never read.
        if flags & 1 != 0 || method == 99 {
            break;
        }
        let name_start = pos + 30;
        let Some(name_b) = b.get(name_start..name_start + nlen as usize) else {
            break;
        };
        let name = String::from_utf8_lossy(name_b).into_owned();
        let data_start = name_start + nlen as usize + elen as usize;
        let has_desc = flags & 8 != 0;
        let (data, next) = match method {
            0 if !has_desc || csize != 0 => {
                let end = data_start.saturating_add(csize as usize);
                let Some(d) = b.get(data_start..end) else {
                    break;
                };
                (d.to_vec(), end)
            }
            8 => {
                let Some(rest) = b.get(data_start..) else {
                    break;
                };
                let mut dec = flate2::bufread::DeflateDecoder::new(rest);
                let mut d = Vec::new();
                let limit = if usize_ > 0 {
                    u64::from(usize_).min(MAX_ENTRY)
                } else {
                    MAX_ENTRY
                };
                if (&mut dec).take(limit).read_to_end(&mut d).is_err() {
                    break;
                }
                let consumed = dec.total_in() as usize;
                let mut end = data_start + consumed;
                if has_desc {
                    // Optional signature then crc + two sizes (4 or 8 byte sizes).
                    if u32le(b, end) == Some(0x0807_4b50) {
                        end += 4;
                    }
                    end += 12;
                }
                (d, end)
            }
            _ => break,
        };
        if !name.ends_with('/') && name_is_safe(&name) {
            total += data.len() as u64;
            if total > MAX_TOTAL {
                break;
            }
            out.push(Entry { name, data });
        }
        if next <= pos {
            break;
        }
        pos = next;
    }
    out
}

#[cfg(test)]
pub mod testutil {
    use std::io::Write;

    /// A zip writer for tests: stored or deflated entries through the `zip` crate.
    pub fn make_zip(entries: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default().compression_method(if deflate {
                zip::CompressionMethod::Deflated
            } else {
                zip::CompressionMethod::Stored
            });
            for (n, d) in entries {
                w.start_file(*n, opts).unwrap();
                w.write_all(d).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::make_zip;
    use super::*;

    #[test]
    fn reads_both_methods() {
        for deflate in [false, true] {
            let z = make_zip(
                &[("a.pro", b"hello"), ("/Users/x/bg.png", &[1, 2, 3])],
                deflate,
            );
            let e = read_zip(&z).unwrap();
            assert_eq!(e.len(), 2);
            assert_eq!(e[0].data, b"hello");
        }
    }

    #[test]
    fn falls_back_when_the_end_record_is_wrong() {
        let mut z = make_zip(&[("data", b"abcdef"), ("s.pro", b"xyz")], true);
        // Destroy the end-of-central-directory record, as a mis-pointed ZIP64 one would.
        let n = z.len();
        for b in &mut z[n - 22..] {
            *b = 0;
        }
        let e = read_zip(&z).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[1].name, "s.pro");
        assert_eq!(e[1].data, b"xyz");
    }

    #[test]
    fn malicious_names_symlinks_and_encryption_are_refused() {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            w.start_file("../../evil.pro", o).unwrap();
            w.write_all(b"x").unwrap();
            w.start_file("/abs/ok.png", o).unwrap();
            w.write_all(b"ok").unwrap();
            w.start_file("C:\\win.png", o).unwrap();
            w.write_all(b"x").unwrap();
            w.add_symlink("link.png", "/etc/passwd", o).unwrap();
            w.start_file("good.pro", o).unwrap();
            w.write_all(b"g").unwrap();
            w.finish().unwrap();
        }
        let e = read_zip(&buf.into_inner()).unwrap();
        let names: Vec<&str> = e.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["/abs/ok.png", "good.pro"]);

        // An entry flagged as encrypted (as an AES entry would be) is an error, not garbage data.
        let mut z = make_zip(&[("a.pro", b"hello")], false);
        for i in 0..z.len().saturating_sub(4) {
            if &z[i..i + 4] == b"PK\x03\x04" {
                z[i + 6] |= 1;
            }
            if &z[i..i + 4] == b"PK\x01\x02" {
                z[i + 8] |= 1;
            }
        }
        let r = read_zip(&z);
        assert!(r.is_err() || r.unwrap().iter().all(|e| e.data != b"hello"));

        // A header that declares a gigantic size on tiny data neither allocates it nor panics.
        let mut z = make_zip(&[("a.pro", b"hello")], false);
        for i in 0..z.len().saturating_sub(4) {
            if &z[i..i + 4] == b"PK\x03\x04" {
                z[i + 22..i + 26].copy_from_slice(&[0xff; 4]);
            }
            if &z[i..i + 4] == b"PK\x01\x02" {
                z[i + 24..i + 28].copy_from_slice(&[0xff; 4]);
            }
        }
        let _ = read_zip(&z);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(read_zip(b"PK\x03\x04garbage").is_err());
        assert!(read_zip(b"").is_err());
    }
}
