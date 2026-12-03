//! Master loudness and true peak, and the metric implementations checked against `ebur128`.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop)]
mod common;
use common::*;
use studio_clean::*;
use studio_clean_metrics::*;

fn master(preset: LoudnessPreset, ceiling: f32) -> Settings {
    let mut s = Settings::preset(Preset::Master);
    s.tone.on = false;
    s.level.on = false;
    s.master.preset = preset;
    s.master.ceiling_dbtp = ceiling;
    s
}

fn standard_true_peak_db(x: &[f32]) -> f32 {
    use ebur128::{EbuR128, Mode};
    let mut m = EbuR128::new(1, 48000, Mode::TRUE_PEAK).unwrap();
    m.add_frames_f32(x).unwrap();
    20.0 * m.true_peak(0).unwrap().log10() as f32
}

fn programme(seconds: f32, level_db: f32, seed: u64) -> Vec<f32> {
    let (mut x, _) = speech_like(RATE, seconds, seed);
    let n = pink_noise(x.len(), -60.0, seed + 1);
    for (a, b) in x.iter_mut().zip(&n) {
        *a += b;
    }
    let cur = lufs_integrated(&[&x], RATE);
    gain_db(&mut x, level_db - cur);
    x
}

#[test]
fn our_loudness_meter_agrees_with_the_ebur128_crate() {
    use ebur128::{EbuR128, Mode};
    for (i, x) in [
        programme(30.0, -30.0, 1),
        music_like(RATE, 20.0, 2),
        pink_noise(48000 * 15, -20.0, 3),
    ]
    .iter()
    .enumerate()
    {
        let mut m = EbuR128::new(1, 48000, Mode::I | Mode::TRUE_PEAK).unwrap();
        m.add_frames_f32(x).unwrap();
        let reference = m.loudness_global().unwrap() as f32;
        let ours = lufs_integrated(&[x], RATE);
        assert!(
            (reference - ours).abs() < 0.1,
            "signal {i}: ebur128 {reference} vs ours {ours}"
        );
        let tp_ref = 20.0 * m.true_peak(0).unwrap().log10() as f32;
        let tp = true_peak_db(x);
        assert!(
            (tp_ref - tp).abs() < 0.3,
            "signal {i}: true peak ebur128 {tp_ref} vs ours {tp}"
        );
    }
}

#[test]
fn the_chains_k_weighting_matches_ebur128_for_other_rates() {
    use ebur128::{EbuR128, Mode};
    for rate in [44100u32, 96000] {
        let x = pink_noise(rate as usize * 10, -23.0, 7);
        let mut m = EbuR128::new(1, rate, Mode::I).unwrap();
        m.add_frames_f32(&x).unwrap();
        let reference = m.loudness_global().unwrap() as f32;
        let ours = lufs_integrated(&[&x], rate as f32);
        assert!(
            (reference - ours).abs() < 0.1,
            "rate {rate}: {reference} vs {ours}"
        );
    }
}

#[test]
fn loudness_lands_within_one_lu_of_every_preset_from_any_starting_level() {
    for preset in [
        LoudnessPreset::Broadcast,
        LoudnessPreset::Web,
        LoudnessPreset::WebLoud,
        LoudnessPreset::Podcast,
    ] {
        for start in [-45.0f32, -30.0, -23.0, -14.0] {
            let x = programme(70.0, start, 11);
            let (y, lat) = run(master(preset, -1.0), Role::Master, &x);
            let y = align(&y, lat);
            // after the first 5 s of lock-in (the live leveller has to hear the programme first)
            let seg = &y[5 * 48000..];
            let l = lufs_integrated(&[seg], RATE);
            let want = preset.lufs();
            println!("{preset:?} from {start}: {l:.2} (want {want})");
            assert!(
                (l - want).abs() <= 1.0,
                "{preset:?} from {start} LUFS: got {l}, want {want}"
            );
            let tp = standard_true_peak_db(&y);
            assert!(
                tp <= -1.0,
                "{preset:?} from {start}: true peak {tp} over the ceiling"
            );
        }
    }
}

#[test]
fn loudness_holds_when_the_programme_changes_level() {
    // 40 s quiet, then 40 s hot: the master follows within the target after it settles.
    let mut x = programme(40.0, -36.0, 5);
    x.extend(programme(40.0, -18.0, 6));
    let (y, lat) = run(master(LoudnessPreset::Broadcast, -1.0), Role::Master, &x);
    let y = align(&y, lat);
    let first = lufs_integrated(&[&y[8 * 48000..38 * 48000]], RATE);
    let second = lufs_integrated(&[&y[48 * 48000..78 * 48000]], RATE);
    println!("{first:.2} {second:.2}");
    assert!((first + 23.0).abs() <= 1.0, "first half {first}");
    assert!((second + 23.0).abs() <= 1.0, "second half {second}");
}

#[test]
fn true_peak_stays_under_the_ceiling_for_hostile_material() {
    // Inter-sample peaks: a signal whose samples are well under the ceiling but whose
    // reconstruction is over it (a sine at fs/4 offset 45 degrees: samples at 0.707 of peak),
    // loud square bursts, and clipped noise.
    let n = 48000 * 6;
    let mut inter = vec![0.0f32; n];
    for (i, v) in inter.iter_mut().enumerate() {
        *v = 1.4
            * (std::f32::consts::FRAC_PI_4 + std::f32::consts::FRAC_PI_2 * (i % 4) as f32).sin();
    }
    let mut r = Rng::new(5);
    let clipped: Vec<f32> = (0..n)
        .map(|_| (r.gauss() * 2.0).clamp(-1.0, 1.0) * 1.5)
        .collect();
    let bursts: Vec<f32> = (0..n)
        .map(|i| {
            if (i / 2400) % 2 == 0 {
                1.8 * (i as f32 * 0.05).sin()
            } else {
                0.01
            }
        })
        .collect();
    for (name, x) in [
        ("inter-sample", inter),
        ("clipped noise", clipped),
        ("bursts", bursts),
    ] {
        for ceiling in [-1.0f32, -2.0, -0.5] {
            let mut s = Settings::default();
            s.limiter.on = true;
            s.master.ceiling_dbtp = ceiling;
            let (y, lat) = run(s, Role::Master, &x);
            let y = align(&y, lat);
            // BS.1770 true peak (4x oversampled, as the `ebur128` crate measures it) is the
            // standard: it must be under the ceiling. Our own 8x ideal-reconstruction meter reads
            // higher on full-band hard-clipped material, so it only has to be close.
            let tp = standard_true_peak_db(&y);
            // (full-band hard-clipped noise is where two correct 4x meters differ most: allow 0.1 dB)
            let slack = if name == "clipped noise" { 0.1 } else { 0.0 };
            assert!(tp <= ceiling + slack, "{name} at {ceiling}: true peak {tp}");
            assert!(
                tp >= ceiling - 1.5,
                "{name} at {ceiling}: limiter too heavy, peak {tp}"
            );
            let own = true_peak_db(&y);
            let slack = if name == "inter-sample" { 0.05 } else { 1.2 };
            assert!(
                own <= ceiling + slack,
                "{name} at {ceiling}: 8x true peak {own}"
            );
        }
    }
}

#[test]
fn limiter_leaves_quiet_material_untouched() {
    let (x, _) = speech_like(RATE, 6.0, 8);
    let mut s = Settings::default();
    s.limiter.on = true;
    let (y, lat) = run(s, Role::Master, &x);
    let y = align(&y, lat);
    let err = x[..y.len()]
        .iter()
        .zip(&y)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(err < 1e-4, "{err}");
}

#[test]
fn leveller_is_gated_and_never_chases_a_pause() {
    // Programme then 20 s of near silence: the gain must not wind up while it is quiet.
    let mut x = programme(30.0, -30.0, 12);
    let n = x.len();
    x.extend(white_noise(48000 * 20, -85.0, 4));
    let mut c = Cleanup::new(
        RATE,
        1,
        Role::Master,
        master(LoudnessPreset::Broadcast, -1.0),
    );
    let mut y = x.clone();
    c.process(&mut y[..n]);
    let g0 = c.status().level_gain_db;
    c.process(&mut y[n..]);
    let g1 = c.status().level_gain_db;
    assert!(
        (g1 - g0).abs() < 1.0,
        "gain wound from {g0} to {g1} during silence"
    );
}
