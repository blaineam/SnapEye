//! Intelligibility check for the self-tuning clean-up: spoken clips with known words, buried in
//! noise, go through the recogniser before and after the clean-up. The clean-up must not make the
//! recogniser's word error rate meaningfully worse, on clean or noisy speech, and the signal to
//! noise ratio must improve. (Vosk's small model is already fairly noise-robust, so this guards
//! against harm rather than promising a gain; the SNR and STOI-style numbers in the studio-clean
//! tests carry the improvement claim.)
//!
//! Same environment as `e2e.rs`: `STUDIO_VOSK_LIB`, `STUDIO_VOSK_MODEL`, `STUDIO_SPEECH_CLIPS`.

use std::path::PathBuf;
use std::sync::Arc;

use studio_clean::{Cleanup, Feature, Preset, Role, Settings};
use studio_clean_metrics::{mix_at_snr, pink_noise, snr_db, white_noise, word_error_rate};
use studio_speech::audio::{read_wav, to_16k_i16};
use studio_speech::vosk::{CaptionRecogniser, Heard, Vosk};

const SAID: [(&str, &str); 3] = [
    (
        "none__chatter-1",
        "good morning everyone thank you for coming we will cut the cake after the service and be back in five minutes",
    ),
    (
        "none__chatter-2",
        "please turn to page forty two and we will stand by for the announcements while the band comes forward",
    ),
    ("none__other-command", "studio turn up the lights"),
];

fn transcribe(model: &Arc<studio_speech::vosk::Model>, samples: &[f32], rate: u32) -> String {
    let pcm = to_16k_i16(samples, rate);
    let mut rec = CaptionRecogniser::new(model.clone(), 16_000).unwrap();
    let mut words = vec![];
    let mut collect = |h: Vec<Heard>| {
        for x in h {
            if let Heard::Final { words: w } = x {
                words.extend(w.into_iter().map(|w| w.text));
            }
        }
    };
    let mut at = 0u64;
    for c in pcm.chunks(1600) {
        collect(rec.accept(at, c));
        at += 100_000;
    }
    collect(rec.finish());
    words.join(" ").to_lowercase()
}

fn clean_up(settings: Settings, input: &[f32], rate: f32) -> Vec<f32> {
    let mut c = Cleanup::new(rate, 1, Role::Feed, settings);
    let lat = c.latency_samples() as usize;
    let mut padded = input.to_vec();
    padded.extend(std::iter::repeat_n(0.0, lat));
    // blocks of about 10 ms, as the engine would run them
    for blk in padded.chunks_mut((rate / 100.0) as usize) {
        c.process(blk);
    }
    padded[lat..].to_vec()
}

#[test]
fn clean_up_does_not_hurt_recognition_and_improves_snr() {
    let (lib, model, clips) = (
        std::env::var_os("STUDIO_VOSK_LIB"),
        std::env::var_os("STUDIO_VOSK_MODEL"),
        std::env::var_os("STUDIO_SPEECH_CLIPS"),
    );
    let (Some(lib), Some(model), Some(clips)) = (lib, model, clips) else {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_SPEECH").is_none(),
            "STUDIO_VOSK_LIB, STUDIO_VOSK_MODEL and STUDIO_SPEECH_CLIPS must be set"
        );
        eprintln!("skipped: no Vosk library, model and clips configured");
        return;
    };
    let vosk = Vosk::load(&PathBuf::from(lib)).unwrap();
    let model = Arc::new(vosk.model(&PathBuf::from(model)).unwrap());
    let clips = PathBuf::from(clips);

    let mut settings = Settings::preset(Preset::Microphone);
    settings.gate = Feature::off(0.5);
    settings.masking.on = false;
    // The SNR is judged against the clean reference with one fixed gain, so it can only score noise
    // removal: the leveller (a gain that moves on purpose) and tone balance (a re-coloured voice)
    // would be counted as noise. Those two are off for the SNR run; the word-error runs use the
    // full preset, as a user gets it.
    let mut snr_settings = settings.clone();
    snr_settings.tone = Feature::off(snr_settings.tone.strength);
    snr_settings.level = Feature::off(snr_settings.level.strength);
    let (mut wer_before, mut wer_after, mut wer_clean, mut wer_clean_after) = (0.0, 0.0, 0.0, 0.0);
    let mut snr_gain = 0.0;
    let mut n = 0.0;
    for (name, said) in SAID {
        let bytes = std::fs::read(clips.join(format!("{name}.wav"))).unwrap();
        let (rate, speech) = read_wav(&bytes).unwrap();
        // three seconds of the room first (the noise floor has to be heard once), then the clip
        let lead = rate as usize * 3;
        let mut clean = vec![0.0f32; lead];
        clean.extend(&speech);
        clean.extend(std::iter::repeat_n(0.0, rate as usize));
        // espeak is quiet-ish: bring it to a normal speaking level
        let rms = (speech.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / speech.len() as f64)
            .sqrt() as f32;
        let g = 0.08 / rms.max(1e-6);
        clean.iter_mut().for_each(|v| *v *= g);
        for (pink, snr) in [(false, 8.0f32), (true, 5.0)] {
            // the noise runs through the lead-in too, so the SNR is judged on the speech part
            let noise = if pink {
                pink_noise(clean.len(), -40.0, 9)
            } else {
                white_noise(clean.len(), -40.0, 9)
            };
            let noisy = mix_at_snr(
                &clean[lead..lead + speech.len()],
                &noise[lead..lead + speech.len()],
                snr,
            );
            let gain_noise = {
                // the scale factor mix_at_snr applied, reused across the whole clip
                let a = noise[lead..lead + speech.len()]
                    .iter()
                    .map(|v| (*v as f64).powi(2))
                    .sum::<f64>();
                let b = noisy
                    .iter()
                    .zip(&clean[lead..])
                    .map(|(x, c)| ((x - c) as f64).powi(2))
                    .sum::<f64>();
                (b / a.max(1e-30)).sqrt() as f32
            };
            let noisy_all: Vec<f32> = clean
                .iter()
                .zip(&noise)
                .map(|(c, nz)| c + nz * gain_noise)
                .collect();
            let processed = clean_up(settings.clone(), &noisy_all, rate as f32);
            let denoised = clean_up(snr_settings.clone(), &noisy_all, rate as f32);
            let from = lead;
            let to = lead + speech.len();
            let before = snr_db(&clean[from..to], &noisy_all[from..to], 0);
            let after = snr_db(&clean[from..to], &denoised[from..to], 0);
            let (t_noisy, t_proc) = (
                transcribe(&model, &noisy_all, rate),
                transcribe(&model, &processed, rate),
            );
            let (w_b, w_a) = (
                word_error_rate(said, &t_noisy),
                word_error_rate(said, &t_proc),
            );
            println!("{name} pink={pink}: SNR {before:.1} -> {after:.1} dB; WER {w_b:.2} -> {w_a:.2}\n   noisy: {t_noisy}\n   clean-up: {t_proc}");
            wer_before += w_b as f64;
            wer_after += w_a as f64;
            snr_gain += (after - before) as f64;
            n += 1.0;
        }
        // clean speech must survive the clean-up untouched in meaning
        let c_proc = clean_up(settings.clone(), &clean, rate as f32);
        let (w0, w1) = (
            word_error_rate(said, &transcribe(&model, &clean, rate)),
            word_error_rate(said, &transcribe(&model, &c_proc, rate)),
        );
        println!("{name} clean: WER {w0:.2} -> {w1:.2}");
        wer_clean += w0 as f64;
        wer_clean_after += w1 as f64;
    }
    let k = SAID.len() as f64;
    println!(
        "mean WER noisy {:.2} -> clean-up {:.2}; clean {:.2} -> {:.2}; mean SNR gain {:.1} dB",
        wer_before / n,
        wer_after / n,
        wer_clean / k,
        wer_clean_after / k,
        snr_gain / n
    );
    assert!(
        snr_gain / n >= 2.5,
        "SNR improved by only {} dB",
        snr_gain / n
    );
    assert!(
        wer_after / n <= wer_before / n + 0.10,
        "the clean-up made recognition worse on noisy speech"
    );
    assert!(
        wer_clean_after / k <= wer_clean / k + 0.10,
        "the clean-up made recognition worse on clean speech"
    );
}
