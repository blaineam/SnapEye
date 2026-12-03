//! Objective quality tests for each processor: they fail if the DSP breaks.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop)]
mod common;
use common::*;
use studio_clean::spectral::target_db;
use studio_clean::*;
use studio_clean_metrics::*;

fn only(f: impl FnOnce(&mut Settings)) -> Settings {
    let mut s = Settings::default();
    f(&mut s);
    s
}

fn noisy_speech(
    seconds: f32,
    snr_db: f32,
    pink: bool,
    seed: u64,
) -> (Vec<f32>, Vec<f32>, Vec<Segment>) {
    let (clean, segs) = speech_like(RATE, seconds, seed);
    let noise = if pink {
        pink_noise(clean.len(), -40.0, seed + 100)
    } else {
        white_noise(clean.len(), -40.0, seed + 100)
    };
    let noisy = mix_at_snr(&clean, &noise, snr_db);
    (clean, noisy, segs)
}

#[test]
fn noise_reduction_improves_snr_and_keeps_intelligibility() {
    for (pink, snr, min_gain) in [
        (false, 10.0f32, 6.0f32),
        (true, 5.0, 3.0),
        (false, 0.0, 6.0),
    ] {
        let (clean, noisy, _) = noisy_speech(30.0, snr, pink, 42);
        let (y, lat) = run(only(|s| s.noise = Feature::on(0.5)), Role::Feed, &noisy);
        // judge after the first 3 s (the floor has to be heard once)
        let from = 3 * 48000;
        let before = snr_db(&clean[from..], &noisy[from..], 0);
        let after = snr_db(&clean[from..], &y[from..], lat);
        let stoi_before = stoi_like(&clean[from..], &noisy[from..], RATE);
        let stoi_after = stoi_like(&clean[from..], &y[from + lat..], RATE);
        println!("pink={pink} snr_in={snr}: SNR {before:.1} -> {after:.1} dB; STOI-like {stoi_before:.3} -> {stoi_after:.3}");
        assert!(
            after - before >= min_gain,
            "SNR gain {} dB under {min_gain}",
            after - before
        );
        assert!(
            stoi_after >= stoi_before - 0.02,
            "intelligibility proxy fell from {stoi_before} to {stoi_after}"
        );
        assert!(all_finite(&y));
    }
}

#[test]
fn noise_reduction_leaves_clean_speech_alone() {
    let (clean, _) = speech_like(RATE, 20.0, 8);
    let quiet = white_noise(clean.len(), -90.0, 5);
    let x: Vec<f32> = clean.iter().zip(&quiet).map(|(a, b)| a + b).collect();
    let (y, lat) = run(only(|s| s.noise = Feature::on(0.5)), Role::Feed, &x);
    let after = stoi_like(&clean, &y[lat..], RATE);
    let d = rms_db(&y[lat + 48000..]) - rms_db(&x[48000..]);
    println!("clean: STOI-like {after:.3}, level change {d:.2} dB");
    assert!(after > 0.9, "{after}");
    assert!(d.abs() < 1.5, "level changed {d} dB");
}

#[test]
fn hum_lines_drop_and_speech_is_left_alone() {
    for f0 in [50.0f32, 60.0] {
        // the lines themselves, on a quiet hiss (speech has energy around 100-300 Hz of its own)
        let hiss = white_noise(48000 * 14, -75.0, 2);
        let h = hum(RATE, hiss.len(), f0, 6, -42.0);
        let x: Vec<f32> = hiss.iter().zip(&h).map(|(a, b)| a + b).collect();
        let (y, _) = run(only(|s| s.hum = Feature::on(1.0)), Role::Feed, &x);
        for k in 1..=5 {
            let f = f0 * k as f32;
            let before = line_db(&x[x.len() - 3 * 48000..], RATE, f);
            let after = line_db(&y[y.len() - 3 * 48000..], RATE, f);
            println!("{f} Hz: {before:.1} -> {after:.1} dBFS");
            assert!(
                before - after >= 20.0,
                "{f} Hz only dropped {} dB",
                before - after
            );
        }
        // with speech on top: the hum goes and the speech survives
        let (clean, _) = speech_like(RATE, 14.0, 3);
        let hs = hum(RATE, clean.len(), f0, 6, -42.0);
        let xs: Vec<f32> = clean.iter().zip(&hs).map(|(a, b)| a + b).collect();
        let (ys, lat) = run(only(|s| s.hum = Feature::on(1.0)), Role::Feed, &xs);
        let snr_before = snr_db(&clean[6 * 48000..], &xs[6 * 48000..], 0);
        let snr_after = snr_db(&clean[6 * 48000..], &ys[6 * 48000..], lat);
        println!("{f0} Hz with speech: SNR {snr_before:.1} -> {snr_after:.1} dB");
        assert!(
            snr_after - snr_before >= 3.0,
            "hum under speech only improved {} dB",
            snr_after - snr_before
        );
        let after = stoi_like(&clean[6 * 48000..], &ys[6 * 48000 + lat..], RATE);
        assert!(after > 0.9, "speech damaged: {after}");
    }
}

#[test]
fn hum_removal_does_nothing_when_there_is_no_hum() {
    let (x, _) = speech_like(RATE, 20.0, 4);
    let (y, lat) = run(only(|s| s.hum = Feature::on(1.0)), Role::Feed, &x);
    let n = y.len() - lat;
    let err = x[..n]
        .iter()
        .zip(&y[lat..])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(err < 1e-3, "hum remover altered hum-free speech by {err}");
}

#[test]
fn hum_is_detected_as_the_right_mains_frequency() {
    let x = hum(RATE, 48000 * 6, 60.0, 4, -40.0);
    let mut c = Cleanup::new(RATE, 1, Role::Feed, only(|s| s.hum = Feature::on(1.0)));
    let mut y = x.clone();
    c.process(&mut y);
    assert_eq!(c.status().hum_hz, Some(60.0));
    let mut c = Cleanup::new(RATE, 1, Role::Feed, only(|s| s.hum = Feature::on(1.0)));
    let mut y = hum(RATE, 48000 * 6, 50.0, 4, -40.0);
    c.process(&mut y);
    assert_eq!(c.status().hum_hz, Some(50.0));
}

fn segment_band_db(
    x: &[f32],
    segs: &[Segment],
    kind: Kind,
    lo: f32,
    hi: f32,
    shift: usize,
    skip_before: usize,
) -> f32 {
    // concatenates the matching segments (shifted by `shift`) and measures the band
    let mut cat = vec![];
    for s in segs
        .iter()
        .filter(|s| s.kind == kind && s.start > skip_before)
    {
        // the first 40 ms of a segment still carry the previous sound's release
        // (and for a pause, the first 30 ms are the word still dying away and the last 8 ms are
        // the next one arriving: judge its quiet middle)
        let (trim, tail) = match kind {
            Kind::Voiced => ((0.04 * RATE) as usize, 0),
            Kind::Pause => ((0.03 * RATE) as usize, (0.008 * RATE) as usize),
            Kind::Sibilant => (0, 0),
        };
        if s.end - s.start < trim + tail + (0.01 * RATE) as usize {
            continue;
        }
        let (a, b) = (s.start + trim + shift, (s.end - tail + shift).min(x.len()));
        if b > a {
            cat.extend_from_slice(&x[a..b]);
        }
    }
    band_energy_db(&cat, RATE, lo, hi)
}

#[test]
fn de_ess_reduces_sibilance_only_during_sibilants() {
    let (x, segs) = speech_like(RATE, 40.0, 17);
    let (y, lat) = run(only(|s| s.deess = Feature::on(0.7)), Role::Feed, &x);
    let skip = 6 * 48000;
    let sib_before = segment_band_db(&x, &segs, Kind::Sibilant, 5000.0, 9000.0, 0, skip);
    let sib_after = segment_band_db(&y, &segs, Kind::Sibilant, 5000.0, 9000.0, lat, skip);
    let voc_hi_before = segment_band_db(&x, &segs, Kind::Voiced, 5000.0, 9000.0, 0, skip);
    let voc_hi_after = segment_band_db(&y, &segs, Kind::Voiced, 5000.0, 9000.0, lat, skip);
    let voc_lo_before = segment_band_db(&x, &segs, Kind::Voiced, 200.0, 3000.0, 0, skip);
    let voc_lo_after = segment_band_db(&y, &segs, Kind::Voiced, 200.0, 3000.0, lat, skip);
    println!("sibilants {sib_before:.1} -> {sib_after:.1}; voiced HF {voc_hi_before:.1} -> {voc_hi_after:.1}; voiced body {voc_lo_before:.1} -> {voc_lo_after:.1}");
    assert!(
        sib_before - sib_after >= 3.0,
        "sibilants only {} dB lower",
        sib_before - sib_after
    );
    assert!(
        (voc_lo_before - voc_lo_after).abs() < 0.3,
        "voice body moved"
    );
    assert!(
        (voc_hi_before - voc_hi_after).abs() < 1.0,
        "voiced high band moved {} dB",
        voc_hi_before - voc_hi_after
    );
}

#[test]
fn gate_removes_noise_between_words_but_never_chops_word_starts() {
    let (clean, segs) = speech_like(RATE, 40.0, 23);
    let noise = pink_noise(clean.len(), -52.0, 6);
    let x: Vec<f32> = clean.iter().zip(&noise).map(|(a, b)| a + b).collect();
    let (y, lat) = run(only(|s| s.gate = Feature::on(0.6)), Role::Feed, &x);
    let skip = 8 * 48000;
    let pause_before = segment_band_db(&x, &segs, Kind::Pause, 100.0, 12000.0, 0, skip);
    let pause_after = segment_band_db(&y, &segs, Kind::Pause, 100.0, 12000.0, lat, skip);
    println!("pauses {pause_before:.1} -> {pause_after:.1}");
    assert!(
        pause_before - pause_after >= 6.0,
        "pauses only {} dB quieter",
        pause_before - pause_after
    );
    // onset preservation: the first 8 ms of every voiced segment
    let w = (0.008 * RATE) as usize;
    let mut worst = 0.0f32;
    let mut count = 0;
    for s in segs
        .iter()
        .filter(|s| s.kind == Kind::Voiced && s.start > skip && s.end + lat + w < y.len())
    {
        // the segment is shaped with a 15 ms ramp; compare 8-24 ms in, so there is signal to hold
        let a = s.start + w;
        let b = a + 2 * w;
        let before = rms_db(&x[a..b]);
        let after = rms_db(&y[a + lat..b + lat]);
        worst = worst.max((before - after).abs());
        count += 1;
    }
    println!("{count} word starts, worst level change {worst:.2} dB");
    assert!(count > 20);
    assert!(worst < 1.5, "a word start was cut by {worst} dB");
}

#[test]
fn compressor_never_pumps_on_steady_input() {
    for x in [
        white_noise(48000 * 40, -24.0, 1),
        pink_noise(48000 * 40, -22.0, 2),
        sine(RATE, 48000 * 40, 440.0, -20.0),
    ] {
        let mut c = Cleanup::new(RATE, 1, Role::Feed, only(|s| s.level = Feature::on(1.0)));
        let mut trace = vec![];
        let mut y = x.clone();
        for chunk in y.chunks_mut(480) {
            c.process(chunk);
            trace.push(c.status().compressor_reduction_db);
        }
        let settled = &trace[1500..];
        let (max_rate, _, sd) = gain_motion(settled, 0.01);
        println!(
            "steady: gain sd {sd:.3} dB, max rate {max_rate:.2} dB/s, ratio {}",
            c.status().compressor_ratio
        );
        assert!(sd < 0.25, "gain varies {sd} dB on steady input");
        assert!(max_rate < 6.0, "gain moves {max_rate} dB/s on steady input");
    }
}

#[test]
fn compressor_and_leveller_tame_a_dynamic_feed_with_bounded_motion() {
    let (mut x, _) = speech_like(RATE, 60.0, 31);
    // slow level swings of 20 dB, as a speaker moving about a microphone would produce
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f32 / RATE;
        *v *= 10f32.powf(10.0 * (0.4 * t).sin() / 20.0);
    }
    let mut c = Cleanup::new(RATE, 1, Role::Feed, only(|s| s.level = Feature::on(0.7)));
    let mut y = x.clone();
    let mut trace = vec![];
    for chunk in y.chunks_mut(480) {
        c.process(chunk);
        let st = c.status();
        trace.push(st.level_gain_db - st.compressor_reduction_db);
    }
    let lat = c.latency_samples() as usize;
    let spread = |v: &[f32]| {
        let mut l: Vec<f32> = v.chunks(4800).map(rms_db).filter(|d| *d > -60.0).collect();
        l.sort_by(|a, b| a.partial_cmp(b).unwrap());
        l[l.len() * 9 / 10] - l[l.len() / 10]
    };
    let (sin, sout) = (spread(&x[48000 * 6..]), spread(&y[48000 * 6 + lat..]));
    let (max_rate, _, _) = gain_motion(&trace[600..], 0.01);
    println!("level spread {sin:.1} -> {sout:.1} dB, max gain rate {max_rate:.1} dB/s");
    assert!(sout < sin - 4.0, "spread only {sin} -> {sout}");
    assert!(max_rate < 75.0, "gain moved at {max_rate} dB/s");
}

fn bass_heavy(x: &[f32], extra: f32) -> Vec<f32> {
    use studio_clean::dsp::{Biquad, BiquadCoefs};
    let mut lp = Biquad::new(BiquadCoefs::lowpass(
        RATE,
        350.0,
        std::f32::consts::FRAC_1_SQRT_2,
    ));
    x.iter().map(|v| v + extra * lp.tick(*v)).collect()
}

#[test]
fn tone_balance_moves_the_spectrum_toward_the_target_curve() {
    let (clean, _) = speech_like(RATE, 90.0, 55);
    let x = bass_heavy(&clean, 2.5);
    let mut s = Settings::default();
    s.tone = Feature::on(0.8);
    s.kind = SourceKind::Voice;
    let (y, lat) = run(s, Role::Feed, &x);
    let target = |f: f32| target_db(SourceKind::Voice, f);
    let tail_in = &x[60 * 48000..];
    let tail_out = &y[60 * 48000 + lat..];
    let d_in = balance_distance_db(&third_octave(tail_in, RATE), target);
    let d_out = balance_distance_db(&third_octave(tail_out, RATE), target);
    let d_clean = balance_distance_db(&third_octave(&clean[60 * 48000..], RATE), target);
    println!("distance to target: clean {d_clean:.2}, bass-heavy {d_in:.2} -> {d_out:.2} dB");
    assert!(d_out < d_in * 0.8, "balance only moved {d_in} -> {d_out}");
    let st = {
        let mut c = Cleanup::new(RATE, 1, Role::Feed, Settings::default());
        c.process(&mut [0.0; 10]);
        c.status()
    };
    let _ = st;
}

#[test]
fn tone_balance_changes_are_slow_and_bounded() {
    // The correction may not exceed its limit and may not move faster than a few dB per second.
    let (clean, _) = speech_like(RATE, 40.0, 56);
    let x = bass_heavy(&clean, 4.0);
    let mut c = Cleanup::new(
        RATE,
        1,
        Role::Feed,
        only(|s| {
            s.tone = Feature::on(1.0);
            s.kind = SourceKind::Voice;
        }),
    );
    let mut y = x.clone();
    let mut cuts = vec![];
    for chunk in y.chunks_mut(4800) {
        c.process(chunk);
        cuts.push(c.status().tone_max_cut_db);
    }
    let deepest = cuts.iter().fold(0.0f32, |m, v| m.min(*v));
    let (max_rate, _, _) = gain_motion(&cuts, 0.1);
    println!("deepest cut {deepest:.2} dB, max rate {max_rate:.2} dB/s");
    assert!(deepest >= -9.5, "cut {deepest} dB beyond the bound");
    assert!(max_rate < 8.0, "tone balance moved {max_rate} dB/s");
}

#[test]
fn feedback_guard_stops_a_growing_howl_without_touching_speech() {
    let (clean, _) = speech_like(RATE, 20.0, 71);
    let n = clean.len();
    // a howl at 2.5 kHz growing from -60 to -12 dBFS over 8 s, then holding
    let mut howl = vec![0.0f32; n];
    for (i, v) in howl.iter_mut().enumerate() {
        let t = i as f32 / RATE;
        let db = (-60.0 + 6.0 * (t - 2.0)).clamp(-60.0, -12.0);
        *v = 10f32.powf(db / 20.0)
            * (2.0 * std::f64::consts::PI * 2500.0 * (i % 48000) as f64 / 48000.0).sin() as f32;
    }
    let x: Vec<f32> = clean.iter().zip(&howl).map(|(a, b)| a + b).collect();
    let mut s = Settings::default();
    s.feedback = Feature::on(0.8);
    let (y, lat) = run(s, Role::Feed, &x);
    let end = n - 3 * 48000;
    let before = line_db(&x[end..], RATE, 2500.0);
    let after = line_db(&y[end + lat..], RATE, 2500.0);
    println!("howl at the end: {before:.1} -> {after:.1} dBFS");
    assert!(
        before - after >= 12.0,
        "howl only cut {} dB",
        before - after
    );
    // speech around it is unharmed: compare a band away from the notch
    let lo_b = band_energy_db(&x[end..], RATE, 300.0, 1800.0);
    let lo_a = band_energy_db(&y[end + lat..], RATE, 300.0, 1800.0);
    assert!(
        (lo_b - lo_a).abs() < 0.7,
        "speech band moved {} dB",
        lo_b - lo_a
    );
}

#[test]
fn feedback_guard_ignores_a_steady_instrument_tone() {
    let (clean, _) = speech_like(RATE, 20.0, 72);
    let tone = sine(RATE, clean.len(), 1000.0, -25.0);
    let x: Vec<f32> = clean.iter().zip(&tone).map(|(a, b)| a + b).collect();
    let mut s = Settings::default();
    s.feedback = Feature::on(0.8);
    let (y, lat) = run(s, Role::Feed, &x);
    let b = line_db(&x[x.len() - 3 * 48000..], RATE, 1000.0);
    let a = line_db(&y[y.len() - 3 * 48000..], RATE, 1000.0);
    let _ = lat;
    assert!((b - a).abs() < 1.0, "steady tone cut by {}", b - a);
}

#[test]
fn room_reduction_shortens_the_tail_between_words() {
    let (clean, segs) = speech_like(RATE, 40.0, 81);
    let h = synth_rir(RATE, 0.7, 3);
    let wet = convolve(&clean, &h);
    let (y, lat) = run(only(|s| s.room = Feature::on(0.8)), Role::Feed, &wet);
    let skip = 8 * 48000;
    let tail_b = segment_band_db(&wet, &segs, Kind::Pause, 150.0, 8000.0, 0, skip);
    let tail_a = segment_band_db(&y, &segs, Kind::Pause, 150.0, 8000.0, lat, skip);
    let voc_b = segment_band_db(&wet, &segs, Kind::Voiced, 150.0, 4000.0, 0, skip);
    let voc_a = segment_band_db(&y, &segs, Kind::Voiced, 150.0, 4000.0, lat, skip);
    println!("tail {tail_b:.1} -> {tail_a:.1}; voiced {voc_b:.1} -> {voc_a:.1}");
    assert!(
        tail_b - tail_a >= 2.0,
        "tail only {} dB lower",
        tail_b - tail_a
    );
    assert!(
        voc_b - voc_a < 2.0,
        "direct sound lost {} dB",
        voc_b - voc_a
    );
}

#[test]
fn voice_and_music_are_told_apart() {
    for seed in 1..=3u64 {
        let (v, _) = speech_like(RATE, 25.0, seed);
        let mut c = Cleanup::new(RATE, 1, Role::Feed, only(|s| s.tone = Feature::on(0.5)));
        let mut y = v.clone();
        c.process(&mut y);
        assert_eq!(
            c.status().kind,
            SourceKind::Voice,
            "speech seed {seed} p={}",
            c.status().voice_probability
        );
        let m = music_like(RATE, 25.0, seed);
        let mut c = Cleanup::new(RATE, 1, Role::Feed, only(|s| s.tone = Feature::on(0.5)));
        let mut y = m.clone();
        c.process(&mut y);
        assert_ne!(
            c.status().kind,
            SourceKind::Voice,
            "music seed {seed} p={}",
            c.status().voice_probability
        );
    }
}

#[test]
fn ducker_lowers_music_under_speech_and_recovers() {
    let rate = RATE;
    let music = music_like(rate, 20.0, 5);
    let (mut speech, _) = speech_like(rate, 20.0, 6);
    // speech only between 6 and 12 s
    for (i, v) in speech.iter_mut().enumerate() {
        if !(6 * 48000..=12 * 48000).contains(&i) {
            *v = 0.0;
        }
    }
    let mut m = music.clone();
    let mut d = Ducker::new(rate, 0.6);
    d.process(&mut m, &speech, true);
    let before = rms_db(&music[2 * 48000..5 * 48000]);
    let same = rms_db(&m[2 * 48000..5 * 48000]);
    let during_in = rms_db(&music[7 * 48000..11 * 48000]);
    let during = rms_db(&m[7 * 48000..11 * 48000]);
    let after_in = rms_db(&music[15 * 48000..19 * 48000]);
    let after = rms_db(&m[15 * 48000..19 * 48000]);
    println!("music {before:.1}/{same:.1}; under speech {during_in:.1} -> {during:.1}; after {after_in:.1} -> {after:.1}");
    assert!((before - same).abs() < 0.05, "ducked with no speech");
    assert!(
        during_in - during >= 10.0,
        "ducked only {} dB",
        during_in - during
    );
    assert!((after_in - after).abs() < 0.3, "did not recover");
    // no step bigger than the rate limit: 40 dB/s down
    let mut worst = 0.0f32;
    for w in m[..]
        .chunks(480)
        .zip(music.chunks(480))
        .map(|(a, b)| rms_db(a) - rms_db(b))
        .collect::<Vec<_>>()
        .windows(2)
    {
        worst = worst.max((w[1] - w[0]).abs() / 0.01);
    }
    assert!(worst < 60.0, "{worst} dB/s");
}

#[test]
fn mic_masking_quiets_the_bleed_but_not_a_lone_speaker() {
    let (a, _) = speech_like(RATE, 20.0, 91);
    let (b, _) = speech_like(RATE, 20.0, 92);
    // speaker A talks alone 0-8 s into mic A, with 15 dB bleed into mic B; B alone 8-16 s
    let mut mic_a = vec![0.0f32; a.len()];
    let mut mic_b = vec![0.0f32; a.len()];
    for i in 0..a.len() {
        let t = i / 48000;
        let (sa, sb) = (
            if t < 8 { a[i] } else { 0.0 },
            if (8..16).contains(&t) { b[i] } else { 0.0 },
        );
        mic_a[i] = sa + 0.18 * sb;
        mic_b[i] = sb + 0.18 * sa;
    }
    let (ra, rb) = (mic_a.clone(), mic_b.clone());
    let mut m = Masker::new(RATE, 2, 0.7);
    m.process(&mut [&mut mic_a, &mut mic_b], true);
    let bleed_before = rms_db(&rb[3 * 48000..7 * 48000]);
    let bleed_after = rms_db(&mic_b[3 * 48000..7 * 48000]);
    let lone_before = rms_db(&ra[3 * 48000..7 * 48000]);
    let lone_after = rms_db(&mic_a[3 * 48000..7 * 48000]);
    println!(
        "bleed {bleed_before:.1} -> {bleed_after:.1}; lone {lone_before:.1} -> {lone_after:.1}"
    );
    assert!(
        bleed_before - bleed_after >= 5.0,
        "bleed only {} dB lower",
        bleed_before - bleed_after
    );
    assert!(
        (lone_before - lone_after).abs() < 1.0,
        "a lone speaker changed {} dB",
        lone_before - lone_after
    );
}

#[test]
fn bypass_is_the_delayed_dry_sound() {
    let (x, _) = speech_like(RATE, 12.0, 14);
    let mut s = Settings::preset(Preset::Microphone);
    s.bypass = true;
    let mut c = Cleanup::new(RATE, 1, Role::Feed, s);
    let lat = c.latency_samples() as usize;
    let mut y = x.clone();
    c.process(&mut y);
    let err = x[..y.len() - lat]
        .iter()
        .zip(&y[lat..])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(err < 1e-6, "{err}");
}

#[test]
fn learn_then_freeze_holds_the_learned_noise_floor() {
    let noise_a = white_noise(48000 * 12, -50.0, 1);
    let mut c = Cleanup::new(
        RATE,
        1,
        Role::Feed,
        only(|s| {
            s.noise = Feature::on(0.6);
            s.learn_seconds = 5.0;
        }),
    );
    c.learn();
    assert_eq!(c.learn_state(), LearnState::Learning);
    let mut y = noise_a.clone();
    c.process(&mut y);
    assert_eq!(c.learn_state(), LearnState::Learned);
    let learned = c.status().noise_floor_db;
    c.set_frozen(true);
    // a much louder hiss arrives; a frozen chain must not re-learn it
    let mut y = white_noise(48000 * 10, -30.0, 2);
    c.process(&mut y);
    assert_eq!(c.status().noise_floor_db, learned);
    assert!(c.status().frozen);
    // unfrozen it follows
    c.set_frozen(false);
    let mut y = white_noise(48000 * 10, -30.0, 2);
    c.process(&mut y);
    assert!(c.status().noise_floor_db > learned + 6.0);
}

#[test]
fn settings_round_trip_through_json_and_are_sanitised() {
    for p in [
        Preset::Microphone,
        Preset::CameraSound,
        Preset::Music,
        Preset::Master,
        Preset::QuickMic,
    ] {
        let s = Settings::preset(p);
        let j = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(s, back);
    }
    let mut s = Settings::default();
    s.noise.strength = f32::NAN;
    s.tone.strength = 9.0;
    s.master.ceiling_dbtp = 5.0;
    let s = s.sanitized();
    assert_eq!(s.noise.strength, 0.5);
    assert_eq!(s.tone.strength, 1.0);
    assert_eq!(s.master.ceiling_dbtp, 0.0);
}

#[test]
fn working_meters_are_zero_for_a_silent_feed_and_move_for_a_busy_one() {
    let mut c = Cleanup::new(RATE, 1, Role::Feed, Settings::preset(Preset::Microphone));
    let mut y = vec![0.0f32; 48000 * 3];
    c.process(&mut y);
    for f in FEATURES {
        assert_eq!(c.status().working(f), 0.0, "{f}");
    }
    let (_, noisy, _) = noisy_speech(20.0, 5.0, false, 3);
    let mut y = noisy;
    c.process(&mut y);
    assert!(
        c.status().working("noise") > 0.2,
        "{}",
        c.status().working("noise")
    );
}

/// A closed acoustic loop: the clean-up's output goes out of a speaker, through a room with one
/// resonance that is louder than unity around the loop, and back into the microphone with the
/// talker. Without the guard the loop howls to the amplifier's limit; with it, it does not.
fn closed_loop(feedback_on: bool) -> (f32, f32) {
    let (talker, _) = speech_like(RATE, 24.0, 91);
    let mut s = Settings::default();
    s.feedback = Feature {
        on: feedback_on,
        strength: 0.8,
    };
    let mut c = Cleanup::new(RATE, 1, Role::Feed, s);
    // speaker and room: 10 ms of flight, a resonance at 2.5 kHz (Q 8) at +4 dB around the loop
    const DELAY: usize = 480;
    let (w0, q) = (2.0 * std::f64::consts::PI * 2500.0 / RATE as f64, 8.0);
    let alpha = w0.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let (b0, b2) = (alpha / a0, -alpha / a0);
    let (a1, a2) = (-2.0 * w0.cos() / a0, (1.0 - alpha) / a0);
    let loop_gain = 10f64.powf(4.0 / 20.0);
    let (mut z1, mut z2) = (0.0f64, 0.0f64);
    let mut out = vec![0.0f32; talker.len()];
    let mut heard = vec![0.0f32; talker.len()];
    let mut block = [0.0f32; 64];
    let mut i = 0;
    while i + 64 <= talker.len() {
        for k in 0..64 {
            let t = i + k;
            let back = if t >= DELAY {
                out[t - DELAY] as f64
            } else {
                0.0
            };
            let y = b0 * back + z1;
            z1 = -a1 * y + z2;
            z2 = b2 * back - a2 * y;
            // the amplifier clips at full scale
            block[k] = (talker[t] as f64 * 0.3 + loop_gain * y).clamp(-1.0, 1.0) as f32;
        }
        heard[i..i + 64].copy_from_slice(&block);
        c.process(&mut block);
        for k in 0..64 {
            out[i + k] = block[k].clamp(-1.0, 1.0);
        }
        i += 64;
    }
    let tail = &out[out.len() - 3 * 48000..];
    (band_energy_db(tail, RATE, 1800.0, 3500.0), peak_db(tail))
}

#[test]
fn feedback_guard_keeps_a_closed_acoustic_loop_from_howling() {
    let (line_off, peak_off) = closed_loop(false);
    let (line_on, peak_on) = closed_loop(true);
    println!("closed loop, 1.8-3.5 kHz band / peak: off {line_off:.1} / {peak_off:.1} dBFS, on {line_on:.1} / {peak_on:.1} dBFS");
    assert!(
        peak_off > -3.0,
        "the loop should howl to the limit without the guard ({peak_off})"
    );
    assert!(
        line_off - line_on >= 20.0,
        "the guard cut the howl by only {} dB",
        line_off - line_on
    );
    assert!(
        peak_on < -6.0,
        "still loud with the guard on: {peak_on} dBFS"
    );
}
