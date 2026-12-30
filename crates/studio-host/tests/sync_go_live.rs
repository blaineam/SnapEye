//! What the trim of stale sound (`InputClock::heal`) does while the program is sent live and nothing
//! is recording (Go Live, the virtual camera, NDI): the host mixes by the non-recording plan (three
//! blocks a turn, the rest given up) and heals after every turn, recording or not. The trim is
//! limited to what the model explains: it never touches sound that is no older than the pictures
//! are made to wait, and after a stretch of missed turns it takes only the surplus that stretch
//! added, never more than the stretch itself.
//!
//! Measured on a virtual clock with the input's queue and clock alone (the harness of
//! `sync_after_stall.rs` without the recorder): the sound at the head of the queue and how old it is
//! when the mixer takes it.

use std::collections::VecDeque;

use studio_host::audio_catch_up;
use studio_host::sync::{smooth_picture_age, wanted_sound_age_us, InputClock};

const RATE: u64 = 48_000;
const BLOCK: usize = 1600;
const PERIOD: u64 = 33_333;
/// The camera's picture reaches the host this long after it was captured; the sound's buffers are
/// 100 ms and complete 20 ms after their last sample was captured.
const CAM_US: u64 = 80_000;
const MIC_US: u64 = 20_000;

#[derive(Default)]
struct Outcome {
    /// Frames let go by the trim in all, and in the turns after the stall.
    shed_frames: usize,
    /// How old the sound was when the mixer took it, each block (µs).
    ages_us: Vec<(u64, u64)>,
    /// Frames the mixer took (sound that reached the output).
    mixed_frames: usize,
    fed_frames: usize,
}

/// Live for `end_us` with no recording; the host's turns do not come in `stall`.
fn live(end_us: u64, stall: Option<(u64, u64)>, healing: bool) -> Outcome {
    let mut clock = InputClock::default();
    let mut q: VecDeque<f32> = VecDeque::new();
    let mut audio_done = 0u64;
    let mut pic_age: Option<u64> = None;
    let mut out = Outcome::default();
    let (s0, s1) = stall.unwrap_or((u64::MAX, u64::MAX));
    let mut events: Vec<(u64, u8, bool, u64)> = Vec::new();
    for j in 0..(end_us / PERIOD + 2) {
        events.push((j * PERIOD + CAM_US, 0, false, j * PERIOD)); // a picture
        let at = (j + 1) * PERIOD;
        if !(at >= s0 && at < s1) {
            events.push((at, 1, true, 0)); // a turn
        }
    }
    for b in 0..(end_us / 100_000 + 1) {
        events.push(((b + 1) * 100_000 + MIC_US, 0, false, u64::MAX - b)); // a buffer
    }
    events.sort_by_key(|e| (e.0, e.1));
    for (t, _, is_turn, tag) in events {
        if t > end_us {
            break;
        }
        if !is_turn && tag >= u64::MAX - 100_000 {
            let samples = vec![0.1f32; 4800];
            clock.feed(&mut q, &samples, t as i64, (100_000 + MIC_US) as i64);
            out.fed_frames += 4800;
        } else if !is_turn {
            pic_age = Some(smooth_picture_age(pic_age, CAM_US));
        } else {
            let target = t * 48 / 1000;
            let plan = audio_catch_up(audio_done, target, false);
            for _ in 0..plan.run {
                let block_us = (audio_done * 1000 / 48) as i64;
                clock.delay_to(&mut q, wanted_sound_age_us(pic_age.unwrap_or(0), 0));
                let had = q.len();
                let _ = clock.take_block(&mut q, BLOCK, block_us);
                out.mixed_frames += had - q.len();
                if let Some(a) = clock.age_us() {
                    out.ages_us.push((t, a));
                }
                audio_done += BLOCK as u64;
            }
            audio_done += plan.skip;
            if healing {
                let wanted = wanted_sound_age_us(pic_age.unwrap_or(0), 0);
                out.shed_frames += clock.heal(&mut q, (audio_done * 1000 / 48) as i64, wanted);
            }
        }
    }
    out
}

#[test]
fn live_with_no_stall_the_trim_lets_go_of_nothing() {
    let o = live(20_000_000, None, true);
    assert_eq!(
        o.shed_frames, 0,
        "sound that the model explains was thrown away while live"
    );
    // every sample fed (but what still waits in the queue) was mixed
    assert!(
        o.fed_frames - o.mixed_frames <= 9_600,
        "fed {} mixed {}",
        o.fed_frames,
        o.mixed_frames
    );
}

#[test]
fn live_after_missed_turns_the_trim_takes_the_surplus_and_no_more() {
    let stall = (5_000_000u64, 7_000_000u64);
    let healed = live(15_000_000, Some(stall), true);
    let unhealed = live(15_000_000, Some(stall), false);
    // before the stall, both mix the sound at the age the model explains
    let steady = |o: &Outcome| {
        o.ages_us
            .iter()
            .filter(|(t, _)| *t > 3_000_000 && *t < stall.0)
            .map(|(_, a)| *a)
            .max()
            .unwrap()
    };
    let before = steady(&healed);
    assert_eq!(before, steady(&unhealed), "the stall has not come yet");
    // The surplus is what the stall put into the queue, one second at most (the queue's bound), so
    // the trim cannot be more than the stall's own length, and the sound after it is back where it was.
    let stall_len_frames = ((stall.1 - stall.0) * RATE / 1_000_000) as usize;
    assert!(
        healed.shed_frames <= stall_len_frames,
        "the trim took {} frames, more than the stall made late ({stall_len_frames})",
        healed.shed_frames
    );
    assert!(
        healed.shed_frames > 0,
        "a second of old sound was left in the queue"
    );
    // What the model explains (`InputClock::natural_age_us`, the longest age at the mix that the
    // queue's own buffers account for): the newest buffer's age as used (its own length at least:
    // 120 ms here), the buffer's length (100 ms) and two blocks of waiting, plus the slack the trim
    // allows. Sound older than that is the stall's surplus and goes; sound younger stays. The
    // pictures are held as long as the sound's age at the mix while the program is sent
    // (`program_hold_us`), so the sound that stays is still with its picture.
    let explained = 120_000 + 100_000 + 2 * 33_334 + studio_host::sync::HEAL_SLACK_US as u64;
    let after = healed
        .ages_us
        .iter()
        .filter(|(t, _)| *t > 9_000_000)
        .map(|(_, a)| *a)
        .max()
        .unwrap();
    assert!(
        after <= explained + 20_000,
        "after the stall the sound is mixed {after} us old, more than the {explained} us the model explains"
    );
    // and not trimmed below what the pictures need: the sound is never younger than before
    let youngest = healed
        .ages_us
        .iter()
        .filter(|(t, _)| *t > 9_000_000)
        .map(|(_, a)| *a)
        .min()
        .unwrap();
    assert!(
        youngest + 40_000 >= before,
        "the sound was trimmed to {youngest} us, below the {before} us the pictures wait for"
    );
    // without the trim the queue stays deep for good (what the trim is for)
    let stale = unhealed
        .ages_us
        .iter()
        .filter(|(t, _)| *t > 9_000_000)
        .map(|(_, a)| *a)
        .max()
        .unwrap();
    assert!(
        stale > explained + 300_000,
        "expected the old queue to stay behind without the trim, got {stale} us"
    );
}
