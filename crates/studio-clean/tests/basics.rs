//! Structure tests: passthrough, latency, silence, bit-identical live/offline, stability.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop)]
mod common;
use common::*;
use studio_clean::*;
use studio_clean_metrics::*;

fn all_on(role: Role) -> Settings {
    let mut s = Settings::preset(Preset::Microphone);
    s.noise.on = true;
    s.room.on = true;
    s.hum.on = true;
    s.loudness.on = role == Role::Master;
    s.limiter.on = role == Role::Master;
    s.ducking.on = false;
    s
}

#[test]
fn everything_off_is_the_delayed_input() {
    let (x, _) = speech_like(RATE, 4.0, 1);
    let (y, lat) = run(Settings::default(), Role::Feed, &x);
    let y = align(&y, lat);
    let n = y.len();
    let err = x[..n]
        .iter()
        .zip(&y)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(err < 2e-5, "max error {err}");
}

#[test]
fn reported_latency_matches_the_real_delay_for_every_setting() {
    // An impulse comes out exactly `latency` samples later, whatever is ticked.
    for settings in [
        Settings::default(),
        Settings::preset(Preset::Microphone),
        Settings::preset(Preset::Music),
    ] {
        for role in [Role::Feed, Role::Master] {
            let mut s = settings.clone();
            s.limiter.on = false;
            s.loudness.on = false;
            s.level.on = false; // a leveller would scale it; the position is what we test
            s.gate.on = false;
            s.noise.on = false;
            s.tone.on = false;
            s.deess.on = false;
            let mut c = Cleanup::new(RATE, 1, role, s);
            let lat = c.latency_samples() as usize;
            let mut x = vec![0.0f32; lat + 4000];
            x[500] = 0.5;
            c.process(&mut x);
            let at = x
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap())
                .unwrap()
                .0;
            assert_eq!(at, 500 + lat, "role {role:?}");
        }
    }
}

#[test]
fn latency_does_not_move_when_stages_are_toggled() {
    let mut c = Cleanup::new(RATE, 1, Role::Master, Settings::default());
    let l0 = c.latency_samples();
    c.set_settings(all_on(Role::Master));
    let mut x = vec![0.0f32; 4096];
    c.process(&mut x);
    assert_eq!(c.latency_samples(), l0);
    assert_eq!(c.status().latency_samples, l0);
}

#[test]
fn silence_in_gives_exact_silence_out_even_with_everything_on() {
    for role in [Role::Feed, Role::Master] {
        let x = vec![0.0f32; 48000 * 20];
        let (y, _) = run(all_on(role), role, &x);
        assert!(
            y.iter().all(|v| *v == 0.0),
            "non-zero output from silence, role {role:?}"
        );
    }
}

#[test]
fn near_silence_does_not_get_gained_up_into_noise() {
    // A -100 dBFS hiss must not be boosted by the leveller or compressor.
    let x = white_noise(48000 * 20, -100.0, 3);
    let (y, lat) = run(all_on(Role::Feed), Role::Feed, &x);
    let y = align(&y, lat);
    assert!(rms_db(&y[48000..]) < -95.0, "{}", rms_db(&y[48000..]));
    assert!(all_finite(&y) && !has_denormals(&y));
}

#[test]
fn silence_after_speech_stays_quiet_and_finite() {
    let (mut x, _) = speech_like(RATE, 8.0, 5);
    x.extend(std::iter::repeat_n(0.0, 48000 * 10));
    let (y, _) = run(all_on(Role::Feed), Role::Feed, &x);
    assert!(all_finite(&y) && !has_denormals(&y));
    let tail = &y[y.len() - 48000 * 5..];
    assert!(peak_db(tail) < -120.0, "tail {}", peak_db(tail));
}

fn blocks(settings: Settings, role: Role, x: &[f32], sizes: &[usize]) -> Vec<f32> {
    let mut c = Cleanup::new(RATE, 1, role, settings);
    let mut y = x.to_vec();
    let (mut i, mut k) = (0, 0);
    while i < y.len() {
        let n = sizes[k % sizes.len()].min(y.len() - i);
        c.process(&mut y[i..i + n]);
        i += n;
        k += 1;
    }
    y
}

#[test]
fn live_and_offline_are_bit_identical() {
    // The edit-list re-render processes whole buffers; the live engine uses its own block sizes.
    let (mut x, _) = speech_like(RATE, 14.0, 9);
    let n = pink_noise(x.len(), -52.0, 4);
    for (a, b) in x.iter_mut().zip(&n) {
        *a += b;
    }
    for role in [Role::Feed, Role::Master] {
        let s = all_on(role);
        let whole = blocks(s.clone(), role, &x, &[x.len()]);
        for sizes in [vec![480usize], vec![64, 1, 333, 1024, 7], vec![512]] {
            let live = blocks(s.clone(), role, &x, &sizes);
            assert!(
                whole
                    .iter()
                    .zip(&live)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{role:?} {sizes:?}"
            );
        }
    }
}

#[test]
fn settings_changes_at_the_same_sample_replay_identically() {
    let (x, _) = speech_like(RATE, 10.0, 21);
    let play = |sizes: &[usize]| {
        let mut c = Cleanup::new(RATE, 1, Role::Feed, Settings::default());
        let mut y = x.to_vec();
        let mut i = 0;
        let mut k = 0;
        while i < y.len() {
            // a change lands at sample 100_000 whatever the block sizes
            let mut n = sizes[k % sizes.len()].min(y.len() - i);
            if i < 100_000 && i + n > 100_000 {
                n = 100_000 - i;
            }
            if i == 100_000 {
                c.set_settings(all_on(Role::Feed));
            }
            c.process(&mut y[i..i + n]);
            i += n;
            k += 1;
        }
        y
    };
    let a = play(&[x.len()]);
    let b = play(&[480, 17, 1000]);
    assert!(a.iter().zip(&b).all(|(p, q)| p.to_bits() == q.to_bits()));
}

#[test]
fn survives_extreme_input() {
    let mut r = Rng::new(77);
    let cases: Vec<Vec<f32>> = vec![
        (0..96000).map(|_| (r.uniform() - 0.5) * 2.0e6).collect(),
        (0..96000)
            .map(|i| if i % 2 == 0 { 1.0e9 } else { -1.0e9 })
            .collect(),
        (0..96000)
            .map(|i| {
                if i % 997 == 0 {
                    f32::NAN
                } else if i % 1999 == 0 {
                    f32::INFINITY
                } else {
                    0.3
                }
            })
            .collect(),
        (0..96000)
            .map(|i| if (i / 4800) % 2 == 0 { 1.0 } else { 0.0 })
            .collect(), // full-scale square bursts
        (0..96000)
            .map(|i| (i as f32 * 0.7).sin() * if i % 3000 < 5 { 1.0e4 } else { 1.0e-30 })
            .collect(), // denormal bait
        vec![1.0; 96000],                     // DC
        vec![f32::MIN_POSITIVE / 4.0; 96000], // subnormals
    ];
    for (i, x) in cases.iter().enumerate() {
        for role in [Role::Feed, Role::Master] {
            let (y, _) = run(all_on(role), role, x);
            assert!(all_finite(&y), "case {i} {role:?}: non-finite output");
            assert!(!has_denormals(&y), "case {i} {role:?}: denormal output");
        }
    }
}

#[test]
fn survives_random_settings_and_signals() {
    // A property-style sweep: random settings changes mid-stream on random signals never produce
    // NaN, never explode, never leave the chain unable to recover.
    let mut r = Rng::new(2024);
    for case in 0..24 {
        let n = 48000 * 3;
        let x: Vec<f32> = match case % 4 {
            0 => white_noise(n, r.range(-90.0, 6.0), case),
            1 => speech_like(RATE, 3.0, case).0,
            2 => sine(RATE, n, r.range(30.0, 20000.0), r.range(-60.0, 0.0)),
            _ => (0..n)
                .map(|i| {
                    if (i / (r.next_u64() as usize % 400 + 1)).is_multiple_of(2) {
                        0.9
                    } else {
                        -0.9
                    }
                })
                .collect(),
        };
        let mut c = Cleanup::new(
            RATE,
            1,
            if case % 2 == 0 {
                Role::Feed
            } else {
                Role::Master
            },
            Settings::default(),
        );
        let mut y = x.clone();
        for chunk in y.chunks_mut(2411) {
            let mut s = Settings::default();
            for f in [
                &mut s.tone,
                &mut s.level,
                &mut s.noise,
                &mut s.hum,
                &mut s.gate,
                &mut s.deess,
                &mut s.room,
                &mut s.feedback,
                &mut s.loudness,
                &mut s.limiter,
            ] {
                f.on = r.uniform() < 0.5;
                f.strength = r.uniform();
            }
            s.bypass = r.uniform() < 0.2;
            s.kind = [SourceKind::Auto, SourceKind::Voice, SourceKind::Music]
                [(r.next_u64() % 3) as usize];
            c.set_settings(s);
            if r.uniform() < 0.1 {
                c.learn();
            }
            if r.uniform() < 0.1 {
                c.set_frozen(r.uniform() < 0.5);
            }
            c.process(chunk);
        }
        assert!(all_finite(&y) && !has_denormals(&y), "case {case}");
        // bounded: far below anything that could damage hardware
        assert!(peak_db(&y) < 40.0, "case {case} peak {}", peak_db(&y));
    }
}

#[test]
fn stereo_dynamics_are_linked() {
    // Different levels left and right: a linked chain keeps the balance.
    let (a, _) = speech_like(RATE, 8.0, 3);
    let mut l = a.clone();
    let mut r: Vec<f32> = a.iter().map(|v| v * 0.5).collect();
    let mut c = Cleanup::new(RATE, 2, Role::Master, Settings::preset(Preset::Master));
    c.process_stereo(&mut l, &mut r);
    let lat = c.latency_samples() as usize;
    let d = rms_db(&l[lat + 48000..]) - rms_db(&r[lat + 48000..]);
    assert!((d - 6.0).abs() < 1.0, "balance moved to {d} dB");
}
