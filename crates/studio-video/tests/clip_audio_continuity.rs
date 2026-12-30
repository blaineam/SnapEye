//! A clip's sound as the audio thread pulls it: a short block at a time, on the engine's clock, while
//! the decoder fills the window on its own thread. A block that comes back short is a hole of silence in
//! the program (heard as static or crackle); this proves none does, whatever the decoder's speed, the
//! chunk size or the layout of the file's own sound.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use studio_core::audio_track::ClipAudioSource;
use studio_video::clip::{AudioDecoder, ClipAudio};

/// The tests of this file share the processor (one of them keeps every core busy on purpose), so they run one at a time:
/// a test that starved another's decoder would be measuring the test machine, not the clip.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A steady tone as the decoders deliver it (48 kHz stereo interleaved), in `chunk`-frame pieces, each
/// taking `cost` to "decode".
struct ToneDecoder {
    at: u64,
    total: u64,
    chunk: u64,
    cost: Duration,
    freq: f64,
    mono_source: bool,
}

impl ToneDecoder {
    fn value(&self, frame: u64) -> f32 {
        (0.5 * (2.0 * std::f64::consts::PI * self.freq * frame as f64 / 48_000.0).sin()) as f32
    }
}

impl AudioDecoder for ToneDecoder {
    fn seek(&mut self, frame: u64) {
        self.at = frame;
    }
    fn next(&mut self) -> Option<Vec<f32>> {
        if self.at >= self.total {
            return None;
        }
        std::thread::sleep(self.cost);
        let n = self.chunk.min(self.total - self.at);
        let mut v = Vec::with_capacity(n as usize * 2);
        for i in 0..n {
            let s = self.value(self.at + i);
            v.push(s);
            // A mono file reaches the engine as the same sound on both sides.
            v.push(if self.mono_source { s } else { -s });
        }
        self.at += n;
        Some(v)
    }
}

/// Pull the sound the way the clip player does (64 frames at the playhead, the playhead moves on
/// whatever came back) for `secs` of clip, one block of 1600 frames every `block_gap`, with `noise`
/// threads taking the processor meanwhile. Returns (short reads, the samples read).
fn pull(dec: ToneDecoder, secs: u64, block_gap: Duration, noise: usize) -> (usize, Vec<f32>) {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let frames = secs * 48_000;
    let mut clip = ClipAudio::new(Box::new(dec), frames);
    let stop = Arc::new(AtomicBool::new(false));
    let burners: Vec<_> = (0..noise)
        .map(|_| {
            let s = stop.clone();
            std::thread::spawn(move || {
                let mut x = 1u64;
                while !s.load(Ordering::Relaxed) {
                    x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                    std::hint::black_box(x);
                }
            })
        })
        .collect();
    // The engine does not start the sound before the decoder has something ready.
    assert!(
        clip.wait_ready(48_000, 5_000),
        "the decoder never got ahead"
    );
    let mut out = Vec::with_capacity(frames as usize * 2);
    let mut short = 0;
    let mut pos = 0u64;
    let mut buf = [0f32; 128];
    while pos < frames {
        let block_end = (pos + 1600).min(frames);
        let started = Instant::now();
        while pos < block_end {
            let n = 64.min((block_end - pos) as usize);
            let got = clip.read(pos, &mut buf[..n * 2]);
            if got < n {
                short += 1;
                buf[got * 2..n * 2].fill(0.0);
            }
            out.extend_from_slice(&buf[..n * 2]);
            pos += n as u64;
        }
        let spent = started.elapsed();
        if spent < block_gap {
            std::thread::sleep(block_gap - spent);
        }
    }
    stop.store(true, Ordering::Relaxed);
    for b in burners {
        let _ = b.join();
    }
    (short, out)
}

fn assert_clean_tone(out: &[f32], freq: f64, what: &str) {
    let frames = out.len() / 2;
    let mut zero_run = 0usize;
    let mut worst_run = 0usize;
    let mut worst_err = 0f64;
    for f in 0..frames {
        let want = 0.5 * (2.0 * std::f64::consts::PI * freq * f as f64 / 48_000.0).sin();
        let l = f64::from(out[f * 2]);
        worst_err = worst_err.max((l - want).abs());
        if out[f * 2] == 0.0 {
            zero_run += 1;
            worst_run = worst_run.max(zero_run);
        } else {
            zero_run = 0;
        }
    }
    // A sine passes through zero, never staying there more than a sample or two.
    assert!(worst_run <= 3, "{what}: a run of {worst_run} silent frames");
    assert!(worst_err < 1e-4, "{what}: the tone is wrong by {worst_err}");
}

fn tone(chunk: u64, cost_ms: u64, mono: bool) -> ToneDecoder {
    ToneDecoder {
        at: 0,
        total: 12 * 48_000,
        chunk,
        cost: Duration::from_millis(cost_ms),
        freq: 440.0,
        mono_source: mono,
    }
}

#[test]
fn a_clip_read_in_short_blocks_has_no_holes_with_a_decoder_a_little_slower_than_the_chunk() {
    // 50 ms chunks that take 5 ms to make: ten times faster than playing, as a phone decodes AAC.
    // The reader takes a block of 1600 frames (33 ms of sound) every 20 ms, 1.7 times faster than
    // playing. A sleep of 5 ms lasts 15.6 ms on a Windows timer, which makes the decoder 3.2 times
    // faster than playing there (10x elsewhere): it still stays ahead of this reader, as it would not
    // of one that took a block every 10 ms (that was 3.3x, and the decoder lost the race on Windows).
    let (short, out) = pull(tone(2_400, 5, false), 6, Duration::from_millis(20), 0);
    assert_eq!(short, 0, "{short} blocks came back short");
    assert_clean_tone(&out, 440.0, "slow decoder");
}

#[test]
fn a_clip_read_in_short_blocks_has_no_holes_while_other_threads_take_the_processor() {
    // Fewer cores than busy threads: the decoder is descheduled while it holds the window. The
    // reader plays at the speed of playing (a block of 33 ms of sound every 33 ms), which is what the
    // audio thread does: a reader 6.6x faster than playing (5 ms a block) outran a decoder whose
    // 2 ms sleeps last 15.6 ms on a Windows timer and never get the processor back for longer under
    // this load (3.2x playing speed at best), and every block came back short. That measured the
    // test machine, not the clip: no clip can play faster than its decoder makes sound.
    let busy = std::thread::available_parallelism().map_or(4, |n| n.get()) * 2;
    let (short, out) = pull(tone(2_400, 2, true), 6, Duration::from_millis(33), busy);
    assert_eq!(short, 0, "{short} blocks came back short under load");
    assert_clean_tone(&out, 440.0, "under load");
}

#[test]
fn small_decoder_chunks_of_any_size_play_clean() {
    // The decoder is not slowed by a sleep here: what is tested is the chunk size, and a sleep of
    // 1 ms that a loaded runner stretches to several made a 480-frame chunk slower than the reader
    // (which takes 1600 frames every 5 ms, 6.6 times faster than playing), a hole the clip cannot
    // fill however it is built. The slow decoders are the other tests'.
    for chunk in [480u64, 1_024, 1_152, 2_400, 4_096] {
        let (short, out) = pull(tone(chunk, 0, false), 4, Duration::from_millis(5), 0);
        assert_eq!(short, 0, "chunk {chunk}: {short} short blocks");
        assert_clean_tone(&out, 440.0, &format!("chunk {chunk}"));
    }
}

#[test]
fn the_render_tick_goes_to_the_decoders_lock_about_once_a_block_not_once_a_piece() {
    // The player reads 64 frames at a time, 25 times in a block of 1600. Each read used to take the
    // window's lock and wait up to 2 ms for it, on the engine's render tick (worst 50 ms a block).
    // Now the sound is taken a block or two at a time into a private copy and the pieces are read
    // from that, so the tick goes to the lock about once per block. Counted, not timed: the decoder
    // has finished (the whole clip is in the window) so nothing here depends on its speed.
    let frames = 57_600u64; // 1.2 s: 36 blocks
    let mut clip = ClipAudio::new(
        Box::new(ToneDecoder {
            at: 0,
            total: frames,
            chunk: 2_400,
            cost: Duration::ZERO,
            freq: 440.0,
            mono_source: false,
        }),
        frames,
    );
    assert!(clip.wait_ready(frames as usize, 10_000), "decoding ended");
    let (before, _) = clip.lock_stats();
    let mut out = Vec::new();
    let mut buf = [0f32; 128];
    let mut pos = 0u64;
    while pos < frames {
        let n = 64.min((frames - pos) as usize);
        let got = clip.read(pos, &mut buf[..n * 2]);
        assert_eq!(got, n, "a short read at {pos}");
        out.extend_from_slice(&buf[..n * 2]);
        pos += n as u64;
    }
    let (after, _) = clip.lock_stats();
    let blocks = frames / 1600;
    assert!(
        after - before <= blocks + 4,
        "{} trips to the decoder's lock for {blocks} blocks (25 a block before)",
        after - before
    );
    assert_clean_tone(&out, 440.0, "private copy");
}
