//! A crash-tolerant MP4 backup: the program written as fragmented MP4 (H.264 + AAC), one fragment
//! per keyframe interval. The header (`moov`) comes first and every fragment is complete on its
//! own, so a file from a computer that lost power plays up to the last finished fragment, and the
//! file opens in any player, editor or browser, which FLV does not.
//!
//! The picture has no B-frames (the encoders here do not make them), so decode time equals
//! presentation time. The header is written once both configurations are known (or five seconds of
//! picture have passed without a sound configuration, and then there is no sound track).

use crate::stream::{Packet, Recorder};
use std::io::{self, Write};

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = ((8 + body.len()) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

fn full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut b = vec![version];
    b.extend_from_slice(&flags.to_be_bytes()[1..]);
    b.extend_from_slice(body);
    bx(kind, &b)
}

fn u32b(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

fn matrix() -> Vec<u8> {
    let mut m = vec![];
    for v in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] {
        m.extend_from_slice(&u32b(v));
    }
    m
}

fn tkhd(id: u32, w: u32, h: u32, audio: bool) -> Vec<u8> {
    let mut b = vec![];
    b.extend_from_slice(&[0; 8]); // creation, modification
    b.extend_from_slice(&u32b(id));
    b.extend_from_slice(&[0; 4]); // reserved
    b.extend_from_slice(&[0; 4]); // duration (unknown: fragmented)
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&[0, 0, 0, 0]); // layer, alternate group
    b.extend_from_slice(&[if audio { 1 } else { 0 }, 0, 0, 0]); // volume
    b.extend_from_slice(&matrix());
    b.extend_from_slice(&u32b(w << 16));
    b.extend_from_slice(&u32b(h << 16));
    full(b"tkhd", 0, 3, &b)
}

fn mdia(timescale: u32, handler: &[u8; 4], name: &str, minf: Vec<u8>) -> Vec<u8> {
    let mut mdhd = vec![];
    mdhd.extend_from_slice(&[0; 8]);
    mdhd.extend_from_slice(&u32b(timescale));
    mdhd.extend_from_slice(&[0; 4]);
    mdhd.extend_from_slice(&[0x55, 0xc4, 0, 0]); // language "und"
    let mut hdlr = vec![0; 4];
    hdlr.extend_from_slice(handler);
    hdlr.extend_from_slice(&[0; 12]);
    hdlr.extend_from_slice(name.as_bytes());
    hdlr.push(0);
    let mut body = full(b"mdhd", 0, 0, &mdhd);
    body.extend(full(b"hdlr", 0, 0, &hdlr));
    body.extend(minf);
    bx(b"mdia", &body)
}

fn minf(media_header: Vec<u8>, stsd_entry: Vec<u8>) -> Vec<u8> {
    let dref = full(b"dref", 0, 0, &{
        let mut v = u32b(1).to_vec();
        v.extend(full(b"url ", 0, 1, &[]));
        v
    });
    let mut stbl = full(b"stsd", 0, 0, &{
        let mut v = u32b(1).to_vec();
        v.extend(stsd_entry);
        v
    });
    for k in [b"stts", b"stsc", b"stco"] {
        stbl.extend(full(k, 0, 0, &u32b(0)));
    }
    stbl.extend(full(b"stsz", 0, 0, &[0; 8]));
    let mut body = media_header;
    body.extend(bx(b"dinf", &dref));
    body.extend(bx(b"stbl", &stbl));
    bx(b"minf", &body)
}

fn avc1(w: u32, h: u32, avcc: &[u8]) -> Vec<u8> {
    let mut b = vec![0; 6];
    b.extend_from_slice(&[0, 1]); // data reference index
    b.extend_from_slice(&[0; 16]);
    b.extend_from_slice(&(w as u16).to_be_bytes());
    b.extend_from_slice(&(h as u16).to_be_bytes());
    b.extend_from_slice(&u32b(0x0048_0000)); // 72 dpi
    b.extend_from_slice(&u32b(0x0048_0000));
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&[0, 1]); // frame count
    b.extend_from_slice(&[0; 32]); // compressor name
    b.extend_from_slice(&[0, 0x18, 0xff, 0xff]); // depth, pre-defined
    b.extend(bx(b"avcC", avcc));
    bx(b"avc1", &b)
}

fn descr(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut v = vec![tag, 0x80, 0x80, 0x80, body.len() as u8];
    v.extend_from_slice(body);
    v
}

fn mp4a(rate: u32, channels: u8, asc: &[u8]) -> Vec<u8> {
    let mut b = vec![0; 6];
    b.extend_from_slice(&[0, 1]);
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&[0, u16::from(channels) as u8]);
    b.extend_from_slice(&[0, 16, 0, 0, 0, 0]);
    b.extend_from_slice(&u32b(rate << 16));
    let mut dec = vec![0x40, 0x15, 0, 0, 0]; // AAC-LC, audio stream, buffer size
    dec.extend_from_slice(&[0; 8]); // max and average bitrate (unknown)
    dec.extend(descr(5, asc));
    let mut es = vec![0, 2, 0]; // ES_ID, flags
    es.extend(descr(4, &dec));
    es.extend(descr(6, &[2]));
    b.extend(full(b"esds", 0, 0, &descr(3, &es)));
    bx(b"mp4a", &b)
}

struct Sample {
    pts: u32,
    key: bool,
    data: Vec<u8>,
}

#[derive(Default)]
struct Track {
    samples: Vec<Sample>,
}

/// One track's part of a fragment: track id, decode time, rows of (duration, size, key), data.
type TrafSpec = (u32, u32, Vec<(u32, u32, bool)>, Vec<u8>);

/// What survives a power cut: the file cut back to its last complete fragment. A torn fragment at
/// the end is dropped (some players refuse a file that ends inside one; this makes it clean).
pub fn recover(data: &[u8]) -> &[u8] {
    let mut at = 0;
    let mut good = 0;
    let mut open_moof = false;
    while at + 8 <= data.len() {
        let len = u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]) as usize;
        if len < 8 || at + len > data.len() {
            break;
        }
        match &data[at + 4..at + 8] {
            b"moof" => open_moof = true,
            b"mdat" => open_moof = false,
            _ => {}
        }
        at += len;
        if !open_moof {
            good = at;
        }
    }
    &data[..good]
}

/// Writes fragmented MP4 to any `Write`.
pub struct Mp4Writer<W: Write> {
    w: W,
    sps_pps: Option<(Vec<u8>, Vec<u8>)>,
    asc: Option<Vec<u8>>,
    started: bool,
    video: Track,
    audio: Track,
    audio_rate: u32,
    seq: u32,
    last_video_delta: u32,
    broken: bool,
    held: Vec<Packet>,
    held_from: Option<u32>,
}

impl<W: Write> Mp4Writer<W> {
    pub fn new(w: W) -> Self {
        Self {
            w,
            sps_pps: None,
            asc: None,
            started: false,
            video: Track::default(),
            audio: Track::default(),
            audio_rate: 48000,
            seq: 0,
            last_video_delta: 33,
            broken: false,
            held: vec![],
            held_from: None,
        }
    }

    fn init(&mut self) -> io::Result<()> {
        let (sps, pps) = self
            .sps_pps
            .clone()
            .ok_or_else(|| io::Error::other("the picture settings came after the picture"))?;
        let (w, h) = crate::avc::sps_resolution(&sps).unwrap_or((1280, 720));
        let mut ftyp = b"isom".to_vec();
        ftyp.extend_from_slice(&u32b(512));
        for b in [b"isom", b"iso5", b"iso6", b"avc1", b"mp41"] {
            ftyp.extend_from_slice(b);
        }
        let mut out = bx(b"ftyp", &ftyp);

        let mut mvhd = vec![0; 8];
        mvhd.extend_from_slice(&u32b(1000));
        mvhd.extend_from_slice(&[0; 4]);
        mvhd.extend_from_slice(&u32b(0x0001_0000));
        mvhd.extend_from_slice(&[1, 0, 0, 0]);
        mvhd.extend_from_slice(&[0; 8]);
        mvhd.extend(matrix());
        mvhd.extend_from_slice(&[0; 24]);
        let has_audio = self.asc.is_some();
        mvhd.extend_from_slice(&u32b(if has_audio { 3 } else { 2 }));
        let mut moov = full(b"mvhd", 0, 0, &mvhd);

        let vmhd = full(b"vmhd", 0, 1, &[0; 8]);
        let vtrak = {
            let mut t = tkhd(1, w, h, false);
            t.extend(mdia(
                1000,
                b"vide",
                "Video",
                minf(vmhd, avc1(w, h, &crate::avc::avc_config(&sps, &pps))),
            ));
            bx(b"trak", &t)
        };
        moov.extend(vtrak);
        let mut mvex = full(b"trex", 0, 0, &[&u32b(1)[..], &u32b(1), &[0; 12]].concat());
        if let Some(asc) = &self.asc {
            let (rate, ch) = crate::avc::parse_aac_config(asc).unwrap_or((48000, 2));
            self.audio_rate = rate;
            let smhd = full(b"smhd", 0, 0, &[0; 4]);
            let mut t = tkhd(2, 0, 0, true);
            t.extend(mdia(
                rate,
                b"soun",
                "Sound",
                minf(smhd, mp4a(rate, ch, asc)),
            ));
            moov.extend(bx(b"trak", &t));
            mvex.extend(full(
                b"trex",
                0,
                0,
                &[&u32b(2)[..], &u32b(1), &[0; 12]].concat(),
            ));
        }
        moov.extend(bx(b"mvex", &mvex));
        out.extend(bx(b"moov", &moov));
        self.w.write_all(&out)?;
        self.started = true;
        Ok(())
    }

    fn fragment(&mut self) -> io::Result<()> {
        if self.video.samples.is_empty() && self.audio.samples.is_empty() {
            return Ok(());
        }
        self.seq += 1;
        let mut traf_specs: Vec<TrafSpec> = vec![];
        // video: duration of a picture is the gap to the next one; the last takes the previous gap.
        if !self.video.samples.is_empty() {
            let v = std::mem::take(&mut self.video.samples);
            let mut rows = vec![];
            let mut data = vec![];
            for (i, s) in v.iter().enumerate() {
                let dur = match v.get(i + 1) {
                    Some(n) => n.pts.saturating_sub(s.pts),
                    None => self.last_video_delta,
                };
                if i + 1 < v.len() {
                    self.last_video_delta = dur.max(1);
                }
                rows.push((dur.max(1), s.data.len() as u32, s.key));
                data.extend_from_slice(&s.data);
            }
            traf_specs.push((1, v[0].pts, rows, data));
        }
        if !self.audio.samples.is_empty() {
            let a = std::mem::take(&mut self.audio.samples);
            let rate = u64::from(self.audio_rate);
            let start = (u64::from(a[0].pts) * rate / 1000) as u32;
            let mut rows = vec![];
            let mut data = vec![];
            for s in &a {
                rows.push((1024, s.data.len() as u32, true));
                data.extend_from_slice(&s.data);
            }
            traf_specs.push((2, start, rows, data));
        }
        // moof size is fixed once the rows are known, so offsets can be computed in one pass.
        let build = |offsets: &[u32]| -> Vec<u8> {
            let mut moof = full(b"mfhd", 0, 0, &u32b(self.seq));
            for (i, (id, decode, rows, _)) in traf_specs.iter().enumerate() {
                let mut traf = full(b"tfhd", 0, 0x02_0000, &u32b(*id));
                let mut tf = decode.to_be_bytes().to_vec();
                tf.splice(0..0, [0u8; 4]);
                traf.extend(full(b"tfdt", 1, 0, &tf));
                let mut trun = u32b(rows.len() as u32).to_vec();
                trun.extend_from_slice(&u32b(offsets[i]));
                for (dur, size, key) in rows {
                    trun.extend_from_slice(&u32b(*dur));
                    trun.extend_from_slice(&u32b(*size));
                    // sample flags: depends-on (no for keys), non-sync marker for the rest
                    trun.extend_from_slice(&u32b(if *key { 0x0200_0000 } else { 0x0101_0000 }));
                }
                traf.extend(full(b"trun", 0, 0x0701, &trun));
                moof.extend(bx(b"traf", &traf));
            }
            bx(b"moof", &moof)
        };
        let probe = build(&vec![0; traf_specs.len()]);
        let mut offsets = vec![];
        let mut at = probe.len() as u32 + 8;
        for (_, _, _, d) in &traf_specs {
            offsets.push(at);
            at += d.len() as u32;
        }
        let moof = build(&offsets);
        debug_assert_eq!(moof.len(), probe.len());
        let mdat_len = 8 + traf_specs.iter().map(|t| t.3.len()).sum::<usize>();
        let mut out = moof;
        out.extend_from_slice(&(mdat_len as u32).to_be_bytes());
        out.extend_from_slice(b"mdat");
        for (_, _, _, d) in &traf_specs {
            out.extend_from_slice(d);
        }
        self.w.write_all(&out)?;
        self.w.flush()
    }

    /// Write out the fragment in progress (also done when the writer is dropped).
    pub fn finish(&mut self) -> io::Result<()> {
        if self.started && !self.broken {
            self.fragment()?;
        }
        Ok(())
    }
}

impl<W: Write> Drop for Mp4Writer<W> {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

impl<W: Write> Mp4Writer<W> {
    fn accept(&mut self, p: &Packet) -> io::Result<()> {
        match p {
            Packet::VideoConfig { sps, pps } => {
                self.sps_pps = Some((sps.clone(), pps.clone()));
                Ok(())
            }
            Packet::AudioConfig { asc } => {
                if !self.started {
                    self.asc = Some(asc.clone());
                }
                Ok(())
            }
            Packet::Video { pts_ms, key, avcc } => {
                // A keyframe closes the fragment before it, so each fragment starts on one.
                if *key {
                    self.fragment()?;
                } else if self.video.samples.is_empty() && self.seq == 0 {
                    return Ok(()); // nothing to hang a leading non-key picture on
                }
                self.video.samples.push(Sample {
                    pts: *pts_ms,
                    data: avcc.clone(),
                    key: *key,
                });
                Ok(())
            }
            Packet::Audio { pts_ms, aac } => {
                if self.asc.is_none() {
                    return Ok(());
                }
                self.audio.samples.push(Sample {
                    pts: *pts_ms,
                    key: true,
                    data: aac.clone(),
                });
                Ok(())
            }
        }
    }
}

impl<W: Write + Send> Recorder for Mp4Writer<W> {
    /// The header needs both configurations, so the first packets are held until the sound's
    /// arrives, or until five seconds of picture have passed without it (then the file has no sound
    /// track).
    fn write(&mut self, p: &Packet) -> io::Result<()> {
        if self.started {
            return self.accept(p);
        }
        match p {
            Packet::VideoConfig { .. } | Packet::AudioConfig { .. } => self.accept(p)?,
            Packet::Video { pts_ms, .. } | Packet::Audio { pts_ms, .. } => {
                self.held_from.get_or_insert(*pts_ms);
                self.held.push(p.clone());
            }
        }
        let waited = self.held.last().is_some_and(|l| match l {
            Packet::Video { pts_ms, .. } | Packet::Audio { pts_ms, .. } => {
                pts_ms.saturating_sub(self.held_from.unwrap_or(0)) >= 5000
            }
            _ => false,
        });
        if self.sps_pps.is_some() && !self.held.is_empty() && (self.asc.is_some() || waited) {
            self.init().inspect_err(|_| self.broken = true)?;
            for q in std::mem::take(&mut self.held) {
                self.accept(&q)?;
            }
        }
        Ok(())
    }
}
