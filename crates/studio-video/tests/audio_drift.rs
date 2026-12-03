//! A sound card's clock and the engine's differ by a little, and over a long take that adds up to
//! a lip-sync error. The recorder steers the sound onto the recording clock; this simulates a
//! two-hour recording with the device clock 100 ppm fast or slow (and a jittery delivery), on a
//! virtual clock, and checks the sound never strays more than 20 ms from where it belongs.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use studio_core::audio_track::AudioBlock;
use studio_core::time::Fps;
use studio_video::record::{FrameSink, IsoRecorder, RecordError, SinkFactory};
use studio_video::Frame;

/// A writer that only counts the sound frames it is given.
struct Counting(Arc<AtomicU64>);
impl FrameSink for Counting {
    fn write(&mut self, _: &Frame) -> Result<(), RecordError> {
        Ok(())
    }
    fn write_audio(&mut self, b: &AudioBlock) -> Result<(), RecordError> {
        self.0.fetch_add(b.frames() as u64, Ordering::SeqCst);
        Ok(())
    }
    fn carries_audio(&self) -> bool {
        true
    }
    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        Ok(0)
    }
}
struct Factory(Arc<AtomicU64>);
impl SinkFactory for Factory {
    fn create(
        &mut self,
        _: &std::path::Path,
        _: u32,
        _: u32,
        _: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        Ok(Box::new(Counting(self.0.clone())))
    }
}

/// Run `seconds` of recording with the device clock `ppm` parts per million off; returns the
/// largest error in milliseconds between where the sound is in the file and where it really
/// happened (after the first second), and how many single frames were dropped or repeated.
fn run(ppm: f64, seconds: u64) -> (f64, i64) {
    let written = Arc::new(AtomicU64::new(0));
    let dir = tempfile::tempdir().unwrap();
    let mut iso = IsoRecorder::start(
        dir.path(),
        0,
        Fps::F25,
        (2, 2),
        Box::new(Factory(written.clone())),
        true,
    )
    .unwrap();
    iso.open_program((2, 2)).unwrap();
    let mut audio = iso.audio_sinks(&[]);
    iso.begin(0);
    let rate = 48_000f64;
    let mut delivered = 0u64; // device frames handed to the recorder so far
    let mut seed = 12345u64;
    let mut worst = 0f64;
    let ticks = seconds * 25;
    for k in 1..=ticks {
        let t_us = k * 40_000;
        // What the device has produced by now, less a delivery lag that wobbles by +-15 ms.
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let jitter_ms = 25.0 + ((seed >> 33) % 31) as f64 - 15.0;
        let produced = (((t_us as f64 - jitter_ms * 1000.0) / 1e6) * (1.0 + ppm * 1e-6) * rate)
            .max(0.0) as u64;
        while delivered + 480 <= produced {
            audio
                .program
                .write(&AudioBlock {
                    at_us: 0,
                    rate: 48_000,
                    channels: 2,
                    samples: vec![0.1; 960],
                })
                .unwrap();
            delivered += 480;
        }
        iso.tick_audio(t_us).unwrap();
        // Where the sound in the file really belongs. Output position `w` holds the device's
        // frame `w + corrections` (frames dropped or repeated shift which one), and the device's
        // frame `j` really happened at j / (rate * (1 + ppm)) seconds. The file says position
        // `w` is at w / rate. The difference is the error a viewer would see against the picture.
        let w = written.load(Ordering::SeqCst) as f64;
        let j = w + iso.program_audio_corrections() as f64;
        let error_ms = (w / rate - j / (rate * (1.0 + ppm * 1e-6))) * 1000.0;
        if k > 25 {
            worst = worst.max(error_ms.abs());
        }
    }
    (worst, iso.program_audio_corrections())
}

#[test]
fn a_fast_sound_card_over_two_hours_stays_within_20_ms() {
    let (worst, corrections) = run(100.0, 7_200);
    eprintln!("+100 ppm: worst {worst:.1} ms, {corrections} frames dropped");
    assert!(worst < 20.0, "drifted {worst} ms");
    // 100 ppm over 7200 s is 0.72 s of sound, about 34560 frames, all of which had to go.
    assert!((corrections - 34_000).abs() < 3_000, "{corrections}");
}

#[test]
fn a_slow_sound_card_over_two_hours_stays_within_20_ms() {
    let (worst, corrections) = run(-100.0, 7_200);
    eprintln!("-100 ppm: worst {worst:.1} ms, {corrections} frames repeated");
    assert!(worst < 20.0, "drifted {worst} ms");
    assert!((corrections + 34_000).abs() < 3_000, "{corrections}");
}

#[test]
fn matched_clocks_are_left_alone() {
    let (worst, corrections) = run(0.0, 1_200);
    eprintln!("0 ppm: worst {worst:.1} ms, {corrections} corrections");
    assert!(worst < 20.0, "{worst}");
    assert!(
        corrections.abs() < 60,
        "a handful of corrections at most: {corrections}"
    );
}
