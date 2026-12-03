//! Read what a finished `.mp4` holds (picture size, number of video frames, track lengths)
//! straight from its boxes, so a recording can report what it wrote and tests can check the file
//! without an external tool. Only plain (non-fragmented) files, which is what SnapEye writes.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackKind {
    Video,
    Audio,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub kind: TrackKind,
    pub width: u32,
    pub height: u32,
    pub samples: u64,
    pub seconds: f64,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// The boxes directly inside `data`: (type, payload).
fn boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= data.len() {
        let Some(size) = be32(data, at) else { break };
        let ty: [u8; 4] = data[at + 4..at + 8].try_into().unwrap_or([0; 4]);
        let (header, size) = match size {
            0 => (8, data.len() - at),
            1 => match be64(data, at + 8) {
                Some(s) => (16, s as usize),
                None => break,
            },
            s => (8, s as usize),
        };
        if size < header || at + size > data.len() {
            break;
        }
        out.push((ty, &data[at + header..at + size]));
        at += size;
    }
    out
}

fn find<'a>(list: &[([u8; 4], &'a [u8])], ty: &[u8; 4]) -> Option<&'a [u8]> {
    list.iter().find(|(t, _)| t == ty).map(|(_, p)| *p)
}

pub fn parse(file: &[u8]) -> Option<Vec<Track>> {
    let top = boxes(file);
    let moov = boxes(find(&top, b"moov")?);
    let mut tracks = Vec::new();
    for (ty, trak) in &moov {
        if ty != b"trak" {
            continue;
        }
        let trak = boxes(trak);
        let tkhd = find(&trak, b"tkhd")?;
        let at = if *tkhd.first()? == 1 { 88 } else { 76 };
        let (width, height) = (be32(tkhd, at)? >> 16, be32(tkhd, at + 4)? >> 16);
        let mdia = boxes(find(&trak, b"mdia")?);
        let mdhd = find(&mdia, b"mdhd")?;
        let (timescale, duration) = if *mdhd.first()? == 1 {
            (be32(mdhd, 20)?, be64(mdhd, 24)?)
        } else {
            (be32(mdhd, 12)?, u64::from(be32(mdhd, 16)?))
        };
        let kind = match find(&mdia, b"hdlr").and_then(|h| h.get(8..12)) {
            Some(b"vide") => TrackKind::Video,
            Some(b"soun") => TrackKind::Audio,
            _ => TrackKind::Other,
        };
        let minf = boxes(find(&mdia, b"minf")?);
        let stbl = boxes(find(&minf, b"stbl")?);
        let samples = u64::from(be32(find(&stbl, b"stsz")?, 8)?);
        tracks.push(Track {
            kind,
            width,
            height,
            samples,
            seconds: duration as f64 / f64::from(timescale.max(1)),
        });
    }
    Some(tracks)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn mk(ty: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(ty);
        v.extend_from_slice(payload);
        v
    }

    fn track(handler: &[u8; 4], w: u32, h: u32, samples: u32, ts: u32, dur: u32) -> Vec<u8> {
        let mut tkhd = vec![0u8; 84];
        tkhd[76..80].copy_from_slice(&(w << 16).to_be_bytes());
        tkhd[80..84].copy_from_slice(&(h << 16).to_be_bytes());
        let mut mdhd = vec![0u8; 24];
        mdhd[12..16].copy_from_slice(&ts.to_be_bytes());
        mdhd[16..20].copy_from_slice(&dur.to_be_bytes());
        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(handler);
        let mut stsz = vec![0u8; 12];
        stsz[8..12].copy_from_slice(&samples.to_be_bytes());
        let stbl = mk(b"stbl", &mk(b"stsz", &stsz));
        let minf = mk(b"minf", &stbl);
        let mdia = mk(
            b"mdia",
            &[mk(b"mdhd", &mdhd), mk(b"hdlr", &hdlr), minf].concat(),
        );
        mk(b"trak", &[mk(b"tkhd", &tkhd), mdia].concat())
    }

    /// A tiny file with one video and one audio track, for other tests too.
    pub fn sample() -> Vec<u8> {
        let moov = mk(
            b"moov",
            &[
                track(b"vide", 1280, 720, 150, 90000, 450_000),
                track(b"soun", 0, 0, 240, 48000, 240_000),
            ]
            .concat(),
        );
        [mk(b"ftyp", b"isom\0\0\0\0"), mk(b"mdat", &[0; 16]), moov].concat()
    }

    #[test]
    fn reads_tracks() {
        let t = parse(&sample()).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(
            t[0],
            Track {
                kind: TrackKind::Video,
                width: 1280,
                height: 720,
                samples: 150,
                seconds: 5.0
            }
        );
        assert_eq!(t[1].kind, TrackKind::Audio);
        assert_eq!(t[1].samples, 240);
        assert!((t[1].seconds - 5.0).abs() < 1e-9);
    }

    #[test]
    fn rejects_garbage_and_truncation() {
        assert!(parse(b"nope").is_none());
        let mut f = sample();
        f.truncate(f.len() - 30);
        assert!(parse(&f).is_none());
    }
}
