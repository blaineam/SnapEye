//! Getting audio into the shape the recogniser wants: mono, 16 kHz, 16-bit.

/// Resample mono float audio to 16 kHz (linear interpolation, with a moving-average low-pass
/// first when reducing the rate, which is plenty for speech recognition) and convert to `i16`.
pub fn to_16k_i16(samples: &[f32], rate: u32) -> Vec<i16> {
    let conv = |x: f32| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    if rate == 16_000 {
        return samples.iter().map(|&x| conv(x)).collect();
    }
    let ratio = rate as f64 / 16_000.0;
    let taps = ratio.round().max(1.0) as usize;
    let n_out = (samples.len() as f64 / ratio).floor() as usize;
    (0..n_out)
        .map(|i| {
            let pos = i as f64 * ratio;
            if ratio > 1.0 {
                let c = pos as usize;
                let lo = c.saturating_sub(taps / 2);
                let hi = (lo + taps).min(samples.len());
                let sum: f32 = samples[lo..hi].iter().sum();
                conv(sum / (hi - lo).max(1) as f32)
            } else {
                let i0 = pos as usize;
                let f = (pos - i0 as f64) as f32;
                let a = samples[i0];
                let b = *samples.get(i0 + 1).unwrap_or(&a);
                conv(a + (b - a) * f)
            }
        })
        .collect()
}

/// Mix interleaved multi-channel audio down to mono.
pub fn mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks_exact(channels)
        .map(|f| f.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// Read a PCM WAV (8/16/24/32-bit integer or 32-bit float, any channel count) as mono floats.
pub fn read_wav(bytes: &[u8]) -> Result<(u32, Vec<f32>), String> {
    let bad = |m: &str| m.to_string();
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad("not a WAV file"));
    }
    let (mut fmt, mut data) = (None, None);
    let mut p = 12;
    while p + 8 <= bytes.len() {
        let id = &bytes[p..p + 4];
        let len =
            u32::from_le_bytes([bytes[p + 4], bytes[p + 5], bytes[p + 6], bytes[p + 7]]) as usize;
        let body = &bytes[p + 8..(p + 8 + len).min(bytes.len())];
        if id == b"fmt " {
            fmt = Some(body);
        } else if id == b"data" {
            data = Some(body);
        }
        p += 8 + len + (len & 1);
    }
    let (fmt, data) = (
        fmt.ok_or(bad("no fmt chunk"))?,
        data.ok_or(bad("no data chunk"))?,
    );
    if fmt.len() < 16 {
        return Err(bad("short fmt chunk"));
    }
    let tag = u16::from_le_bytes([fmt[0], fmt[1]]);
    let ch = u16::from_le_bytes([fmt[2], fmt[3]]) as usize;
    let rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
    let bits = u16::from_le_bytes([fmt[14], fmt[15]]);
    // 0xFFFE is WAVE_FORMAT_EXTENSIBLE; the sub-format is in the same place for our cases.
    let float = tag == 3 || (tag == 0xFFFE && fmt.len() >= 26 && fmt[24] == 3);
    let samples: Vec<f32> = match (float, bits) {
        (true, 32) => data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect(),
        (false, 8) => data.iter().map(|&b| (b as f32 - 128.0) / 128.0).collect(),
        (false, 16) => data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
            .collect(),
        (false, 24) => data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0)
            .collect(),
        (false, 32) => data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| i32::from_le_bytes(*c) as f32 / 2_147_483_648.0)
            .collect(),
        _ => return Err(format!("unsupported WAV format (tag {tag}, {bits} bits)")),
    };
    Ok((rate, mono(&samples, ch.max(1))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav16(rate: u32, ch: u16, s: &[i16]) -> Vec<u8> {
        let mut v = b"RIFF".to_vec();
        v.extend((36 + s.len() as u32 * 2).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(ch.to_le_bytes());
        v.extend(rate.to_le_bytes());
        v.extend((rate * ch as u32 * 2).to_le_bytes());
        v.extend((ch * 2).to_le_bytes());
        v.extend(16u16.to_le_bytes());
        v.extend(b"data");
        v.extend((s.len() as u32 * 2).to_le_bytes());
        for x in s {
            v.extend(x.to_le_bytes());
        }
        v
    }

    #[test]
    fn sixteen_k_passes_straight_through() {
        assert_eq!(to_16k_i16(&[0.0, 0.5, -1.0], 16_000), [0, 16384, -32767]);
    }

    #[test]
    fn downsampling_keeps_the_tone_and_the_length() {
        let n = 48_000;
        let tone: Vec<f32> = (0..n)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin() * 0.5)
            .collect();
        let out = to_16k_i16(&tone, 48_000);
        assert_eq!(out.len(), 16_000);
        let peak = out.iter().map(|x| x.unsigned_abs()).max().unwrap();
        assert!((13_000..17_000).contains(&peak), "{peak}");
    }

    #[test]
    fn upsampling_interpolates() {
        let out = to_16k_i16(&vec![0.5; 800], 8_000);
        assert_eq!(out.len(), 1600);
        assert!(out.iter().all(|&x| (x - 16384).abs() < 2));
    }

    #[test]
    fn stereo_is_mixed_down() {
        assert_eq!(mono(&[1.0, 0.0, 0.5, 0.5], 2), [0.5, 0.5]);
    }

    #[test]
    fn wav_files_read_back_as_mono_floats() {
        let (rate, s) = read_wav(&wav16(22_050, 2, &[16384, -16384, 8192, 8192])).unwrap();
        assert_eq!(rate, 22_050);
        assert_eq!(s, [0.0, 0.25]);
        assert!(read_wav(b"nope").is_err());
    }
}
