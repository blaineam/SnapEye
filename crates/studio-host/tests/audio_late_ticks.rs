//! A recording's sound must not depend on how fast the picture is. The host mixes on the show clock, one 1600-frame block per
//! 33.3 ms; when a turn is late (4K at a heavy rate, an encoder that blocks) it owes the blocks it missed. These tests run the
//! host's own catch-up plan against the real mixer engine and a recording sink, with turns 150 ms apart (like the 9.6 pictures a
//! second measured on the phone), and look for runs of exact silence in the recorded program sound.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use studio_audio::mixer::{Bus, Channel};
use studio_audio::track::{AudioSink, MemoryAudio};
use studio_audio_rt::engine::Engine;
use studio_host::audio_catch_up;

const RATE: u32 = 48_000;
const BLOCK: usize = 1600;

#[derive(Clone)]
struct Clock {
    base: Instant,
    offset: Arc<Mutex<Duration>>,
}

impl Clock {
    fn advance(&self, d: Duration) {
        *self.offset.lock().unwrap() += d;
    }
}

/// Longest run of exact zeros (in frames) in the program's left side, after the sound has begun and before its last 50 ms.
fn longest_dead_run(samples: &[f32]) -> usize {
    let l: Vec<f32> = samples.chunks(2).map(|f| f[0]).collect();
    let cut = RATE as usize / 20;
    let (mut best, mut run) = (0, 0);
    // the lead-in before the first mixed block (start of the take) is not a gap in the sound
    let first = l.iter().position(|v| *v != 0.0).unwrap_or(0);
    for &v in &l[first.max(cut)..l.len() - cut] {
        if v == 0.0 {
            run += 1;
            if run > best {
                best = run;
            }
        } else {
            run = 0;
        }
    }
    best
}

/// `turn_ms` between turns for `seconds`; `legacy` = the old policy (three blocks a turn, wall-clock placement).
fn record(turn_ms: u64, seconds: u64, legacy: bool) -> (Vec<f32>, usize, u64) {
    let mut e = Engine::new(
        RATE,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    );
    e.mixer().bus_mut("program").unwrap().soft_clip_knee = None;
    let clock = Clock {
        base: Instant::now(),
        offset: Arc::default(),
    };
    let c = clock.clone();
    e.set_audio_clock(move || c.base + *c.offset.lock().unwrap());
    let program = MemoryAudio::default();
    let mut isos: BTreeMap<String, Box<dyn AudioSink>> = BTreeMap::new();
    isos.insert("mic1".into(), Box::new(MemoryAudio::default()));
    e.start_audio_recording(Some(Box::new(program.clone())), isos, clock.base);
    let (mut done, mut at_frame) = (0u64, 0usize);
    let mut now_us = 0u64;
    while now_us < seconds * 1_000_000 {
        now_us += turn_ms * 1000;
        clock.advance(Duration::from_millis(turn_ms));
        let target = now_us * 48 / 1000;
        let plan = if legacy {
            let due = target.saturating_sub(done) / 1600;
            let run = due.min(3);
            studio_host::AudioPlan {
                run,
                skip: (due - run) * 1600,
            }
        } else {
            audio_catch_up(done, target, true)
        };
        for _ in 0..plan.run {
            let x: Vec<f32> = (0..BLOCK)
                .map(|i| {
                    0.4 * (((at_frame + i) as f32) * 2.0 * std::f32::consts::PI * 440.0
                        / RATE as f32)
                        .sin()
                        + 0.01
                })
                .collect();
            at_frame += BLOCK;
            if legacy {
                e.process(&[("mic1", &x)], BLOCK);
            } else {
                e.process_follow(&[("mic1", &x)], BLOCK, target.saturating_sub(done));
            }
            done += 1600;
        }
        if plan.skip > 0 {
            done += plan.skip;
            e.skip_audio_frames(plan.skip);
        }
    }
    e.stop_audio_recording().unwrap();
    let s = program.samples();
    let dead = longest_dead_run(&s);
    (s, dead, now_us)
}

#[test]
fn legacy_policy_leaves_silent_gaps_when_turns_are_late() {
    // documents the measured fault: turns 150 ms apart (0.1 s of audio per turn, three blocks) drop sound and reset to the wall clock
    let (_, dead, _) = record(150, 10, true);
    assert!(
        dead > 480,
        "the old policy was expected to leave a silent gap, longest {dead} frames"
    );
}

#[test]
fn late_turns_do_not_put_silence_in_the_recorded_sound() {
    for turn_ms in [33u64, 100, 150, 208, 500, 1000] {
        let (s, dead, end_us) = record(turn_ms, 10, false);
        assert!(
            dead < 8,
            "turns {turn_ms} ms apart: longest silent run {dead} frames"
        );
        // and the sound is the length of the take, not shortened by gaps being dropped
        let frames = s.len() / 2;
        let want = (end_us * u64::from(RATE) / 1_000_000) as usize;
        assert!(
            frames.abs_diff(want) <= 2 * BLOCK,
            "turns {turn_ms} ms: {frames} frames, wanted about {want}"
        );
    }
}

#[test]
fn catch_up_plan_is_bounded_and_owes_nothing_when_on_time() {
    assert_eq!(
        audio_catch_up(0, 1599, true),
        studio_host::AudioPlan { run: 0, skip: 0 }
    );
    assert_eq!(
        audio_catch_up(0, 1600, true),
        studio_host::AudioPlan { run: 1, skip: 0 }
    );
    assert_eq!(audio_catch_up(0, 1600 * 10, true).run, 10);
    // far behind while recording: two seconds mixed, the rest given up and counted
    let p = audio_catch_up(0, 1600 * 100, true);
    assert_eq!((p.run, p.skip), (60, 40 * 1600));
    // not recording: three blocks, as before
    let p = audio_catch_up(0, 1600 * 10, false);
    assert_eq!((p.run, p.skip), (3, 7 * 1600));
}
