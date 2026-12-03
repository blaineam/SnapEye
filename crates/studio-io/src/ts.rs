//! MPEG transport stream muxing (H.264 + AAC) for SRT. One PAT and PMT, video on PID 0x100 with
//! the PCR, audio on PID 0x101, 90 kHz presentation times, continuity counters, and the tables
//! repeated at every keyframe. [`demux`] reads the same format back so tests can check what a
//! receiver would see.

use crate::avc;

pub const PID_PMT: u16 = 0x1000;
pub const PID_VIDEO: u16 = 0x100;
pub const PID_AUDIO: u16 = 0x101;
const PACKET: usize = 188;

fn crc32_mpeg(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

pub struct TsMuxer {
    cc: std::collections::HashMap<u16, u8>,
    sps: Vec<u8>,
    pps: Vec<u8>,
    adts: [u8; 3],
}

impl TsMuxer {
    /// `asc` is the 2-byte AAC AudioSpecificConfig.
    pub fn new(sps: &[u8], pps: &[u8], asc: &[u8]) -> Option<Self> {
        let (rate, ch) = avc::parse_aac_config(asc)?;
        const RATES: [u32; 13] = [
            96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
        ];
        let idx = RATES.iter().position(|&r| r == rate)? as u8;
        // ADTS profile (object type - 1 = 1 for LC), rate index, channel config.
        let adts = [(1 << 6) | (idx << 2) | (ch >> 2), (ch & 3) << 6, 0];
        Some(Self {
            cc: Default::default(),
            sps: sps.to_vec(),
            pps: pps.to_vec(),
            adts,
        })
    }

    fn next_cc(&mut self, pid: u16) -> u8 {
        let c = self.cc.entry(pid).or_insert(15);
        *c = (*c + 1) & 0x0f;
        *c
    }

    fn section_packet(&mut self, pid: u16, section: &[u8]) -> Vec<u8> {
        let mut p = vec![
            0x47,
            0x40 | (pid >> 8) as u8,
            pid as u8,
            0x10 | self.next_cc(pid),
            0,
        ];
        p.extend_from_slice(section);
        p.resize(PACKET, 0xff);
        p
    }

    /// PAT and PMT, two packets.
    pub fn psi(&mut self) -> Vec<u8> {
        let mut pat = vec![
            0x00,
            0xb0,
            13,
            0x00,
            0x01,
            0xc1,
            0,
            0,
            0x00,
            0x01,
            0xe0 | (PID_PMT >> 8) as u8,
            PID_PMT as u8,
        ];
        let crc = crc32_mpeg(&pat);
        pat.extend_from_slice(&crc.to_be_bytes());
        let mut pmt = vec![
            0x02,
            0xb0,
            0,
            0x00,
            0x01,
            0xc1,
            0,
            0,
            0xe0 | (PID_VIDEO >> 8) as u8,
            PID_VIDEO as u8,
            0xf0,
            0,
            0x1b,
            0xe0 | (PID_VIDEO >> 8) as u8,
            PID_VIDEO as u8,
            0xf0,
            0,
            0x0f,
            0xe0 | (PID_AUDIO >> 8) as u8,
            PID_AUDIO as u8,
            0xf0,
            0,
        ];
        pmt[2] = (pmt.len() - 3 + 4) as u8;
        let crc = crc32_mpeg(&pmt);
        pmt.extend_from_slice(&crc.to_be_bytes());
        let mut out = self.section_packet(0, &pat);
        out.extend(self.section_packet(PID_PMT, &pmt));
        out
    }

    fn pes(
        &mut self,
        pid: u16,
        stream_id: u8,
        pts_ms: u32,
        payload: &[u8],
        pcr: bool,
        unbounded: bool,
    ) -> Vec<u8> {
        let pts = u64::from(pts_ms) * 90;
        let ts5 = |marker: u8, v: u64| {
            [
                (marker << 4) | (((v >> 30) & 7) as u8) << 1 | 1,
                (v >> 22) as u8,
                (((v >> 15) & 0x7f) as u8) << 1 | 1,
                (v >> 7) as u8,
                ((v & 0x7f) as u8) << 1 | 1,
            ]
        };
        let video = pid == PID_VIDEO;
        let hdr_len = if video { 10 } else { 5 };
        let mut pes = vec![0, 0, 1, stream_id];
        let len = if unbounded {
            0
        } else {
            3 + hdr_len + payload.len()
        };
        pes.extend_from_slice(&(len as u16).to_be_bytes());
        pes.extend_from_slice(&[0x80, if video { 0xc0 } else { 0x80 }, hdr_len as u8]);
        pes.extend_from_slice(&ts5(if video { 3 } else { 2 }, pts));
        if video {
            pes.extend_from_slice(&ts5(1, pts)); // DTS equals PTS: no B-frames
        }
        pes.extend_from_slice(payload);

        let mut out = Vec::new();
        let mut off = 0;
        let mut first = true;
        while off < pes.len() {
            let cc = self.next_cc(pid);
            let mut head = vec![
                0x47,
                (if first { 0x40 } else { 0 }) | (pid >> 8) as u8,
                pid as u8,
            ];
            let mut af: Vec<u8> = vec![];
            if first && pcr {
                // Adaptation field with random access and a PCR a little behind the PTS.
                let pcr_base = pts.saturating_sub(90 * 100);
                af = vec![0x50];
                af.extend_from_slice(&[
                    (pcr_base >> 25) as u8,
                    (pcr_base >> 17) as u8,
                    (pcr_base >> 9) as u8,
                    (pcr_base >> 1) as u8,
                    (((pcr_base & 1) as u8) << 7) | 0x7e,
                    0,
                ]);
            }
            let room = PACKET - 4 - if af.is_empty() { 0 } else { 1 + af.len() };
            let take = room.min(pes.len() - off);
            if take < room {
                // Last packet: pad with adaptation-field stuffing.
                let stuff = room - take;
                if af.is_empty() {
                    if stuff == 1 {
                        af = vec![];
                        head.push(0x30 | cc);
                        out.extend_from_slice(&head);
                        out.push(0);
                    } else {
                        head.push(0x30 | cc);
                        out.extend_from_slice(&head);
                        out.push((stuff - 1) as u8);
                        out.push(0);
                        out.extend(std::iter::repeat_n(0xff, stuff - 2));
                    }
                } else {
                    af.extend(std::iter::repeat_n(0xff, stuff));
                    head.push(0x30 | cc);
                    out.extend_from_slice(&head);
                    out.push(af.len() as u8);
                    out.extend_from_slice(&af);
                }
            } else if af.is_empty() {
                head.push(0x10 | cc);
                out.extend_from_slice(&head);
            } else {
                head.push(0x30 | cc);
                out.extend_from_slice(&head);
                out.push(af.len() as u8);
                out.extend_from_slice(&af);
            }
            out.extend_from_slice(&pes[off..off + take]);
            off += take;
            first = false;
        }
        out
    }

    /// One video access unit (AVCC) as TS packets; keyframes are preceded by PAT, PMT and
    /// carry SPS and PPS in the stream, as receivers expect.
    pub fn write_video(&mut self, pts_ms: u32, key: bool, avcc: &[u8]) -> Vec<u8> {
        let mut es = vec![0, 0, 0, 1, 0x09, 0xf0]; // access unit delimiter
        if key {
            for ps in [&self.sps, &self.pps] {
                es.extend_from_slice(&[0, 0, 0, 1]);
                es.extend_from_slice(ps);
            }
        }
        let mut pos = 0;
        while pos + 4 <= avcc.len() {
            let n = u32::from_be_bytes(avcc[pos..pos + 4].try_into().unwrap()) as usize;
            let Some(nal) = avcc.get(pos + 4..pos + 4 + n) else {
                break;
            };
            es.extend_from_slice(&[0, 0, 0, 1]);
            es.extend_from_slice(nal);
            pos += 4 + n;
        }
        let mut out = if key { self.psi() } else { vec![] };
        out.extend(self.pes(PID_VIDEO, 0xe0, pts_ms, &es, key, true));
        out
    }

    /// One raw AAC frame as ADTS in TS packets.
    pub fn write_audio(&mut self, pts_ms: u32, aac: &[u8]) -> Vec<u8> {
        let len = aac.len() + 7;
        let mut es = vec![
            0xff,
            0xf1,
            self.adts[0],
            self.adts[1] | ((len >> 11) & 3) as u8,
            (len >> 3) as u8,
            (((len & 7) as u8) << 5) | 0x1f,
            0xfc,
        ];
        es.extend_from_slice(aac);
        self.pes(PID_AUDIO, 0xc0, pts_ms, &es, false, false)
    }
}

/// What a receiver recovers from a transport stream.
#[derive(Debug, Default)]
pub struct Demuxed {
    pub has_pat: bool,
    pub has_pmt: bool,
    /// (pts in 90 kHz ticks, Annex B access unit)
    pub video: Vec<(u64, Vec<u8>)>,
    /// (pts in 90 kHz ticks, ADTS frame)
    pub audio: Vec<(u64, Vec<u8>)>,
    pub continuity_errors: usize,
    pub sync_errors: usize,
}

pub fn demux(data: &[u8]) -> Demuxed {
    let mut d = Demuxed::default();
    let mut last_cc: std::collections::HashMap<u16, u8> = Default::default();
    let mut cur: std::collections::HashMap<u16, (u64, Vec<u8>)> = Default::default();
    let flush = |d: &mut Demuxed, pid: u16, v: (u64, Vec<u8>)| match pid {
        PID_VIDEO => d.video.push(v),
        PID_AUDIO => d.audio.push(v),
        _ => {}
    };
    for p in data.chunks(PACKET) {
        if p.len() < PACKET || p[0] != 0x47 {
            d.sync_errors += 1;
            continue;
        }
        let pid = (u16::from(p[1] & 0x1f) << 8) | u16::from(p[2]);
        let pusi = p[1] & 0x40 != 0;
        let afc = (p[3] >> 4) & 3;
        let cc = p[3] & 0x0f;
        if afc & 1 == 1 {
            if let Some(prev) = last_cc.insert(pid, cc) {
                if cc != (prev + 1) & 0x0f && !(pid == 0 || pid == PID_PMT) {
                    d.continuity_errors += 1;
                }
            }
        }
        let mut off = 4;
        if afc & 2 != 0 {
            off += 1 + p[4] as usize;
        }
        if afc & 1 == 0 || off >= PACKET {
            continue;
        }
        let body = &p[off..];
        match pid {
            0 => d.has_pat = pusi,
            PID_PMT => d.has_pmt = pusi,
            PID_VIDEO | PID_AUDIO => {
                if pusi {
                    if let Some(v) = cur.remove(&pid) {
                        flush(&mut d, pid, v);
                    }
                    if body.len() > 14 && body[..3] == [0, 0, 1] {
                        let hl = body[8] as usize;
                        let t = &body[9..14];
                        let pts = (u64::from(t[0] >> 1) & 7) << 30
                            | u64::from(t[1]) << 22
                            | u64::from(t[2] >> 1) << 15
                            | u64::from(t[3]) << 7
                            | u64::from(t[4] >> 1);
                        cur.insert(pid, (pts, body[9 + hl..].to_vec()));
                    }
                } else if let Some((_, v)) = cur.get_mut(&pid) {
                    v.extend_from_slice(body);
                }
            }
            _ => {}
        }
    }
    for (pid, v) in cur {
        flush(&mut d, pid, v);
    }
    d.video.sort_by_key(|v| v.0);
    d.audio.sort_by_key(|v| v.0);
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPS: [u8; 25] = [
        0x67, 0x42, 0xc0, 0x1f, 0xd9, 0x00, 0x50, 0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00,
        0x10, 0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83, 0x24, 0x80,
    ];
    const PPS: [u8; 5] = [0x68, 0xcb, 0x83, 0xcb, 0x20];

    #[test]
    fn crc_matches_the_mpeg_check_value() {
        assert_eq!(crc32_mpeg(b"123456789"), 0x0376_e6e7);
    }

    #[test]
    fn packets_are_188_bytes_with_counters_and_round_trip() {
        let mut m = TsMuxer::new(&SPS, &PPS, &[0x11, 0x90]).unwrap();
        let mut ts = vec![];
        for i in 0..30u32 {
            let key = i == 0 || i == 15;
            let mut au = vec![0, 0, 0, 5, if key { 0x65 } else { 0x41 }];
            au.extend(std::iter::repeat_n(i as u8, 700)); // several packets
            au[3] = 0;
            let n = au.len() - 4;
            au[..4].copy_from_slice(&(n as u32).to_be_bytes());
            ts.extend(m.write_video(i * 1000 / 30, key, &au));
            if i % 2 == 0 {
                ts.extend(m.write_audio(i * 1000 / 30, &[0x21, i as u8, 3, 4]));
            }
        }
        assert_eq!(ts.len() % 188, 0);
        let d = demux(&ts);
        assert!(d.has_pat && d.has_pmt);
        assert_eq!((d.sync_errors, d.continuity_errors), (0, 0));
        assert_eq!(d.video.len(), 30);
        assert_eq!(d.audio.len(), 15);
        assert_eq!(d.video[1].0, 90 * 33);
        // Keyframes carry SPS and PPS in the stream.
        let nals = avc::split_annexb(&d.video[0].1);
        assert_eq!(nals[0], [0x09, 0xf0]);
        assert_eq!(nals[1], SPS);
        assert_eq!(nals[2], PPS);
        assert_eq!(avc::sps_resolution(nals[1]), Some((1280, 720)));
        assert_eq!(
            avc::split_annexb(&d.video[1].1).len(),
            2,
            "a P frame is the delimiter and one slice"
        );
        // ADTS header: sync, AAC-LC 48 kHz stereo, frame length.
        let a = &d.audio[0].1;
        assert_eq!(&a[..2], [0xff, 0xf1]);
        assert_eq!(a[2], (1 << 6) | (3 << 2));
        assert_eq!(a[3] >> 6, 2);
        assert_eq!(
            (((a[3] & 3) as usize) << 11) | ((a[4] as usize) << 3) | (a[5] as usize >> 5),
            a.len()
        );
    }
}
