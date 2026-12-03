//! H.264 and AAC bits the RTMP/FLV layer needs: Annex B to AVCC, the decoder configuration
//! record, a minimal SPS reader (so tests and the UI can state the resolution of what is sent),
//! and the AAC AudioSpecificConfig.

/// Split an Annex B byte stream (start codes 00 00 01 / 00 00 00 01) into NAL units.
pub fn split_annexb(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new(); // (index of first payload byte, index of start code)
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            let sc = if i > 0 && data[i - 1] == 0 { i - 1 } else { i };
            starts.push((i + 3, sc));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (n, &(s, _)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(data.len(), |&(_, sc)| sc);
        if end > s {
            out.push(&data[s..end]);
        }
    }
    out
}

/// Annex B access unit to AVCC (4-byte length prefixes), dropping SPS/PPS/AUD (they live in the
/// sequence header). Returns the data and whether it contains an IDR (key) frame.
pub fn annexb_to_avcc(data: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut key = false;
    for nal in split_annexb(data) {
        match nal[0] & 0x1f {
            7..=9 => continue,
            5 => key = true,
            _ => {}
        }
        out.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        out.extend_from_slice(nal);
    }
    (out, key)
}

/// Find the first SPS and PPS in an Annex B stream.
pub fn find_sps_pps(data: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let nals = split_annexb(data);
    let sps = nals.iter().find(|n| n[0] & 0x1f == 7)?;
    let pps = nals.iter().find(|n| n[0] & 0x1f == 8)?;
    Some((sps.to_vec(), pps.to_vec()))
}

/// The AVCDecoderConfigurationRecord for one SPS and one PPS (ISO 14496-15).
pub fn avc_config(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut v = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    v.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    v.extend_from_slice(sps);
    v.push(1);
    v.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    v.extend_from_slice(pps);
    v
}

/// Pull the SPS and PPS back out of an AVCDecoderConfigurationRecord.
pub fn parse_avc_config(rec: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    if rec.len() < 8 || rec[0] != 1 {
        return None;
    }
    let sps_len = u16::from_be_bytes([rec[6], rec[7]]) as usize;
    let sps = rec.get(8..8 + sps_len)?.to_vec();
    let p = 8 + sps_len;
    let pps_len = u16::from_be_bytes([*rec.get(p + 1)?, *rec.get(p + 2)?]) as usize;
    let pps = rec.get(p + 3..p + 3 + pps_len)?.to_vec();
    Some((sps, pps))
}

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let b = *self.d.get(self.pos / 8)?;
        let v = (b >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(v as u32)
    }
    fn bits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.bits(zeros)?)
    }
    fn se(&mut self) -> Option<i32> {
        let k = self.ue()?;
        Some(if k % 2 == 1 {
            k.div_ceil(2) as i32
        } else {
            -((k / 2) as i32)
        })
    }
}

/// Remove emulation-prevention bytes (00 00 03 -> 00 00).
fn unescape(d: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.len());
    let mut zeros = 0;
    for &b in d {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

/// Picture size from an SPS NAL unit (with its header byte), cropping applied.
pub fn sps_resolution(sps: &[u8]) -> Option<(u32, u32)> {
    let rbsp = unescape(sps.get(1..)?);
    let mut b = Bits { d: &rbsp, pos: 0 };
    let profile = b.bits(8)?;
    b.bits(16)?; // constraint flags and level
    b.ue()?; // sps id
    let mut chroma = 1;
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile) {
        chroma = b.ue()?;
        if chroma == 3 {
            b.bit()?;
        }
        b.ue()?;
        b.ue()?;
        b.bit()?;
        if b.bit()? == 1 {
            for i in 0..(if chroma != 3 { 8 } else { 12 }) {
                if b.bit()? == 1 {
                    let size = if i < 6 { 16 } else { 64 };
                    let (mut last, mut next) = (8i32, 8i32);
                    for _ in 0..size {
                        if next != 0 {
                            next = (last + b.se()? + 256) % 256;
                        }
                        last = if next == 0 { last } else { next };
                    }
                }
            }
        }
    }
    b.ue()?; // log2_max_frame_num_minus4
    match b.ue()? {
        0 => {
            b.ue()?;
        }
        1 => {
            b.bit()?;
            b.se()?;
            b.se()?;
            for _ in 0..b.ue()? {
                b.se()?;
            }
        }
        _ => {}
    }
    b.ue()?; // max_num_ref_frames
    b.bit()?; // gaps
    let w_mbs = b.ue()? + 1;
    let h_map = b.ue()? + 1;
    let frame_mbs_only = b.bit()?;
    if frame_mbs_only == 0 {
        b.bit()?;
    }
    b.bit()?; // direct_8x8
    let (mut cl, mut cr, mut ct, mut cb) = (0, 0, 0, 0);
    if b.bit()? == 1 {
        cl = b.ue()?;
        cr = b.ue()?;
        ct = b.ue()?;
        cb = b.ue()?;
    }
    let (sub_w, sub_h) = match chroma {
        0 => (1, 1),
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    let crop_unit_y = sub_h * (2 - frame_mbs_only);
    let w = w_mbs * 16 - sub_w * (cl + cr);
    let h = (2 - frame_mbs_only) * h_map * 16 - crop_unit_y * (ct + cb);
    Some((w, h))
}

/// AAC-LC AudioSpecificConfig for a sample rate and channel count.
pub fn aac_config(sample_rate: u32, channels: u8) -> Option<[u8; 2]> {
    const RATES: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let idx = RATES.iter().position(|&r| r == sample_rate)? as u16;
    if channels == 0 || channels > 7 {
        return None;
    }
    let v: u16 = (2 << 11) | (idx << 7) | ((channels as u16) << 3);
    Some(v.to_be_bytes())
}

/// (sample rate, channels) from an AudioSpecificConfig.
pub fn parse_aac_config(asc: &[u8]) -> Option<(u32, u8)> {
    const RATES: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let v = u16::from_be_bytes([*asc.first()?, *asc.get(1)?]);
    let (obj, idx, ch) = (v >> 11, (v >> 7) & 0xf, (v >> 3) & 0xf);
    (obj == 2).then_some(())?;
    Some((*RATES.get(idx as usize)?, ch as u8))
}

#[cfg(test)]
pub(crate) mod fixtures {
    /// A real 1280x720 Baseline SPS and PPS, as x264 writes them (taken from ffmpeg's output).
    pub const SPS_720P: [u8; 25] = [
        0x67, 0x42, 0xc0, 0x1f, 0xd9, 0x00, 0x50, 0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00,
        0x10, 0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83, 0x24, 0x80,
    ];
    pub const PPS: [u8; 5] = [0x68, 0xcb, 0x83, 0xcb, 0x20];
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    #[test]
    fn splits_both_start_code_lengths() {
        let mut d = vec![0, 0, 0, 1];
        d.extend_from_slice(&SPS_720P);
        d.extend_from_slice(&[0, 0, 1]);
        d.extend_from_slice(&PPS);
        d.extend_from_slice(&[0, 0, 0, 1, 0x65, 1, 2, 3]);
        let n = split_annexb(&d);
        assert_eq!(n.len(), 3);
        assert_eq!(n[0], SPS_720P);
        assert_eq!(n[1], PPS);
        assert_eq!(n[2], [0x65, 1, 2, 3]);
        let (sps, pps) = find_sps_pps(&d).unwrap();
        assert_eq!((sps.as_slice(), pps.as_slice()), (&SPS_720P[..], &PPS[..]));
    }

    #[test]
    fn avcc_drops_parameter_sets_and_flags_keyframes() {
        let mut d = vec![0, 0, 0, 1];
        d.extend_from_slice(&SPS_720P);
        d.extend_from_slice(&[0, 0, 0, 1, 0x65, 9, 9]);
        let (avcc, key) = annexb_to_avcc(&d);
        assert!(key);
        assert_eq!(avcc, [0, 0, 0, 3, 0x65, 9, 9]);
        let (_, key) = annexb_to_avcc(&[0, 0, 1, 0x41, 1]);
        assert!(!key);
    }

    #[test]
    fn config_record_round_trips() {
        let rec = avc_config(&SPS_720P, &PPS);
        assert_eq!(&rec[..4], [1, 0x42, 0xc0, 0x1f]);
        let (s, p) = parse_avc_config(&rec).unwrap();
        assert_eq!((s.as_slice(), p.as_slice()), (&SPS_720P[..], &PPS[..]));
        assert!(parse_avc_config(&rec[..5]).is_none());
    }

    #[test]
    fn reads_resolution_from_an_sps() {
        assert_eq!(sps_resolution(&SPS_720P), Some((1280, 720)));
    }

    #[test]
    fn aac_config_matches_the_spec_for_48k_stereo() {
        // AAC-LC, 48 kHz (index 3), 2 channels = 0x11 0x90.
        assert_eq!(aac_config(48000, 2), Some([0x11, 0x90]));
        assert_eq!(parse_aac_config(&[0x11, 0x90]), Some((48000, 2)));
        assert_eq!(aac_config(12345, 2), None);
    }
}
