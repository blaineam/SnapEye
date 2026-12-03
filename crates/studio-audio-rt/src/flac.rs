//! A streaming FLAC encoder for long recordings: mono, 24-bit, fixed-block, written frame by
//! frame as samples arrive, so a take of any length never sits in memory whole. Lossless against
//! the 24-bit quantised input (float 32 input is rounded to 24 bits; a recording of a studio
//! microphone gains nothing from the extra bits). Fixed polynomial predictors of order 0 to 4,
//! Rice-coded residuals with partitions, constant frames for silence, verbatim as the fallback.
//! The header is rewritten as data arrives so the file is playable if the show crashes.

use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

const BLOCK: usize = 4096;
const MAX: i32 = 8_388_607;

pub struct FlacWriter<W: Write + Seek> {
    out: W,
    rate: u32,
    pending: Vec<i32>,
    frame_no: u64,
    total: u64,
    min_frame: u32,
    max_frame: u32,
}

impl FlacWriter<File> {
    pub fn create(path: &Path, rate: u32) -> io::Result<Self> {
        FlacWriter::new(File::create(path)?, rate)
    }
}

impl<W: Write + Seek> FlacWriter<W> {
    pub fn new(out: W, rate: u32) -> io::Result<Self> {
        let mut w = FlacWriter {
            out,
            rate,
            pending: Vec::with_capacity(BLOCK),
            frame_no: 0,
            total: 0,
            min_frame: u32::MAX,
            max_frame: 0,
        };
        w.out.write_all(b"fLaC")?;
        w.stream_info()?;
        Ok(w)
    }

    fn stream_info(&mut self) -> io::Result<()> {
        let pos = self.out.stream_position()?;
        let mut b = BitWriter::default();
        b.put(1, 1); // last metadata block
        b.put(0, 7); // STREAMINFO
        b.put(34, 24);
        b.put(BLOCK as u64, 16);
        b.put(BLOCK as u64, 16);
        let (min, max) = if self.max_frame == 0 {
            (0, 0)
        } else {
            (self.min_frame, self.max_frame)
        };
        b.put(min as u64, 24);
        b.put(max as u64, 24);
        b.put(self.rate as u64, 20);
        b.put(0, 3); // channels - 1
        b.put(23, 5); // bits per sample - 1
        b.put(self.total, 36);
        for _ in 0..16 {
            b.put(0, 8); // no MD5 (all zero means not computed)
        }
        self.out.seek(SeekFrom::Start(4))?;
        self.out.write_all(&b.bytes)?;
        self.out.seek(SeekFrom::Start(pos.max(42)))?;
        Ok(())
    }

    pub fn frames(&self) -> u64 {
        self.total + self.pending.len() as u64
    }

    pub fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        for s in samples {
            self.pending
                .push((s.clamp(-1.0, 1.0) * MAX as f32).round() as i32);
            if self.pending.len() == BLOCK {
                self.emit()?;
            }
        }
        Ok(())
    }

    fn emit(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let block = std::mem::take(&mut self.pending);
        let frame = encode_frame(&block, self.frame_no, self.rate);
        self.out.write_all(&frame)?;
        self.min_frame = self.min_frame.min(frame.len() as u32);
        self.max_frame = self.max_frame.max(frame.len() as u32);
        self.frame_no += 1;
        self.total += block.len() as u64;
        self.pending = Vec::with_capacity(BLOCK);
        Ok(())
    }

    /// Make the file complete up to the last whole block.
    pub fn flush_header(&mut self) -> io::Result<()> {
        self.stream_info()?;
        self.out.flush()
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.emit()?;
        self.stream_info()?;
        self.out.flush()?;
        Ok(self.out)
    }
}

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn put(&mut self, v: u64, bits: u32) {
        for i in (0..bits).rev() {
            self.acc = (self.acc << 1) | ((v >> i) & 1);
            self.n += 1;
            if self.n == 8 {
                self.bytes.push(self.acc as u8);
                self.acc = 0;
                self.n = 0;
            }
        }
    }
    fn put_signed(&mut self, v: i64, bits: u32) {
        self.put((v as u64) & ((1u64 << bits) - 1), bits);
    }
    fn align(&mut self) {
        while self.n != 0 {
            self.put(0, 1);
        }
    }
}

fn crc8(data: &[u8]) -> u8 {
    let mut c = 0u8;
    for &b in data {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
        }
    }
    c
}

fn crc16(data: &[u8]) -> u16 {
    let mut c = 0u16;
    for &b in data {
        c ^= (b as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x8005
            } else {
                c << 1
            };
        }
    }
    c
}

fn utf8_number(n: u64, out: &mut Vec<u8>) {
    if n < 0x80 {
        out.push(n as u8);
        return;
    }
    let (mut len, mut lim) = (2usize, 0x800u64);
    while n >= lim && len < 7 {
        len += 1;
        lim <<= 5;
    }
    let lead = !(0xFFu16 >> len) as u8;
    out.push(lead | (n >> (6 * (len - 1))) as u8);
    for i in (0..len - 1).rev() {
        out.push(0x80 | ((n >> (6 * i)) & 0x3F) as u8);
    }
}

fn residual(x: &[i32], order: usize) -> Vec<i64> {
    let g = |i: usize| x[i] as i64;
    (order..x.len())
        .map(|i| match order {
            0 => g(i),
            1 => g(i) - g(i - 1),
            2 => g(i) - 2 * g(i - 1) + g(i - 2),
            3 => g(i) - 3 * g(i - 1) + 3 * g(i - 2) - g(i - 3),
            _ => g(i) - 4 * g(i - 1) + 6 * g(i - 2) - 4 * g(i - 3) + g(i - 4),
        })
        .collect()
}

fn zigzag(r: i64) -> u64 {
    ((r << 1) ^ (r >> 63)) as u64
}

/// Cost in bits of Rice-coding `u` with parameter `k`.
fn rice_cost(u: &[u64], k: u32) -> u64 {
    u.iter().map(|v| (v >> k) + 1 + k as u64).sum()
}

fn best_k(u: &[u64]) -> (u32, u64) {
    let mean = u.iter().sum::<u64>() / u.len().max(1) as u64;
    let guess = 63 - (mean.max(1)).leading_zeros();
    let mut best = (0u32, u64::MAX);
    for k in guess.saturating_sub(1)..=(guess + 1).min(30) {
        let c = rice_cost(u, k);
        if c < best.1 {
            best = (k, c);
        }
    }
    best
}

/// Partition the residual; returns (partition order, total bits).
fn best_partition(res: &[i64], order: usize, n: usize) -> (u32, u64) {
    let u: Vec<u64> = res.iter().map(|&r| zigzag(r)).collect();
    let mut best = (0u32, u64::MAX);
    for po in 0..=4u32 {
        let parts = 1usize << po;
        if !n.is_multiple_of(parts) || n / parts <= order {
            continue;
        }
        let mut bits = 0u64;
        let mut at = 0usize;
        for p in 0..parts {
            let len = n / parts - if p == 0 { order } else { 0 };
            bits += 5 + best_k(&u[at..at + len]).1;
            at += len;
        }
        if bits < best.1 {
            best = (po, bits);
        }
    }
    best
}

fn encode_frame(x: &[i32], frame_no: u64, rate: u32) -> Vec<u8> {
    let n = x.len();
    let _ = rate; // the rate is in STREAMINFO (code 0)
    let mut head = vec![0xFF, 0xF8];
    let bs_code: u8 = if n == BLOCK { 0b1100 } else { 0b0111 };
    head.push(bs_code << 4); // sample rate code 0
    head.push(0b0000_1100); // channel assignment 0 (mono), 24 bits (110), reserved 0
    utf8_number(frame_no, &mut head);
    if n != BLOCK {
        head.extend_from_slice(&((n - 1) as u16).to_be_bytes());
    }
    head.push(crc8(&head));

    let mut b = BitWriter::default();
    if x.iter().all(|&v| v == x[0]) {
        b.put(0, 1);
        b.put(0b000000, 6);
        b.put(0, 1);
        b.put_signed(x[0] as i64, 24);
    } else {
        // choose the predictor order with the fewest bits
        let mut best: Option<(usize, u32, u64)> = None;
        for order in 0..=4usize.min(n.saturating_sub(1)) {
            let res = residual(x, order);
            let (po, bits) = best_partition(&res, order, n);
            if bits == u64::MAX {
                continue;
            }
            let total = bits + 24 * order as u64;
            if best.is_none_or(|(_, _, t)| total < t) {
                best = Some((order, po, total));
            }
        }
        match best {
            Some((order, po, total)) if total < 24 * n as u64 => {
                b.put(0, 1);
                b.put(0b001000 | order as u64, 6);
                b.put(0, 1);
                for &v in &x[..order] {
                    b.put_signed(v as i64, 24);
                }
                let res = residual(x, order);
                let u: Vec<u64> = res.iter().map(|&r| zigzag(r)).collect();
                b.put(1, 2); // Rice with 5-bit parameters
                b.put(po as u64, 4);
                let parts = 1usize << po;
                let mut at = 0usize;
                for p in 0..parts {
                    let len = n / parts - if p == 0 { order } else { 0 };
                    let (k, _) = best_k(&u[at..at + len]);
                    b.put(k as u64, 5);
                    for &v in &u[at..at + len] {
                        for _ in 0..(v >> k) {
                            b.put(0, 1);
                        }
                        b.put(1, 1);
                        if k > 0 {
                            b.put(v & ((1u64 << k) - 1), k);
                        }
                    }
                    at += len;
                }
            }
            _ => {
                b.put(0, 1);
                b.put(0b000001, 6);
                b.put(0, 1);
                for &v in x {
                    b.put_signed(v as i64, 24);
                }
            }
        }
    }
    b.align();
    let mut frame = head;
    frame.extend_from_slice(&b.bytes);
    let c = crc16(&frame);
    frame.extend_from_slice(&c.to_be_bytes());
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn quantise(x: &[f32]) -> Vec<i32> {
        x.iter()
            .map(|s| (s.clamp(-1.0, 1.0) * MAX as f32).round() as i32)
            .collect()
    }

    fn roundtrip(x: &[f32], chunk: usize) -> (Vec<i32>, usize) {
        let mut w = FlacWriter::new(Cursor::new(vec![]), 48_000).unwrap();
        for c in x.chunks(chunk) {
            w.write(c).unwrap();
        }
        let bytes = w.finish().unwrap().into_inner();
        let len = bytes.len();
        let mut r = claxon::FlacReader::new(Cursor::new(bytes)).unwrap();
        assert_eq!(r.streaminfo().sample_rate, 48_000);
        assert_eq!(r.streaminfo().bits_per_sample, 24);
        assert_eq!(r.streaminfo().channels, 1);
        assert_eq!(
            r.streaminfo().samples,
            if x.is_empty() {
                None
            } else {
                Some(x.len() as u64)
            }
        );
        (r.samples().map(|s| s.unwrap()).collect(), len)
    }

    #[test]
    fn music_like_sound_is_bit_exact_and_smaller_than_half_the_wav() {
        let x: Vec<f32> = (0..50_000)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                0.4 * (t * 440.0 * std::f32::consts::TAU).sin()
                    + 0.2 * (t * 1_234.5 * std::f32::consts::TAU).sin()
            })
            .collect();
        let (got, len) = roundtrip(&x, 777);
        assert_eq!(got, quantise(&x));
        assert!(
            len < x.len() * 2, // under half the 32-bit WAV
            "{len} bytes for {} samples",
            x.len()
        );
    }

    #[test]
    fn noise_silence_clipping_and_odd_lengths_are_exact() {
        let mut s = 12345u32;
        let noise: Vec<f32> = (0..9_001)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (s >> 8) as f32 / (1u32 << 23) as f32 - 1.0
            })
            .collect();
        let mut x = noise.clone();
        x.extend(vec![0.0; 5_000]); // silence: constant frames
        x.extend([1.5, -1.5, 1.0, -1.0, 0.0, 2.0, -3.0].repeat(300)); // beyond full scale clips
        let (got, _) = roundtrip(&x, 4_096);
        assert_eq!(got, quantise(&x));
        for n in [0usize, 1, 2, 4_095, 4_096, 4_097, 8_193] {
            let y: Vec<f32> = (0..n).map(|i| (i as f32 * 0.37).sin() * 0.9).collect();
            let (got, _) = roundtrip(&y, 1_000);
            assert_eq!(got, quantise(&y), "length {n}");
        }
    }

    #[test]
    fn a_file_cut_off_mid_take_still_plays_up_to_the_last_header_update() {
        let x: Vec<f32> = (0..20_000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let mut w = FlacWriter::new(Cursor::new(vec![]), 48_000).unwrap();
        w.write(&x).unwrap();
        w.flush_header().unwrap();
        // no finish(): the show crashed; the 4 whole blocks are on disk
        let bytes = w.out.get_ref().clone();
        let mut r = claxon::FlacReader::new(Cursor::new(bytes)).unwrap();
        assert_eq!(r.streaminfo().samples, Some(4 * 4096));
        let got: Vec<i32> = r.samples().map(|s| s.unwrap()).collect();
        assert_eq!(got, quantise(&x)[..4 * 4096]);
    }
}
