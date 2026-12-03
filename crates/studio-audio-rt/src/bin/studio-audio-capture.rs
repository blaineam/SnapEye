//! Records the default microphone through the Studio audio engine into a multitrack folder, plays
//! the program to the default output, and can check that a tone is in the recording. CI uses it
//! against a virtual audio device; people can use it to try an audio setup.
//!
//! `studio-audio-capture --seconds 5 --out folder [--expect-tone 440] [--delay 2]`

use std::path::PathBuf;
use std::time::Duration;

use studio_audio::mixer::{Bus, Channel};
use studio_audio_rt::device::{start, Options};
use studio_audio_rt::engine::Engine;
use studio_audio_rt::recorder::Recorder;
use studio_audio_rt::wav;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let seconds: f64 = get("--seconds").and_then(|s| s.parse().ok()).unwrap_or(3.0);
    let out = PathBuf::from(get("--out").unwrap_or_else(|| "capture".into()));
    let tone: Option<f32> = get("--expect-tone").and_then(|s| s.parse().ok());
    let delay: f64 = get("--delay").and_then(|s| s.parse().ok()).unwrap_or(0.0);

    let run = start(
        |rate| {
            let mut e = Engine::new(
                rate,
                vec![Channel::new("mic", "Microphone", "pgm")],
                vec![Bus::new("pgm", "Program")],
                "pgm",
            );
            e.delay().set_seconds(delay);
            e
        },
        Options {
            input_channels: vec!["mic".into()],
            extra_inputs: vec![],
        },
    );
    let run = match run {
        Ok(r) => r,
        Err(e) => {
            eprintln!("FAIL: {e}");
            std::process::exit(1);
        }
    };
    let rec = Recorder::start(&out, &["mic"], run.sample_rate, 0).expect("recorder");
    let path = rec.paths()["mic"].clone();
    run.control.send(move |e| e.start_recording(rec));
    println!(
        "recording {seconds} s at {} Hz to {}",
        run.sample_rate,
        out.display()
    );
    std::thread::sleep(Duration::from_secs_f64(seconds));
    run.control
        .ask(Duration::from_secs(5), |e| e.stop_recording())
        .expect("the engine answered")
        .expect("stop");
    drop(run);

    let (rate, samples) = wav::read(std::fs::File::open(&path).unwrap()).unwrap();
    let secs = samples.len() as f64 / rate as f64;
    println!("recorded {secs:.2} s");
    if secs < seconds * 0.8 {
        eprintln!("FAIL: expected about {seconds} s");
        std::process::exit(1);
    }
    if let Some(f) = tone {
        let m = goertzel(&samples, rate, f);
        let other = goertzel(&samples, rate, f * 1.37);
        println!("tone {f} Hz: {m:.5}, off-tone: {other:.5}");
        if m < 0.01 || m < other * 5.0 {
            eprintln!("FAIL: the {f} Hz tone is not in the recording");
            std::process::exit(1);
        }
    }
    println!("PASS");
}

/// Amplitude of one frequency in a recording.
fn goertzel(x: &[f32], rate: u32, freq: f32) -> f32 {
    let w = 2.0 * std::f32::consts::PI * freq / rate as f32;
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    let c = 2.0 * w.cos();
    for &v in x {
        let s = v + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let p = s1 * s1 + s2 * s2 - c * s1 * s2;
    2.0 * p.max(0.0).sqrt() / x.len().max(1) as f32
}
