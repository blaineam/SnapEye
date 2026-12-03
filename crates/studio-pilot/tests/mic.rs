//! The recorder-program microphone (Linux `parec`/`pw-record`/`arecord` style) with a fake recorder.
#![cfg(unix)]

use std::sync::{Arc, Mutex};

use studio_follow::{Micros, TimedWord};
use studio_pilot::host::{start_command_mic, Listener, PilotHost};

/// Counts the audio it is given.
struct Counter(Arc<Mutex<u64>>);
impl Listener for Counter {
    fn accept(&mut self, _at: Micros, pcm: &[i16]) -> Vec<TimedWord> {
        *self.0.lock().unwrap() += pcm.len() as u64;
        vec![]
    }
    fn finish(&mut self) -> Vec<TimedWord> {
        vec![]
    }
}

fn armed_host(samples: Arc<Mutex<u64>>) -> Arc<Mutex<PilotHost>> {
    let mut h = PilotHost::default();
    h.set_factory(Box::new(move || Ok(Box::new(Counter(samples.clone())))));
    h.load(
        &serde_json::from_value(serde_json::json!({
            "mode":"songs","slides":[{"id":"a","lines":["one two three"]}]
        }))
        .unwrap(),
    )
    .unwrap();
    h.arm().unwrap();
    Arc::new(Mutex::new(h))
}

#[test]
fn the_recorders_bytes_arrive_as_audio_and_its_end_is_reported() {
    // 1.5 s of 16 kHz 16-bit mono: 48000 bytes, an odd number of bytes in the last read is carried.
    let file = std::env::temp_dir().join(format!("studio-pilot-fake-{}.raw", std::process::id()));
    std::fs::write(&file, vec![0u8; 48_000]).unwrap();
    let samples = Arc::new(Mutex::new(0));
    let h = armed_host(samples.clone());
    let mic = start_command_mic(h.clone(), "cat", &[file.to_str().unwrap()]).unwrap();
    let t = std::time::Instant::now();
    while h.lock().unwrap().listening() {
        assert!(t.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(mic);
    assert_eq!(*samples.lock().unwrap(), 24_000);
    assert!(h.lock().unwrap().error.contains("microphone stopped"));
}

#[test]
fn a_missing_recorder_is_an_error_not_a_hang() {
    let h = armed_host(Arc::new(Mutex::new(0)));
    let e = start_command_mic(h, "snapeye-no-such-recorder", &[])
        .err()
        .unwrap();
    assert!(e.contains("snapeye-no-such-recorder"), "{e}");
}
