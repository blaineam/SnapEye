//! RTP depacketisers for camera video: H.264 (RFC 6184), H.265 (RFC 7798) and JPEG (RFC 2435),
//! plus the arithmetic every receiver needs (sequence numbers with wrap, loss, jitter).

use base64::Engine;

/// One RTP packet, header parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtpPacket {
    pub marker: bool,
    pub payload_type: u8,
    pub seq: u16,
    pub timestamp: u32,
    pub ssrc: u32,
    pub payload: Vec<u8>,
}

pub fn parse_rtp(b: &[u8]) -> Option<RtpPacket> {
    if b.len() < 12 || b[0] >> 6 != 2 {
        return None;
    }
    let cc = (b[0] & 0x0f) as usize;
    let mut off = 12 + cc * 4;
    if b[0] & 0x10 != 0 {
        let ext = b.get(off + 2..off + 4)?;
        off += 4 + u16::from_be_bytes([ext[0], ext[1]]) as usize * 4;
    }
    let mut end = b.len();
    if b[0] & 0x20 != 0 {
        end = end.checked_sub(*b.last()? as usize)?;
    }
    (off <= end).then(|| RtpPacket {
        marker: b[1] & 0x80 != 0,
        payload_type: b[1] & 0x7f,
        seq: u16::from_be_bytes([b[2], b[3]]),
        timestamp: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
        ssrc: u32::from_be_bytes([b[8], b[9], b[10], b[11]]),
        payload: b[off..end].to_vec(),
    })
}

pub fn build_rtp(pt: u8, marker: bool, seq: u16, ts: u32, ssrc: u32, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![
        0x80,
        (u8::from(marker) << 7) | pt,
        (seq >> 8) as u8,
        seq as u8,
    ];
    v.extend_from_slice(&ts.to_be_bytes());
    v.extend_from_slice(&ssrc.to_be_bytes());
    v.extend_from_slice(payload);
    v
}

/// Counts what arrived: loss from sequence gaps (with wrap-around) and RFC 3550 jitter.
#[derive(Debug, Default, Clone)]
pub struct RxStats {
    pub received: u64,
    pub lost: u64,
    pub reordered: u64,
    /// Interarrival jitter in RTP clock ticks.
    pub jitter: f64,
    last_seq: Option<u16>,
    transit: Option<f64>,
}

impl RxStats {
    pub fn on_packet(&mut self, seq: u16, rtp_ts: u32, arrival_secs: f64, clock_hz: u32) {
        self.received += 1;
        if let Some(last) = self.last_seq {
            let d = seq.wrapping_sub(last);
            if d == 0 || d > 0x8000 {
                self.reordered += 1;
                return; // old or duplicate: do not move the high-water mark
            }
            self.lost += u64::from(d - 1);
        }
        self.last_seq = Some(seq);
        let transit = arrival_secs * f64::from(clock_hz) - f64::from(rtp_ts);
        if let Some(t) = self.transit {
            self.jitter += ((transit - t).abs() - self.jitter) / 16.0;
        }
        self.transit = Some(transit);
    }

    pub fn jitter_ms(&self, clock_hz: u32) -> f64 {
        self.jitter * 1000.0 / f64::from(clock_hz)
    }
}

/// A complete picture from a camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessUnit {
    /// RTP timestamp it carried.
    pub rtp_ts: u32,
    /// Annex B for H.264 and H.265; a complete JFIF file for JPEG.
    pub data: Vec<u8>,
    pub key: bool,
}

const SC: [u8; 4] = [0, 0, 0, 1];

/// H.264 (packetization modes 0 and 1: single NAL, STAP-A, FU-A) into Annex B access units.
/// SPS and PPS from the SDP are put in front of every keyframe that lacks them.
#[derive(Default)]
pub struct H264Depacketizer {
    au: Vec<u8>,
    fu: Vec<u8>,
    ts: Option<u32>,
    key: bool,
    has_ps: bool,
    pub sps_pps: Option<(Vec<u8>, Vec<u8>)>,
    dropping: bool,
}

impl H264Depacketizer {
    pub fn new(sps_pps: Option<(Vec<u8>, Vec<u8>)>) -> Self {
        Self {
            sps_pps,
            ..Default::default()
        }
    }

    fn add_nal(&mut self, nal: &[u8]) {
        if nal.is_empty() {
            return;
        }
        match nal[0] & 0x1f {
            5 => self.key = true,
            7 => {
                self.has_ps = true;
                if self.sps_pps.is_none() {
                    // Remember in-band parameter sets as they pass.
                }
            }
            8 => self.has_ps = true,
            _ => {}
        }
        self.au.extend_from_slice(&SC);
        self.au.extend_from_slice(nal);
    }

    pub fn push(&mut self, p: &RtpPacket) -> Vec<AccessUnit> {
        let mut out: Vec<AccessUnit> = vec![];
        if self.ts.is_some_and(|t| t != p.timestamp) && !self.au.is_empty() {
            // The marker bit was lost: the new timestamp ends the old picture.
            out.extend(self.take());
        }
        self.ts = Some(p.timestamp);
        let b = &p.payload;
        if b.is_empty() {
            return out;
        }
        match b[0] & 0x1f {
            1..=23 => self.add_nal(b),
            24 => {
                let mut i = 1;
                while i + 2 <= b.len() {
                    let n = u16::from_be_bytes([b[i], b[i + 1]]) as usize;
                    i += 2;
                    if let Some(nal) = b.get(i..i + n) {
                        let nal = nal.to_vec();
                        self.add_nal(&nal);
                    }
                    i += n;
                }
            }
            28 if b.len() > 2 => {
                let (start, end) = (b[1] & 0x80 != 0, b[1] & 0x40 != 0);
                if start {
                    self.fu.clear();
                    self.fu.push((b[0] & 0xe0) | (b[1] & 0x1f));
                    self.dropping = false;
                }
                if !self.dropping {
                    self.fu.extend_from_slice(&b[2..]);
                }
                if end && !self.fu.is_empty() {
                    let nal = std::mem::take(&mut self.fu);
                    self.add_nal(&nal);
                }
            }
            _ => {}
        }
        if p.marker {
            out.extend(self.take());
        }
        out
    }

    fn take(&mut self) -> Option<AccessUnit> {
        let ts = self.ts?;
        if self.au.is_empty() {
            return None;
        }
        let mut data = vec![];
        if self.key && !self.has_ps {
            if let Some((s, p)) = &self.sps_pps {
                for ps in [s, p] {
                    data.extend_from_slice(&SC);
                    data.extend_from_slice(ps);
                }
            }
        }
        data.append(&mut self.au);
        let key = self.key;
        self.key = false;
        self.has_ps = false;
        Some(AccessUnit {
            rtp_ts: ts,
            data,
            key,
        })
    }
}

/// H.265 (single NAL, AP, FU) into Annex B access units.
#[derive(Default)]
pub struct H265Depacketizer {
    au: Vec<u8>,
    fu: Vec<u8>,
    ts: Option<u32>,
    key: bool,
    has_ps: bool,
    pub params: Vec<Vec<u8>>,
}

impl H265Depacketizer {
    pub fn new(params: Vec<Vec<u8>>) -> Self {
        Self {
            params,
            ..Default::default()
        }
    }

    fn add_nal(&mut self, nal: &[u8]) {
        if nal.len() < 2 {
            return;
        }
        match (nal[0] >> 1) & 0x3f {
            16..=21 => self.key = true,
            32..=34 => self.has_ps = true,
            _ => {}
        }
        self.au.extend_from_slice(&SC);
        self.au.extend_from_slice(nal);
    }

    pub fn push(&mut self, p: &RtpPacket) -> Vec<AccessUnit> {
        let mut out: Vec<AccessUnit> = vec![];
        if self.ts.is_some_and(|t| t != p.timestamp) && !self.au.is_empty() {
            out.extend(self.take());
        }
        self.ts = Some(p.timestamp);
        let b = &p.payload;
        if b.len() < 3 {
            return out;
        }
        match (b[0] >> 1) & 0x3f {
            0..=47 => self.add_nal(b),
            48 => {
                let mut i = 2;
                while i + 2 <= b.len() {
                    let n = u16::from_be_bytes([b[i], b[i + 1]]) as usize;
                    i += 2;
                    if let Some(nal) = b.get(i..i + n) {
                        let nal = nal.to_vec();
                        self.add_nal(&nal);
                    }
                    i += n;
                }
            }
            49 if b.len() > 3 => {
                let (start, end, ty) = (b[2] & 0x80 != 0, b[2] & 0x40 != 0, b[2] & 0x3f);
                if start {
                    self.fu.clear();
                    self.fu.push((b[0] & 0x81) | (ty << 1));
                    self.fu.push(b[1]);
                }
                self.fu.extend_from_slice(&b[3..]);
                if end && !self.fu.is_empty() {
                    let nal = std::mem::take(&mut self.fu);
                    self.add_nal(&nal);
                }
            }
            _ => {}
        }
        if p.marker {
            out.extend(self.take());
        }
        out
    }

    fn take(&mut self) -> Option<AccessUnit> {
        let ts = self.ts?;
        if self.au.is_empty() {
            return None;
        }
        let mut data = vec![];
        if self.key && !self.has_ps {
            for ps in &self.params {
                data.extend_from_slice(&SC);
                data.extend_from_slice(ps);
            }
        }
        data.append(&mut self.au);
        let key = self.key;
        self.key = false;
        self.has_ps = false;
        Some(AccessUnit {
            rtp_ts: ts,
            data,
            key,
        })
    }
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
const LUM_Q: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const CHR_Q: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// The two quantisation tables (zigzag order) for an RFC 2435 quality factor 1 to 99.
pub fn jpeg_q_tables(q: u8) -> ([u8; 64], [u8; 64]) {
    let q = u32::from(q.clamp(1, 99));
    let factor = if q < 50 { 5000 / q } else { 200 - 2 * q };
    let scale = |t: &[u8; 64]| {
        let mut out = [0u8; 64];
        for (i, z) in ZIGZAG.iter().enumerate() {
            out[i] = ((u32::from(t[*z]) * factor + 50) / 100).clamp(1, 255) as u8;
        }
        out
    };
    (scale(&LUM_Q), scale(&CHR_Q))
}

/// RTP/JPEG (RFC 2435) into complete JFIF files, one per picture.
#[derive(Default)]
pub struct JpegDepacketizer {
    data: Vec<u8>,
    ts: Option<u32>,
    head: Option<(u8, u8, u8, u8, Vec<u8>, u16)>, // type, q, w/8, h/8, tables, restart interval
    broken: bool,
    /// Tables from earlier pictures, for senders that only send them with the first (Q >= 128).
    tables: Option<Vec<u8>>,
}

impl JpegDepacketizer {
    pub fn push(&mut self, p: &RtpPacket) -> Vec<AccessUnit> {
        let mut out = vec![];
        let b = &p.payload;
        if b.len() < 8 {
            return out;
        }
        if self.ts.is_some_and(|t| t != p.timestamp) {
            // A new picture started without the old one ending: the old one is incomplete.
            self.reset();
        }
        self.ts = Some(p.timestamp);
        let offset = (usize::from(b[1]) << 16) | (usize::from(b[2]) << 8) | usize::from(b[3]);
        let (ty, q, w, h) = (b[4], b[5], b[6], b[7]);
        let mut i = 8;
        let mut dri = 0u16;
        if (64..=127).contains(&ty) {
            if b.len() < i + 4 {
                return out;
            }
            dri = u16::from_be_bytes([b[i], b[i + 1]]);
            i += 4;
        }
        if offset == 0 {
            self.reset();
            self.ts = Some(p.timestamp);
            let mut tables = vec![];
            if q >= 128 {
                if b.len() < i + 4 {
                    return out;
                }
                let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
                i += 4;
                if len > 0 {
                    let Some(t) = b.get(i..i + len) else {
                        return out;
                    };
                    tables = t.to_vec();
                    self.tables = Some(tables.clone());
                    i += len;
                } else if let Some(t) = &self.tables {
                    tables = t.clone();
                }
            }
            self.head = Some((ty, q, w, h, tables, dri));
        } else if self.head.is_none() || offset != self.data.len() {
            self.broken = true; // a fragment was lost
        }
        if offset == 0 || !self.broken {
            if let Some(d) = b.get(i..) {
                self.data.extend_from_slice(d);
            }
        }
        if p.marker {
            if !self.broken {
                if let Some(jfif) = self.build() {
                    out.push(AccessUnit {
                        rtp_ts: p.timestamp,
                        data: jfif,
                        key: true,
                    });
                }
            }
            self.reset();
        }
        out
    }

    fn reset(&mut self) {
        self.data.clear();
        self.head = None;
        self.broken = false;
        self.ts = None;
    }

    fn build(&self) -> Option<Vec<u8>> {
        let (ty, q, w, h, tables, dri) = self.head.as_ref()?;
        let (lum, chr): (Vec<u8>, Vec<u8>) = if *q >= 128 {
            if tables.len() < 128 {
                return None;
            }
            (tables[..64].to_vec(), tables[64..128].to_vec())
        } else {
            let (l, c) = jpeg_q_tables(*q);
            (l.to_vec(), c.to_vec())
        };
        let (wp, hp) = (u16::from(*w) * 8, u16::from(*h) * 8);
        let mut j = vec![0xff, 0xd8];
        for (id, t) in [(0u8, &lum), (1, &chr)] {
            j.extend_from_slice(&[0xff, 0xdb, 0, 67, id]);
            j.extend_from_slice(t);
        }
        let y_sampling = if ty & 63 == 0 { 0x21 } else { 0x22 };
        j.extend_from_slice(&[0xff, 0xc0, 0, 17, 8]);
        j.extend_from_slice(&hp.to_be_bytes());
        j.extend_from_slice(&wp.to_be_bytes());
        j.extend_from_slice(&[3, 1, y_sampling, 0, 2, 0x11, 1, 3, 0x11, 1]);
        j.extend_from_slice(&[0xff, 0xc4]);
        j.extend_from_slice(&((crate::jpeg_tables::STD_DHT.len() + 2) as u16).to_be_bytes());
        j.extend_from_slice(&crate::jpeg_tables::STD_DHT);
        if *dri > 0 {
            j.extend_from_slice(&[0xff, 0xdd, 0, 4]);
            j.extend_from_slice(&dri.to_be_bytes());
        }
        j.extend_from_slice(&[0xff, 0xda, 0, 12, 3, 1, 0, 2, 0x11, 3, 0x11, 0, 63, 0]);
        j.extend_from_slice(&self.data);
        if !j.ends_with(&[0xff, 0xd9]) {
            j.extend_from_slice(&[0xff, 0xd9]);
        }
        Some(j)
    }
}

/// Width and height from a JPEG's start-of-frame marker.
pub fn jpeg_resolution(j: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 4 <= j.len() {
        if j[i] != 0xff {
            return None;
        }
        let m = j[i + 1];
        let len = usize::from(u16::from_be_bytes([j[i + 2], j[i + 3]]));
        if (0xc0..=0xc2).contains(&m) {
            let f = j.get(i + 5..i + 9)?;
            return Some((
                u32::from(u16::from_be_bytes([f[2], f[3]])),
                u32::from(u16::from_be_bytes([f[0], f[1]])),
            ));
        }
        i += 2 + len;
    }
    None
}

/// `sprop-parameter-sets=<base64 sps>,<base64 pps>` into raw NAL units.
pub fn parse_sprop(s: &str) -> Vec<Vec<u8>> {
    s.split(',')
        .filter_map(|p| {
            base64::engine::general_purpose::STANDARD
                .decode(p.trim())
                .ok()
        })
        .filter(|v| !v.is_empty())
        .collect()
}

/// Picture size from an H.265 SPS NAL unit (with its two-byte header).
pub fn h265_sps_resolution(sps: &[u8]) -> Option<(u32, u32)> {
    // Remove emulation prevention from the payload after the header.
    let mut r = vec![];
    let mut zeros = 0;
    for &b in sps.get(2..)? {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        r.push(b);
    }
    let mut br = Bits { d: &r, pos: 0 };
    br.bits(4)?; // vps id
    let max_sub_layers_minus1 = br.bits(3)?;
    br.bit()?; // temporal id nesting
               // profile_tier_level(1, max_sub_layers_minus1)
    br.skip(2 + 1 + 5 + 32 + 4 + 43 + 1)?; // general profile fields
    br.skip(8)?; // general_level_idc
    let mut sub_profile = vec![];
    let mut sub_level = vec![];
    for _ in 0..max_sub_layers_minus1 {
        sub_profile.push(br.bit()?);
        sub_level.push(br.bit()?);
    }
    if max_sub_layers_minus1 > 0 {
        for _ in max_sub_layers_minus1..8 {
            br.skip(2)?;
        }
    }
    for i in 0..max_sub_layers_minus1 as usize {
        if sub_profile[i] == 1 {
            br.skip(88)?;
        }
        if sub_level[i] == 1 {
            br.skip(8)?;
        }
    }
    br.ue()?; // sps id
    let chroma = br.ue()?;
    if chroma == 3 {
        br.bit()?;
    }
    let (w, h) = (br.ue()?, br.ue()?);
    let (mut cl, mut cr, mut ct, mut cb) = (0, 0, 0, 0);
    if br.bit()? == 1 {
        cl = br.ue()?;
        cr = br.ue()?;
        ct = br.ue()?;
        cb = br.ue()?;
    }
    let (sw, sh) = match chroma {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    Some((
        w.checked_sub(sw * (cl + cr))?,
        h.checked_sub(sh * (ct + cb))?,
    ))
}

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let b = *self.d.get(self.pos / 8)?;
        self.pos += 1;
        Some(u32::from((b >> (7 - (self.pos - 1) % 8)) & 1))
    }
    fn bits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.pos += n;
        (self.pos <= self.d.len() * 8).then_some(())
    }
    fn ue(&mut self) -> Option<u32> {
        let mut z = 0;
        while self.bit()? == 0 {
            z += 1;
            if z > 31 {
                return None;
            }
        }
        Some((1u32 << z) - 1 + self.bits(z)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pk(ts: u32, seq: u16, marker: bool, payload: &[u8]) -> RtpPacket {
        RtpPacket {
            marker,
            payload_type: 96,
            seq,
            timestamp: ts,
            ssrc: 1,
            payload: payload.to_vec(),
        }
    }

    #[test]
    fn rtp_headers_parse_and_build_round_trip() {
        let raw = build_rtp(96, true, 65535, 123456, 0xdead_beef, &[1, 2, 3]);
        let p = parse_rtp(&raw).unwrap();
        assert_eq!(
            (
                p.marker,
                p.payload_type,
                p.seq,
                p.timestamp,
                p.ssrc,
                p.payload
            ),
            (true, 96, 65535, 123456, 0xdead_beef, vec![1, 2, 3])
        );
        assert!(parse_rtp(&raw[..8]).is_none());
        let mut bad = raw.clone();
        bad[0] = 0x40; // version 1
        assert!(parse_rtp(&bad).is_none());
        // Padding and a header extension are honoured.
        let mut ext = vec![
            0xb0, 96, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0xbe, 0xde, 0, 1, 9, 9, 9, 9, 7, 7, 0, 2,
        ];
        assert_eq!(parse_rtp(&ext).unwrap().payload, vec![7, 7]);
        ext[0] = 0x90;
        assert_eq!(parse_rtp(&ext).unwrap().payload, vec![7, 7, 0, 2]);
    }

    #[test]
    fn stats_count_loss_across_the_wrap_and_ignore_duplicates() {
        let mut s = RxStats::default();
        for (i, seq) in [65534u16, 65535, 0, 2, 2, 1, 3].into_iter().enumerate() {
            s.on_packet(seq, 90_000 * i as u32 / 30, i as f64 / 30.0, 90_000);
        }
        assert_eq!(s.received, 7);
        assert_eq!(s.lost, 1, "packet 1 never arrived in order");
        assert_eq!(s.reordered, 2);
        assert!(s.jitter_ms(90_000) < 1.0, "steady arrivals have no jitter");
    }

    #[test]
    fn h264_single_nal_stap_a_and_fu_a_become_annex_b_access_units() {
        let (sps, pps) = (vec![0x67, 1, 2], vec![0x68, 3]);
        let mut d = H264Depacketizer::new(Some((sps.clone(), pps.clone())));
        // Picture 1: an IDR slice in three FU-A fragments; parameter sets come from the SDP.
        let idr: Vec<u8> = (0..30).map(|i| i as u8 | 1).collect();
        let mut nal = vec![0x65];
        nal.extend(&idr);
        let frag = |start: bool, end: bool, data: &[u8]| {
            let mut v = vec![0x7c, (u8::from(start) << 7) | (u8::from(end) << 6) | 5];
            v.extend(data);
            v
        };
        assert!(d
            .push(&pk(1000, 1, false, &frag(true, false, &idr[..10])))
            .is_empty());
        assert!(d
            .push(&pk(1000, 2, false, &frag(false, false, &idr[10..20])))
            .is_empty());
        let au = d
            .push(&pk(1000, 3, true, &frag(false, true, &idr[20..])))
            .remove(0);
        assert!(au.key);
        let nals = crate::avc::split_annexb(&au.data);
        assert_eq!(nals, vec![&sps[..], &pps[..], &nal[..]]);
        // Picture 2: STAP-A with SPS+PPS+IDR in one packet: no duplicate parameter sets are added.
        let mut stap = vec![24u8];
        for n in [&sps, &pps, &nal] {
            stap.extend_from_slice(&(n.len() as u16).to_be_bytes());
            stap.extend_from_slice(n);
        }
        let au = d.push(&pk(4000, 4, true, &stap)).remove(0);
        assert_eq!(crate::avc::split_annexb(&au.data).len(), 3);
        // Picture 3: a plain P slice, and a lost marker bit is recovered by the next timestamp.
        assert!(d.push(&pk(7000, 5, false, &[0x41, 9, 9])).is_empty());
        let mut got = d.push(&pk(10000, 6, true, &[0x41, 8, 8]));
        assert_eq!(
            got.len(),
            2,
            "the late picture and the one that exposed the lost marker"
        );
        let au = got.remove(0);
        assert_eq!((au.rtp_ts, au.key), (7000, false));
        assert_eq!(got[0].rtp_ts, 10000);
        assert_eq!(d.push(&pk(13000, 7, true, &[0x41, 7]))[0].rtp_ts, 13000);
    }

    #[test]
    fn h265_fragments_and_aggregates() {
        let (vps, sps, pps) = (vec![0x40, 1, 9], vec![0x42, 1, 9], vec![0x44, 1, 9]);
        let mut d = H265Depacketizer::new(vec![vps.clone(), sps.clone(), pps.clone()]);
        // IDR_W_RADL (type 19) in two FUs.
        let body: Vec<u8> = (0..20).map(|i| i as u8 | 1).collect();
        let hdr = [0x62u8, 0x01]; // payload header type 49
        let mut f1 = hdr.to_vec();
        f1.push(0x80 | 19);
        f1.extend(&body[..10]);
        let mut f2 = hdr.to_vec();
        f2.push(0x40 | 19);
        f2.extend(&body[10..]);
        assert!(d.push(&pk(500, 1, false, &f1)).is_empty());
        let au = d.push(&pk(500, 2, true, &f2)).remove(0);
        assert!(au.key);
        let n = crate::avc::split_annexb(&au.data);
        assert_eq!((n[0], n[1], n[2]), (&vps[..], &sps[..], &pps[..]));
        assert_eq!(n[3][0] >> 1 & 0x3f, 19);
        assert_eq!(&n[3][2..], &body[..]);
        // An AP with two non-IDR slices.
        let slice = vec![0x02u8, 0x01, 5, 5];
        let mut ap = vec![48 << 1, 1];
        for _ in 0..2 {
            ap.extend_from_slice(&(slice.len() as u16).to_be_bytes());
            ap.extend(&slice);
        }
        let au = d.push(&pk(900, 3, true, &ap)).remove(0);
        assert!(!au.key);
        assert_eq!(crate::avc::split_annexb(&au.data).len(), 2);
    }

    #[test]
    fn sprop_sets_decode() {
        assert_eq!(
            parse_sprop("Z0IAH5WoFAFuQA==,aM48gA=="),
            vec![
                vec![0x67, 0x42, 0x00, 0x1f, 0x95, 0xa8, 0x14, 0x01, 0x6e, 0x40],
                vec![0x68, 0xce, 0x3c, 0x80]
            ]
        );
    }
}
