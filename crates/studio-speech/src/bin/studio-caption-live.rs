//! Quick-mode live captions: listens to the default microphone, prints captions as they form, keeps
//! the current caption in a text file (for an overlay window to show), and writes `.vtt` and `.srt`
//! files beside a recording when it stops.
//!
//! `studio-caption-live --lib <libvosk> --model <folder> [--recording clip.mp4] [--live-file now.txt] [--seconds N]`
//!
//! Captions are on this machine only: the recogniser is local and nothing is sent anywhere.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use studio_audio_rt::device::capture_mic;
use studio_captions::format::write_sidecars;
use studio_captions::{Cue, Rules};
use studio_speech::audio::to_16k_i16;
use studio_speech::captions::CaptionSession;
use studio_speech::vosk::{CaptionRecogniser, Vosk};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let (Some(lib), Some(model)) = (get("--lib"), get("--model")) else {
        eprintln!("usage: studio-caption-live --lib <libvosk> --model <folder> [--recording clip.mp4] [--live-file now.txt] [--seconds N]");
        std::process::exit(2);
    };
    let recording = get("--recording").map(PathBuf::from);
    let live_file = get("--live-file").map(PathBuf::from);
    let seconds: f64 = get("--seconds")
        .and_then(|s| s.parse().ok())
        .unwrap_or(f64::MAX / 2.0);

    let vosk = Vosk::load(&PathBuf::from(lib)).unwrap_or_else(|e| fail(&e.to_string()));
    let model = Arc::new(
        vosk.model(&PathBuf::from(model))
            .unwrap_or_else(|e| fail(&e.to_string())),
    );
    let rec = CaptionRecogniser::new(model, 16_000).unwrap_or_else(|e| fail(&e.to_string()));
    let session = Arc::new(Mutex::new(CaptionSession::new(
        rec,
        Rules::default(),
        16_000,
    )));
    let finals: Arc<Mutex<Vec<Cue>>> = Arc::default();
    let clock = Arc::new(Mutex::new(0u64));

    let (s, f, c, lf) = (
        session.clone(),
        finals.clone(),
        clock.clone(),
        live_file.clone(),
    );
    let capture = capture_mic(move |mono, rate| {
        let pcm = to_16k_i16(mono, rate);
        let mut at = c.lock().unwrap();
        let cues = s.lock().unwrap().feed(*at, &pcm);
        *at += pcm.len() as u64 * 1_000_000 / 16_000;
        for cue in cues {
            if let Some(p) = &lf {
                let _ = std::fs::write(p, &cue.text);
            }
            if cue.provisional {
                print!("\r{:<90}", cue.text.replace('\n', " / "));
            } else {
                println!("\r{:<90}", cue.text.replace('\n', " / "));
                f.lock().unwrap().push(cue);
            }
            use std::io::Write;
            let _ = std::io::stdout().flush();
        }
    })
    .unwrap_or_else(|e| fail(&e.to_string()));
    eprintln!(
        "listening on the default microphone ({} Hz); Ctrl+C to stop",
        capture.sample_rate
    );
    let t0 = Instant::now();
    while t0.elapsed().as_secs_f64() < seconds {
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(capture);
    finals
        .lock()
        .unwrap()
        .extend(session.lock().unwrap().finish());
    if let Some(r) = recording {
        match write_sidecars(&r, &finals.lock().unwrap()) {
            Ok((v, s)) => eprintln!("wrote {} and {}", v.display(), s.display()),
            Err(e) => fail(&e.to_string()),
        }
    }
}

fn fail(m: &str) -> ! {
    eprintln!("FAIL: {m}");
    std::process::exit(1);
}
