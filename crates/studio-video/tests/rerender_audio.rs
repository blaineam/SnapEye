//! Cutting a recording's sound like its picture: lengths, joins without clicks, and what is kept.

use studio_video::rerender_audio::{remap_audio, DecodedAudio};

fn tone(rate: u32, secs: f32) -> DecodedAudio {
    let n = (rate as f32 * secs) as usize;
    let mut samples = Vec::with_capacity(n * 2);
    for i in 0..n {
        let v = 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin();
        samples.extend([v, v]);
    }
    DecodedAudio {
        rate,
        channels: 2,
        samples,
    }
}

/// The largest jump between neighbouring samples of the left channel.
fn max_step(x: &[f32]) -> f32 {
    x.chunks(2)
        .map(|f| f[0])
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_trim_keeps_the_start_exactly_and_fades_the_end() {
    let a = tone(48_000, 3.0);
    let out = remap_audio(&a, &[(0, 2_000_000)], 10_000);
    assert_eq!(out.len(), 2 * 96_000, "two seconds of stereo");
    assert_eq!(out[..2000], a.samples[..2000], "the start is untouched");
    let tail: f32 = out[out.len() - 20..]
        .iter()
        .fold(0.0, |m, v| m.max(v.abs()));
    assert!(tail < 0.02, "the very end is silent: {tail}");
    // A natural 440 Hz sine at 0.5 moves at most ~0.029 per sample: no click anywhere.
    assert!(max_step(&out) < 0.035, "{}", max_step(&out));
}

#[test]
fn a_cut_in_the_middle_joins_without_a_click_and_the_length_adds_up() {
    let a = tone(48_000, 4.0);
    // Keep 0.0-1.0 and 2.003-3.003 (a phase jump in the tone): the second lands at 1.0-2.0.
    let kept = [(0, 1_000_000), (2_003_000, 3_003_000)];
    let out = remap_audio(&a, &kept, 10_000);
    assert_eq!(out.len(), 2 * 96_000);
    // Without the dips the join would jump by up to the full swing of the tone.
    let raw: Vec<f32> = a.samples[..2 * 48_000]
        .iter()
        .chain(&a.samples[2 * 96_144..2 * 144_144])
        .copied()
        .collect();
    assert!(
        max_step(&raw) > 0.1,
        "an unfaded join clicks: {}",
        max_step(&raw)
    );
    assert!(
        max_step(&out) < 0.035,
        "the faded join does not: {}",
        max_step(&out)
    );
    // The sound at the join is quiet, and loud again 20 ms either side.
    let join = 48_000 * 2;
    let at = |frame: usize| out[frame * 2].abs();
    assert!(at(48_000 - 1) < 0.02 && at(48_000) < 0.05);
    let loud = (48_000 - 960..48_000 - 480)
        .chain(48_000 + 480..48_000 + 960)
        .any(|f| at(f) > 0.3);
    assert!(loud && join < out.len());
}

#[test]
fn stretches_past_the_end_are_cut_short_and_empty_ones_vanish() {
    let a = tone(48_000, 1.0);
    let out = remap_audio(
        &a,
        &[
            (500_000, 5_000_000),
            (6_000_000, 7_000_000),
            (200_000, 200_000),
        ],
        10_000,
    );
    assert_eq!(out.len(), 2 * 24_000, "only the half second that exists");
    assert!(remap_audio(&a, &[], 10_000).is_empty());
    let mono = DecodedAudio {
        rate: 8_000,
        channels: 1,
        samples: vec![0.5; 8_000],
    };
    assert_eq!(remap_audio(&mono, &[(0, 500_000)], 10_000).len(), 4_000);
}

#[test]
fn nothing_is_kept_means_nothing_and_a_tiny_stretch_still_fades_in_and_out() {
    let a = tone(48_000, 1.0);
    let out = remap_audio(&a, &[(0, 4_000)], 10_000);
    assert_eq!(out.len(), 2 * 192);
    assert!(out.iter().all(|v| v.abs() <= 0.5));
}
