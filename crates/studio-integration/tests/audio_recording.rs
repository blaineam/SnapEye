//! Sound in recordings: the engine hands the program mix and each input to file writers as
//! timestamped PCM, gap-free, so the MP4 writers can encode and mux it in step with the picture.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use studio_audio::mixer::{Bus, Channel};
use studio_audio::track::{AudioSink, MemoryAudio};
use studio_audio_rt::engine::Engine;

const RATE: u32 = 48_000;
const BLOCK: usize = 480; // 10 ms

/// A clock the test moves by hand, so wall-clock placement is exact.
#[derive(Clone)]
struct Clock {
    base: Instant,
    offset: Arc<Mutex<Duration>>,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            base: Instant::now(),
            offset: Arc::default(),
        }
    }
    fn advance(&self, d: Duration) {
        *self.offset.lock().unwrap() += d;
    }
    fn install(&self, e: &mut Engine) {
        let c = self.clone();
        e.set_audio_clock(move || c.base + *c.offset.lock().unwrap());
    }
}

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
    let clock = Clock::new();
    clock.install(&mut e);
    e.delay().set_seconds(0.3); // the stream is delayed; the recording must not be
    let (program, iso, p, isos) = sinks();
    e.start_audio_recording(Some(p), isos, clock.base);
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
        clock.advance(Duration::from_millis(10));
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
    let clock = Clock::new();
    clock.install(&mut e);
    let (program, iso, p, isos) = sinks();
    e.start_audio_recording(Some(p), isos, clock.base);
    // 50 blocks, then the device stalls for 200 ms, then 50 more
    for b in 0..100 {
        if b == 50 {
            clock.advance(Duration::from_millis(200));
        }
        let x = tone(b, 0);
        e.process(&[("mic1", &x)], BLOCK);
        clock.advance(Duration::from_millis(10));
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
fn the_first_block_is_placed_at_its_distance_from_the_shared_origin() {
    let mut e = engine();
    let clock = Clock::new();
    clock.install(&mut e);
    let (program, iso, p, isos) = sinks();
    // the video recorder's time zero; the audio loop only gets going 250 ms later
    e.start_audio_recording(Some(p), isos, clock.base);
    clock.advance(Duration::from_millis(250));
    let x = tone(0, 0);
    e.process(&[("mic1", &x)], BLOCK);
    let frames = e.stop_audio_recording().unwrap();
    let lead = 12_000; // 250 ms at 48 kHz
    assert_eq!(frames["mic1"], (lead + BLOCK) as u64);
    let s = iso.samples();
    assert!(
        s[..lead].iter().all(|v| *v == 0.0),
        "silence up to the first block"
    );
    assert_eq!(&s[lead..], &x[..], "then the sound, on the sample");
    assert_eq!(program.samples().len(), 2 * (lead + BLOCK));
    assert_eq!(program.blocks()[0].at_us, 0, "files start at time zero");
}

#[test]
fn jitter_in_when_callbacks_arrive_does_not_move_the_audio() {
    let mut e = engine();
    let clock = Clock::new();
    clock.install(&mut e);
    let (_, iso, p, isos) = sinks();
    e.start_audio_recording(Some(p), isos, clock.base);
    // callbacks arrive in bursts: up to 30 ms early or late against the sample count
    let jitter = [0i64, 25, -20, 30, -30, 10, 0, -10];
    let mut sent: Vec<f32> = vec![];
    let mut t_ms = 0i64;
    for b in 0..160 {
        let x = tone(b, 0);
        sent.extend(&x);
        let j = jitter[b % jitter.len()];
        *clock.offset.lock().unwrap() = Duration::from_millis((t_ms + j).max(0) as u64);
        e.process(&[("mic1", &x)], BLOCK);
        t_ms += 10;
    }
    let frames = e.stop_audio_recording().unwrap();
    assert_eq!(
        frames["mic1"],
        160 * BLOCK as u64,
        "no silence was inserted"
    );
    assert_eq!(iso.samples(), sent);
}

#[test]
fn an_explicit_clock_time_places_a_block_exactly() {
    let mut e = engine();
    let (_, iso, p, isos) = sinks();
    e.start_audio_recording(Some(p), isos, Instant::now());
    let x = tone(0, 0);
    e.process_at(0, &[("mic1", &x)], BLOCK);
    e.process_at(110_000, &[("mic1", &x)], BLOCK); // 100 ms after the first block ended
    let frames = e.stop_audio_recording().unwrap();
    assert_eq!(frames["mic1"], (BLOCK + 4_800 + BLOCK) as u64);
    assert!(iso.samples()[BLOCK..BLOCK + 4_800]
        .iter()
        .all(|v| *v == 0.0));
}

/// The host runs the mixer on its show clock, 1600 frames at a time, at most three blocks per
/// tick, so after a backlog (the engine started before the recording) it processes blocks faster
/// than real time for a while. The sound must not end up longer than the picture.
#[test]
fn a_host_catching_up_on_a_backlog_does_not_make_the_sound_longer_than_the_recording() {
    let mut e = engine();
    let clock = Clock::new();
    clock.install(&mut e);
    let (program, iso, p, isos) = sinks();
    e.start_audio_recording(Some(p), isos, clock.base);
    let tick_ms = 33u64;
    let mut audio_done: u64 = 0; // frames the host has run
    let mut wall_ms = 0u64;
    // the host's audio is 300 ms behind its show clock when recording starts
    audio_done = audio_done.saturating_sub(0);
    let behind_frames = 14_400u64;
    let mut target_frames = behind_frames;
    for _ in 0..61 {
        // one tick of the host loop
        target_frames += tick_ms * 48;
        let mut ran = 0;
        while audio_done + 1600 <= target_frames && ran < 3 {
            let x = tone((audio_done / 1600) as usize, 0);
            let mut b = x.clone();
            b.resize(1600, 0.0);
            e.process(&[("mic1", &b)], 1600);
            audio_done += 1600;
            ran += 1;
        }
        wall_ms += tick_ms;
        clock.advance(Duration::from_millis(tick_ms));
    }
    let frames = e.stop_audio_recording().unwrap();
    let wall_frames = wall_ms * 48;
    let diff = frames["mic1"] as i64 - wall_frames as i64;
    assert!(
        diff.abs() <= 48 * 45,
        "the sound is {} ms off the recording length ({} vs {} frames)",
        diff / 48,
        frames["mic1"],
        wall_frames
    );
    assert_eq!(frames["program"], frames["mic1"], "files agree");
    assert_eq!(program.samples().len(), 2 * iso.samples().len());
}

#[test]
fn the_files_end_when_the_recording_does_even_if_the_last_blocks_were_quiet() {
    let mut e = engine();
    let clock = Clock::new();
    clock.install(&mut e);
    let (_, iso, p, isos) = sinks();
    e.start_audio_recording(Some(p), isos, clock.base);
    for b in 0..100 {
        e.process(&[("mic1", &tone(b, 0))], BLOCK); // one second of sound
        clock.advance(Duration::from_millis(10));
    }
    clock.advance(Duration::from_millis(500)); // then nothing arrives for half a second
    let frames = e.stop_audio_recording().unwrap();
    assert_eq!(
        frames["mic1"], 72_000,
        "padded with silence to the stop instant"
    );
    assert!(iso.samples()[48_000..].iter().all(|v| *v == 0.0));
}

#[test]
fn not_recording_costs_nothing_and_stopping_twice_is_harmless() {
    let mut e = engine();
    assert!(!e.audio_recording());
    let x = tone(0, 0);
    e.process(&[("mic1", &x)], BLOCK);
    let (_, iso, p, isos) = sinks();
    let clock = Clock::new();
    clock.install(&mut e);
    e.start_audio_recording(Some(p), isos, clock.base);
    assert!(e.audio_recording());
    e.process(&[("mic1", &x)], BLOCK);
    e.stop_audio_recording().unwrap();
    assert_eq!(
        iso.samples(),
        x,
        "the recording holds only what came after it started"
    );
    assert!(e.stop_audio_recording().unwrap().is_empty());
}
