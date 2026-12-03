//! A recording made with a noisy microphone is measurably cleaner with the option on, through the
//! same packet path the recorders use (device packets -> `MicCleaner` -> `Timeline`).

use snapeye_core::audio::{Timeline, CHANNELS, RATE};
use snapeye_core::micclean::MicCleaner;
use studio_clean_metrics::{mix_at_snr, pink_noise, rms_db, snr_db, speech_like, white_noise};

fn interleave(mono: &[f32]) -> Vec<f32> {
    mono.iter().flat_map(|v| [*v, *v]).collect()
}

/// Record `mic` (mono at 48 kHz) the way a recorder would: device packets onto a timeline.
fn record(mic: &[f32], clean: bool, packet_frames: usize) -> Vec<f32> {
    let stereo = interleave(mic);
    let mut tl = Timeline::new();
    let mut cleaner = clean.then(MicCleaner::new);
    let mut pos = 0i64;
    for p in stereo.chunks(packet_frames * CHANNELS) {
        let frames = (p.len() / CHANNELS) as i64;
        let mut p = p.to_vec();
        let at = match cleaner.as_mut() {
            Some(c) => c.process(pos, &mut p),
            None => pos,
        };
        tl.push(at, &p);
        pos += frames;
    }
    let out = tl.take_until(pos);
    out.as_chunks::<CHANNELS>().0.iter().map(|f| f[0]).collect()
}

#[test]
fn a_noisy_microphone_recording_is_measurably_cleaner_and_stays_in_step() {
    let (speech, _) = speech_like(RATE as f32, 30.0, 4);
    // (the quick preset is gentle by design; low-pitched rumble overlaps the voice and gains less)
    for (name, noise, at_least) in [
        ("hiss", white_noise(speech.len(), -40.0, 1), 3.0f32),
        ("room rumble", pink_noise(speech.len(), -40.0, 2), 1.5),
    ] {
        let noisy = mix_at_snr(&speech, &noise, 8.0);
        let plain = record(&noisy, false, 480);
        let cleaned = record(&noisy, true, 480);
        assert_eq!(plain.len(), cleaned.len(), "the recording keeps its length");
        let from = 6 * RATE as usize;
        // compared with no lag at all: the recorder already put the sound back where it belongs
        let before = snr_db(&speech[from..], &plain[from..], 0);
        let after = snr_db(&speech[from..], &cleaned[from..], 0);
        println!("{name}: SNR {before:.1} -> {after:.1} dB");
        assert!(
            after - before >= at_least,
            "{name}: only {} dB cleaner",
            after - before
        );
        assert!(
            rms_db(&cleaned[from..]) > rms_db(&speech[from..]) - 6.0,
            "{name}: speech lost"
        );
    }
}

#[test]
fn packet_sizes_do_not_change_the_result() {
    let (speech, _) = speech_like(RATE as f32, 12.0, 6);
    let noisy = mix_at_snr(&speech, &white_noise(speech.len(), -40.0, 3), 10.0);
    let a = record(&noisy, true, 480);
    let b = record(&noisy, true, 441);
    let c = record(&noisy, true, 1024);
    assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
    assert!(a.iter().zip(&c).all(|(x, y)| x.to_bits() == y.to_bits()));
}

#[test]
fn clean_speech_in_a_quiet_room_is_left_alone() {
    let (speech, _) = speech_like(RATE as f32, 12.0, 7);
    let cleaned = record(&speech, true, 480);
    let from = 3 * RATE as usize;
    let snr = snr_db(&speech[from..], &cleaned[from..], 0);
    println!("clean speech through the clean-up: {snr:.1} dB against itself");
    assert!(snr > 12.0, "{snr}");
}

/// The recorder hears the room from the very first second: the hiss is already cleaned within
/// the first stretch, not only after the noise estimate has settled (the check the Linux
/// recording job makes with real GStreamer: speech-like bursts over white hiss, whole recording).
#[test]
fn hiss_is_cleaned_from_the_first_second_not_only_once_settled() {
    use studio_clean_metrics::band_energy_db;
    let n = RATE as usize * 10;
    let hiss = white_noise(n, -35.0, 1);
    let burst = |i: usize| {
        let t = i as f32 / RATE as f32;
        if (t % 0.6) < 0.3 {
            0.1 * (std::f32::consts::TAU * 300.0 * t).sin()
                * (1.0 + 0.5 * (std::f32::consts::TAU * 5.0 * t).sin())
        } else {
            0.0
        }
    };
    let mic: Vec<f32> = (0..n).map(|i| burst(i) + hiss[i]).collect();
    let mut stereo = interleave(&mic);
    let mut c = MicCleaner::new();
    for p in stereo.chunks_mut(960) {
        c.clean_stream(p);
    }
    let out: Vec<f32> = stereo
        .as_chunks::<CHANNELS>()
        .0
        .iter()
        .map(|f| f[0])
        .collect();
    let r = RATE as f32;
    for (name, from, to) in [
        ("first second", 0, RATE as usize),
        ("whole recording", 0, n),
    ] {
        let before = band_energy_db(&mic[from..to], r, 4_000.0, 12_000.0);
        let after = band_energy_db(&out[from..to], r, 4_000.0, 12_000.0);
        println!("{name}: hiss above 4 kHz {before:.1} -> {after:.1} dB");
        let need = if to == n { 10.0 } else { 4.0 };
        assert!(
            before - after >= need,
            "{name}: only {} dB quieter",
            before - after
        );
    }
}

/// Speech that starts at the very first moment must not be taken for the noise floor: the start-up
/// estimate only trusts bands that held steady (the regression that cost recognition accuracy).
#[test]
fn speech_in_the_first_300_ms_is_not_mistaken_for_noise() {
    // start a few seconds into the synthetic speech so it is talking from sample 0
    let (speech, _) = speech_like(RATE as f32, 20.0, 11);
    let speech = &speech[3 * RATE as usize..];
    let cleaned = record(speech, true, 480);
    let n = RATE as usize * 2;
    let snr = snr_db(&speech[..n], &cleaned[..n], 0);
    let (a, b) = (rms_db(&speech[..n]), rms_db(&cleaned[..n]));
    println!("speech first: {snr:.1} dB against itself, level {a:.1} -> {b:.1}");
    assert!(snr > 15.0, "{snr}"); // 12 dB when the start was averaged in as noise
    assert!(b > a - 3.0, "speech lost at the start: {a} -> {b}");
}
