//! Objective measurements.

use studio_clean::fft::Fft;
use studio_clean::loudness::KWeight;

pub fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    ((x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>()) / x.len() as f64).sqrt() as f32
}

pub fn db(x: f32) -> f32 {
    if x <= 1e-9 {
        -180.0
    } else {
        20.0 * x.log10()
    }
}

pub fn rms_db(x: &[f32]) -> f32 {
    db(rms(x))
}

pub fn peak_db(x: &[f32]) -> f32 {
    db(x.iter().fold(0.0f32, |m, v| m.max(v.abs())))
}

pub fn all_finite(x: &[f32]) -> bool {
    x.iter().all(|v| v.is_finite())
}

pub fn has_denormals(x: &[f32]) -> bool {
    x.iter().any(|v| *v != 0.0 && v.abs() < f32::MIN_POSITIVE)
}

/// SNR in dB of `signal` against a clean `reference`, where `signal` is the reference (plus
/// noise) delayed by `lag` samples. The best scalar gain is removed first so a level change is not
/// counted as noise.
pub fn snr_db(reference: &[f32], signal: &[f32], lag: usize) -> f32 {
    let n = reference.len().min(signal.len().saturating_sub(lag));
    let (mut rr, mut sr, mut ss) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..n {
        let r = reference[i] as f64;
        let s = signal[i + lag] as f64;
        rr += r * r;
        sr += r * s;
        ss += s * s;
    }
    let a = sr / rr.max(1e-30);
    let noise = (ss - 2.0 * a * sr + a * a * rr).max(1e-30);
    (10.0 * (a * a * rr / noise).log10()) as f32
}

/// K-weighted integrated loudness (BS.1770 gating) of one or two channels.
pub fn lufs_integrated(chans: &[&[f32]], rate: f32) -> f32 {
    let len = chans[0].len();
    let mut filt: Vec<Vec<f32>> = vec![];
    for c in chans {
        let mut k = KWeight::new(rate);
        filt.push(c.iter().map(|&x| k.tick(x)).collect());
    }
    let block = (rate * 0.4) as usize;
    let step = (rate * 0.1) as usize;
    if len < block {
        return -140.0;
    }
    let mut powers = vec![];
    let mut i = 0;
    while i + block <= len {
        let mut p = 0.0f64;
        for f in &filt {
            p += f[i..i + block]
                .iter()
                .map(|v| (*v as f64).powi(2))
                .sum::<f64>()
                / block as f64;
        }
        powers.push(p);
        i += step;
    }
    let l = |p: f64| -0.691 + 10.0 * p.log10();
    let abs: Vec<f64> = powers.iter().copied().filter(|&p| l(p) > -70.0).collect();
    if abs.is_empty() {
        return -140.0;
    }
    let rel = l(abs.iter().sum::<f64>() / abs.len() as f64) - 10.0;
    let kept: Vec<f64> = abs.iter().copied().filter(|&p| l(p) > rel).collect();
    if kept.is_empty() {
        return -140.0;
    }
    l(kept.iter().sum::<f64>() / kept.len() as f64) as f32
}

/// True peak in dBTP by 8x oversampling with a 64-tap-per-side Kaiser-windowed sinc.
pub fn true_peak_db(x: &[f32]) -> f32 {
    const OS: usize = 8;
    const HALF: isize = 32;
    let kaiser = |t: f64| -> f64 {
        // I0 series approximation, beta 9
        let beta = 9.0;
        let arg = beta * (1.0 - t * t).max(0.0).sqrt();
        let (mut sum, mut term) = (1.0, 1.0);
        for k in 1..30 {
            term *= (arg / 2.0 / k as f64).powi(2);
            sum += term;
        }
        let (mut s0, mut t0) = (1.0, 1.0);
        for k in 1..30 {
            t0 *= (beta / 2.0 / k as f64).powi(2);
            s0 += t0;
        }
        sum / s0
    };
    let mut filt = [[0f64; (2 * HALF) as usize]; OS];
    for (p, taps) in filt.iter_mut().enumerate().skip(1) {
        let frac = p as f64 / OS as f64;
        for (j, tap) in taps.iter_mut().enumerate() {
            let k = j as isize - HALF + 1; // sample offset
            let d = frac - k as f64;
            let s = if d.abs() < 1e-12 {
                1.0
            } else {
                (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d)
            };
            *tap = s * kaiser(d / HALF as f64);
        }
    }
    let mut peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs())) as f64;
    // interpolate only where the whole filter fits inside the signal (truncation at the ends
    // rings and would over-read); the end samples still count as sample peaks
    for i in (HALF as usize)..x.len().saturating_sub(HALF as usize) {
        for taps in filt.iter().skip(1) {
            let mut s = 0.0;
            for (j, &t) in taps.iter().enumerate() {
                let idx = i as isize + j as isize - HALF + 1;
                if idx >= 0 && (idx as usize) < x.len() {
                    s += t * x[idx as usize] as f64;
                }
            }
            peak = peak.max(s.abs());
        }
    }
    db(peak as f32)
}

/// Level (dB, amplitude) of the strongest line near `f` in a Hann-windowed spectrum of `x`.
pub fn line_db(x: &[f32], rate: f32, f: f32) -> f32 {
    let n = x.len().next_power_of_two() / if x.len().is_power_of_two() { 1 } else { 2 };
    let n = n.max(1024);
    let fft = Fft::new(n);
    let start = x.len().saturating_sub(n);
    let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
    let mut sw = 0.0;
    for i in 0..n {
        let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos();
        re[i] = x.get(start + i).copied().unwrap_or(0.0) * w;
        sw += w;
    }
    fft.forward(&mut re, &mut im);
    let k0 = (f * n as f32 / rate).round() as isize;
    let mut best = 0.0f32;
    for k in (k0 - 2).max(1)..=(k0 + 2).min(n as isize / 2 - 1) {
        let k = k as usize;
        best = best.max(((re[k] * re[k] + im[k] * im[k]).sqrt()) * 2.0 / sw);
    }
    db(best)
}

/// Energy (dB, mean-square) of `x` in the band `lo..hi` Hz (Welch, 4096 Hann, 50% overlap).
pub fn band_energy_db(x: &[f32], rate: f32, lo: f32, hi: f32) -> f32 {
    let n = 4096;
    if x.len() < n {
        return -180.0;
    }
    let fft = Fft::new(n);
    let mut acc = 0.0f64;
    let mut frames = 0;
    let mut i = 0;
    let (kl, kh) = (
        (lo * n as f32 / rate) as usize,
        (hi * n as f32 / rate) as usize,
    );
    while i + n <= x.len() {
        let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
        for j in 0..n {
            let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * j as f32 / n as f32).cos();
            re[j] = x[i + j] * w;
        }
        fft.forward(&mut re, &mut im);
        for k in kl..kh.min(n / 2) {
            acc += (re[k] * re[k] + im[k] * im[k]) as f64;
        }
        frames += 1;
        i += n / 2;
    }
    (10.0
        * (acc / frames.max(1) as f64 / (n as f64 * n as f64))
            .max(1e-30)
            .log10()) as f32
}

/// Long-term spectrum as 1/3-octave band energies (dB), centres from 100 Hz to 8 kHz.
pub fn third_octave(x: &[f32], rate: f32) -> Vec<(f32, f32)> {
    (-10..=9)
        .map(|i| {
            let fc = 1000.0 * 2f32.powf(i as f32 / 3.0);
            (
                fc,
                band_energy_db(
                    x,
                    rate,
                    fc * 2f32.powf(-1.0 / 6.0),
                    fc * 2f32.powf(1.0 / 6.0),
                ),
            )
        })
        .collect()
}

/// RMS distance (dB) between band levels and a target curve, after removing the mean offset,
/// over 150 Hz to 5 kHz.
pub fn balance_distance_db(levels: &[(f32, f32)], target: impl Fn(f32) -> f32) -> f32 {
    let sel: Vec<(f32, f32)> = levels
        .iter()
        .copied()
        .filter(|(f, _)| (150.0..=5000.0).contains(f))
        .collect();
    let diffs: Vec<f32> = sel.iter().map(|(f, l)| l - target(*f)).collect();
    let mean = diffs.iter().sum::<f32>() / diffs.len() as f32;
    (diffs.iter().map(|d| (d - mean).powi(2)).sum::<f32>() / diffs.len() as f32).sqrt()
}

/// A short-time objective intelligibility measure in the spirit of STOI (Taal et al.): 1/3-octave
/// band envelopes in 30-frame windows, normalised, clipped and correlated between the clean
/// reference and the test signal, averaged. 1 is identical envelopes, lower is worse. Simplified:
/// not resampled to 10 kHz and no silent-frame removal, so use it to compare before and after on
/// the same material, not as an absolute score.
pub fn stoi_like(reference: &[f32], test: &[f32], rate: f32) -> f32 {
    let n = ((rate * 0.0256) as usize).next_power_of_two();
    let hop = n / 2;
    let fft = Fft::new(n);
    let bands: Vec<(usize, usize)> = (0..15)
        .map(|i| {
            let fc = 150.0 * 2f32.powf(i as f32 / 3.0);
            let lo = (fc * 2f32.powf(-1.0 / 6.0) * n as f32 / rate) as usize;
            let hi = ((fc * 2f32.powf(1.0 / 6.0) * n as f32 / rate) as usize).max(lo + 1);
            (lo, hi)
        })
        .filter(|(_, hi)| *hi < n / 2)
        .collect();
    let env = |x: &[f32]| -> Vec<Vec<f32>> {
        let mut out = vec![vec![]; bands.len()];
        let mut i = 0;
        while i + n <= x.len() {
            let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
            for j in 0..n {
                let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * j as f32 / n as f32).cos();
                re[j] = x[i + j] * w;
            }
            fft.forward(&mut re, &mut im);
            for (b, &(lo, hi)) in bands.iter().enumerate() {
                let e: f32 = (lo..hi).map(|k| re[k] * re[k] + im[k] * im[k]).sum();
                out[b].push(e.sqrt());
            }
            i += hop;
        }
        out
    };
    let (er, et) = (env(reference), env(test));
    let frames = er[0].len().min(et[0].len());
    let seg = 30;
    if frames < seg {
        return 0.0;
    }
    let (mut total, mut cnt) = (0.0f64, 0u32);
    // ignore near-silent segments of the reference
    let maxe = er
        .iter()
        .flat_map(|b| b.iter())
        .fold(0.0f32, |m, v| m.max(*v));
    let mut m = 0;
    while m + seg <= frames {
        for b in 0..bands.len() {
            let x = &er[b][m..m + seg];
            let y = &et[b][m..m + seg];
            if x.iter().sum::<f32>() / (seg as f32) < maxe * 1e-3 {
                continue;
            }
            let nx = x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>().sqrt();
            let ny = y.iter().map(|v| (*v as f64).powi(2)).sum::<f64>().sqrt();
            let yn: Vec<f64> = y.iter().map(|v| nx / ny.max(1e-12) * *v as f64).collect();
            // clip: y' = min(y * nx/ny, x * (1 + 10^(15/20)))
            let yc: Vec<f64> = yn
                .iter()
                .zip(x)
                .map(|(a, b)| a.min(*b as f64 * (1.0 + 10f64.powf(15.0 / 20.0))))
                .collect();
            let mx = x.iter().map(|v| *v as f64).sum::<f64>() / seg as f64;
            let my = yc.iter().sum::<f64>() / seg as f64;
            let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
            for i in 0..seg {
                let (a, b) = (x[i] as f64 - mx, yc[i] - my);
                sxy += a * b;
                sxx += a * a;
                syy += b * b;
            }
            total += sxy / (sxx.sqrt() * syy.sqrt()).max(1e-12);
            cnt += 1;
        }
        m += seg;
    }
    if cnt == 0 {
        0.0
    } else {
        (total / cnt as f64) as f32
    }
}

/// Word error rate: Levenshtein distance over words, divided by the reference length.
pub fn word_error_rate(reference: &str, hypothesis: &str) -> f32 {
    let r: Vec<&str> = reference.split_whitespace().collect();
    let h: Vec<&str> = hypothesis.split_whitespace().collect();
    if r.is_empty() {
        return if h.is_empty() { 0.0 } else { 1.0 };
    }
    let mut prev: Vec<usize> = (0..=h.len()).collect();
    for (i, rw) in r.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, hw) in h.iter().enumerate() {
            let sub = prev[j] + usize::from(rw != hw);
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[h.len()] as f32 / r.len() as f32
}

/// Largest and mean absolute rate of change (dB per second) and standard deviation (dB) of a gain
/// trace sampled every `step_s` seconds.
pub fn gain_motion(trace_db: &[f32], step_s: f32) -> (f32, f32, f32) {
    if trace_db.len() < 2 {
        return (0.0, 0.0, 0.0);
    }
    let rates: Vec<f32> = trace_db
        .windows(2)
        .map(|w| (w[1] - w[0]).abs() / step_s)
        .collect();
    let max = rates.iter().fold(0.0f32, |m, v| m.max(*v));
    let mean = rates.iter().sum::<f32>() / rates.len() as f32;
    let m = trace_db.iter().sum::<f32>() / trace_db.len() as f32;
    let sd = (trace_db.iter().map(|v| (v - m).powi(2)).sum::<f32>() / trace_db.len() as f32).sqrt();
    (max, mean, sd)
}
