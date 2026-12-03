//! Sound in recordings: the engine hands the program mix and each input to file writers as
//! timestamped PCM, gap-free, so the MP4 writers can encode and mux it in step with the picture.

use std::collections::BTreeMap;

use studio_audio::mixer::{Bus, Channel};
use studio_audio::track::{AudioSink, MemoryAudio};
use studio_audio_rt::engine::Engine;

const RATE: u32 = 48_000;
const BLOCK: usize = 480; // 10 ms

fn engine() -> Engine {
    let mut e = Engine::new(
        RATE,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    );
    e.mixer().bus_mut("program").unwrap().soft_clip_knee = None;
    e
}

type Sinks = (
    MemoryAudio,
    MemoryAudio,
    Box<dyn AudioSink>,
    BTreeMap<String, Box<dyn AudioSink>>,
);

fn sinks() -> Sinks {
    let (program, iso) = (MemoryAudio::default(), MemoryAudio::default());
    let mut isos: BTreeMap<String, Box<dyn AudioSink>> = BTreeMap::new();
    isos.insert("mic1".into(), Box::new(iso.clone()));
    (program.clone(), iso, Box::new(program), isos)
}

fn tone(n: usize, at: usize) -> Vec<f32> {
    (0..BLOCK)
        .map(|i| {
            0.5 * ((at + i + n) as f32 * 2.0 * std::f32::consts::PI * 1000.0 / RATE as f32).sin()
        })
        .collect()
}

#[test]
fn a_tone_is_recorded_sample_exact_in_the_input_file_and_in_time_in_the_program_file() {
    let mut e = engine();
    e.delay().set_seconds(0.3); // the stream is delayed; the recording must not be
    let (program, iso, p, isos) = sinks();
    e.start_audio_recording(Some(p), isos);
    // a click at exactly 1.000 s into the recording, silence otherwise
    let click_at = RATE as usize;
    let mut sent: Vec<f32> = vec![];
    for b in 0..200 {
        let mut x = vec![0.0f32; BLOCK];
        let start = b * BLOCK;
        if (start..start + BLOCK).contains(&click_at) {
            x[click_at - start] = 1.0;
        }
        sent.extend(&x);
        e.process(&[("mic1", &x)], BLOCK);
    }
    let frames = e.stop_audio_recording().unwrap();
    assert_eq!(frames["mic1"], 200 * BLOCK as u64);
    assert_eq!(frames["program"], 200 * BLOCK as u64);
    // the input file is the input, exactly
    assert_eq!(iso.samples(), sent, "the dry input, sample for sample");
    assert!(iso.finished() && program.finished());
    // the program file: stereo, same length, the click at the same time (not 0.3 s later)
    let p = program.samples();
    assert_eq!(p.len(), 2 * 200 * BLOCK);
    let at = p
        .chunks(2)
        .position(|f| f[0].abs() > 0.2)
        .expect("the click is in the program");
    assert_eq!(at, click_at, "the program audio is not delayed");
    // blocks are contiguous and stamped on the recording clock
    let mut next = 0u64;
    for b in program.blocks() {
        assert_eq!(b.at_us, next * 1_000_000 / RATE as u64);
        assert_eq!((b.rate, b.channels), (RATE, 2));
        next += b.frames() as u64;
    }
}

#[test]
fn a_stalled_device_leaves_silence_not_a_gap() {
    let mut e = engine();
    let (program, iso, p, isos) = sinks();
    e.start_audio_recording(Some(p), isos);
    // 50 blocks, then the device stalls for 200 ms, then 50 more; timestamps from the clock
    let mut t_us = 0u64;
    for b in 0..100 {
        if b == 50 {
            t_us += 200_000;
        }
        let x = tone(b, 0);
        e.process_at(t_us, &[("mic1", &x)], BLOCK);
        t_us += 10_000;
    }
    let frames = e.stop_audio_recording().unwrap();
    let expect = (100 * 10_000 + 200_000) * RATE as u64 / 1_000_000;
    assert_eq!(
        frames["mic1"],
        100 * BLOCK as u64 + 9_600,
        "100 blocks plus 200 ms of silence"
    );
    assert_eq!(frames["mic1"], expect);
    assert_eq!(frames["program"], expect, "both files are the same length");
    let s = iso.samples();
    let gap = &s[50 * BLOCK..50 * BLOCK + 9_600];
    assert!(gap.iter().all(|v| *v == 0.0), "the stall is silence");
    assert!(
        s[50 * BLOCK + 9_600..][..BLOCK].iter().any(|v| *v != 0.0),
        "sound resumes after it"
    );
    assert_eq!(program.samples().len(), 2 * expect as usize);
}

#[test]
fn recording_audio_starts_at_zero_and_not_recording_costs_nothing() {
    let mut e = engine();
    assert!(!e.audio_recording());
    let x = tone(0, 0);
    e.process(&[("mic1", &x)], BLOCK); // 10 ms before the recording starts
    let (_, iso, p, isos) = sinks();
    e.start_audio_recording(Some(p), isos);
    assert!(e.audio_recording());
    e.process(&[("mic1", &x)], BLOCK);
    e.stop_audio_recording().unwrap();
    assert_eq!(
        iso.samples(),
        x,
        "time zero is when recording started, not engine start"
    );
    assert!(
        e.stop_audio_recording().unwrap().is_empty(),
        "stopping twice is harmless"
    );
}
