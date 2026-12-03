//! Real-time safety: no allocation on the audio thread, and the cost of a long feed.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop)]
mod common;
use common::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;
use studio_clean::*;
use studio_clean_metrics::*;

struct Counting;
thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ARMED.with(|a| {
            if a.get() {
                COUNT.with(|c| c.set(c.get() + 1));
            }
        });
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static A: Counting = Counting;

fn everything(role: Role) -> Settings {
    let mut s = Settings::preset(Preset::Microphone);
    s.room.on = true;
    s.feedback.on = true;
    if role == Role::Master {
        s.loudness.on = true;
        s.limiter.on = true;
    }
    s
}

#[test]
fn the_audio_thread_never_allocates() {
    let (x, _) = speech_like(RATE, 20.0, 1);
    for (role, chans) in [(Role::Feed, 1usize), (Role::Master, 1), (Role::Master, 2)] {
        let mut c = Cleanup::new(RATE, chans, role, everything(role));
        let mut a = x.clone();
        let mut b = x.clone();
        ARMED.with(|f| f.set(true));
        COUNT.with(|c| c.set(0));
        for (i, (ca, cb)) in a.chunks_mut(480).zip(b.chunks_mut(480)).enumerate() {
            if i == 300 {
                // control changes while running must not allocate either
                let mut s = everything(role);
                s.noise.strength = 0.9;
                s.bypass = true;
                c.set_settings(s);
                c.learn();
            }
            if i == 600 {
                c.set_frozen(true);
            }
            if chans == 1 {
                c.process(ca);
            } else {
                c.process_stereo(ca, cb);
            }
            let _ = c.status();
        }
        ARMED.with(|f| f.set(false));
        let n = COUNT.with(|c| c.get());
        assert_eq!(
            n, 0,
            "{role:?}/{chans}ch allocated {n} times while processing"
        );
    }
}

#[test]
fn ducker_and_masker_never_allocate() {
    let (a, _) = speech_like(RATE, 5.0, 3);
    let mut m = a.clone();
    let mut mic1 = a.clone();
    let mut mic2 = a.clone();
    let mut d = Ducker::new(RATE, 0.5);
    let mut k = Masker::new(RATE, 2, 0.5);
    ARMED.with(|f| f.set(true));
    COUNT.with(|c| c.set(0));
    d.process(&mut m, &a, true);
    k.process(&mut [&mut mic1, &mut mic2], true);
    ARMED.with(|f| f.set(false));
    assert_eq!(COUNT.with(|c| c.get()), 0);
}

/// A ten-minute feed through the full chain must cost well under 5 percent of one core.
/// The ratio (processing time over audio time) is asserted, not an absolute time, so the test
/// holds on a slow runner. CI runs this one in release mode.
#[test]
fn ten_minutes_of_audio_costs_under_five_percent_of_a_core() {
    let (chunk, _) = speech_like(RATE, 60.0, 5);
    let mut total = std::time::Duration::ZERO;
    let mut worst_ratio = 0.0f64;
    for (role, settings) in [
        (Role::Feed, everything(Role::Feed)),
        (Role::Master, everything(Role::Master)),
    ] {
        let mut c = Cleanup::new(RATE, 1, role, settings);
        let mut buf = chunk.clone();
        let start = Instant::now();
        for _ in 0..10 {
            buf.copy_from_slice(&chunk);
            for blk in buf.chunks_mut(480) {
                c.process(blk);
            }
        }
        let el = start.elapsed();
        total += el;
        let ratio = el.as_secs_f64() / 600.0;
        println!(
            "{role:?}: 600 s of audio in {el:?}: {:.2}% of a core",
            ratio * 100.0
        );
        worst_ratio = worst_ratio.max(ratio);
        assert!(all_finite(&buf));
    }
    let _ = total;
    // unoptimised builds are allowed ten times more; CI measures with --release
    let limit = if cfg!(debug_assertions) { 0.5 } else { 0.05 };
    assert!(
        worst_ratio < limit,
        "{:.1}% of a core, limit {:.0}%",
        worst_ratio * 100.0,
        limit * 100.0
    );
}
