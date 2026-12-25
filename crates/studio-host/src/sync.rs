//! Keeping sound and picture together when they reach the host at different times.
//!
//! A camera picture and a microphone's sound are made at the same moment and reach the host at
//! different ones: a picture has been through the camera's pipeline and the app's copy by the time
//! it arrives (tens of milliseconds); a microphone's sound arrives in buffers of a tenth of a
//! second, so its first sample is over 100 ms old when the buffer is complete, and then it waits in
//! the input's queue for the mixer, which takes it a block at a time. Both used to be stamped
//! when they arrived and the program was made of whatever had arrived, so the sound in the file
//! was about as many milliseconds behind the picture as the sound path is slower than the
//! picture's, by ear 50 to 100 ms late, and different on every phone, route and load.
//!
//! The model: **every source's content time is the time it was captured at, on the show clock, and
//! the program shows each camera picture, and mixes each microphone, at its capture time plus one
//! common latency L.** The shells say how old each picture and each buffer of sound is when they
//! hand it over (the capture times AVFoundation gives them, plus the input's own latency for the
//! sound); the host keeps the capture time of the sound at the head of each input's queue, and
//! measures how old the sound is when the mixer takes it (its age, smoothed). L is that age plus
//! the mixer's own plug-in latency: the sound cannot be younger, so the picture waits until it is
//! as old (a hold on the engine's pushed pictures). The file then holds a picture
//! stamped at its tick, showing what was captured L before, beside sound placed at its mix time,
//! captured L before: a flash and the beep that went with it are at the same time whatever each
//! took to arrive, and a change in the arrival time of either moves L, not the offset.
//!
//! A camera slower than the microphone is the other way round: its pictures cannot be shown
//! before they exist, so the sound waits for them (`delay_to`, silence put in front of the
//! input's queue the once its picture age is known to be larger by more than 10 ms).
//!
//! Without capture times (a source whose shell does not give them) nothing is held and nothing
//! changes: pictures and sound are stamped on arrival as before.

use std::collections::VecDeque;

/// Sample frames a second (the sound handed to the host is mono 48 kHz).
const RATE: i64 = 48_000;

/// A queued input is never allowed to hold more than this much sound (one second).
pub const QUEUE_MAX_FRAMES: usize = 48_000;

/// Capture times further apart than this from where the queue says the next sound should be are
/// a break (a route change), not clock jitter: the capture time of the queue is set again.
const BREAK_US: i64 = 40_000;

/// The smallest difference between what a picture and a sound need that is worth correcting.
pub const DELAY_STEP_US: u64 = 10_000;

/// A picture that arrives between ticks is shown at the next one: on average half a tick later
/// (the program runs at 30 or 60 pictures a second; 30 is assumed). A sound made to wait for a
/// slower camera waits this much more.
pub const TICK_WAIT_US: u64 = 16_667;

/// The longest latency the picture is made to wait: a microphone's whole buffer and a block.
pub const LATENCY_MAX_US: u64 = 400_000;

/// What the host knows of the capture time of the sound waiting in one input's queue.
#[derive(Debug, Clone, Default)]
pub struct InputClock {
    /// The capture time (show clock, microseconds) of the first sample in the queue, once sound
    /// with a capture time has arrived.
    head_us: Option<i64>,
    /// How old the sound was when the mixer took it, smoothed.
    age_us: Option<f64>,
}

fn frames_us(frames: usize) -> i64 {
    (frames as i64) * 1_000_000 / RATE
}

impl InputClock {
    /// Sound arrived: `mono` (48 kHz), whose first sample was captured `age_us` before `now_us`
    /// (the show clock at this call). Puts it behind what is queued in `q`, keeps at most
    /// [`QUEUE_MAX_FRAMES`] (the oldest go), and keeps the capture time of the queue's head.
    pub fn feed(&mut self, q: &mut VecDeque<f32>, mono: &[f32], now_us: i64, age_us: i64) {
        let before = q.len();
        let first = now_us - age_us.max(0);
        match self.head_us {
            Some(head) if before > 0 => {
                // Where the first of the new sound belongs if the sound is unbroken.
                let expected = head + frames_us(before);
                let diff = first - expected;
                if diff.abs() > BREAK_US {
                    self.head_us = Some(first - frames_us(before));
                } else {
                    // The two clocks differ by a few parts in ten thousand: follow slowly.
                    self.head_us = Some(head + diff / 50);
                }
            }
            _ => self.head_us = Some(first - frames_us(before)),
        }
        q.extend(mono.iter().copied());
        let extra = q.len().saturating_sub(QUEUE_MAX_FRAMES);
        if extra > 0 {
            q.drain(..extra);
            self.advance(extra);
        }
    }

    /// Sound without a capture time arrived (nothing is known of how old it is): the queue's
    /// capture time is no longer known.
    pub fn feed_untimed(&mut self, q: &mut VecDeque<f32>, mono: &[f32]) {
        self.head_us = None;
        self.age_us = None;
        q.extend(mono.iter().copied());
        let extra = q.len().saturating_sub(QUEUE_MAX_FRAMES);
        if extra > 0 {
            q.drain(..extra);
        }
    }

    fn advance(&mut self, frames: usize) {
        if let Some(h) = &mut self.head_us {
            *h += frames_us(frames);
        }
    }

    /// The mixer takes a block of `frames` sound frames whose first sample is at `block_us` on
    /// the show clock: what is queued (zeros after it when there is less), and the age of the
    /// sound is noted.
    pub fn take_block(&mut self, q: &mut VecDeque<f32>, frames: usize, block_us: i64) -> Vec<f32> {
        let n = q.len().min(frames);
        let mut b: Vec<f32> = q.drain(..n).collect();
        b.resize(frames, 0.0);
        if n > 0 {
            if let Some(head) = self.head_us {
                let age = (block_us - head).max(0) as f64;
                self.age_us = Some(match self.age_us {
                    None => age,
                    Some(a) => a + (age - a) * 0.05,
                });
            }
            self.advance(n);
        }
        b
    }

    /// Make this input's sound as old as `wanted_age_us` when it is mixed, by putting silence in
    /// front of what is queued, when it is now younger by more than [`DELAY_STEP_US`]. The picture
    /// of a camera slower than the microphone arrives later than the sound made with it; the
    /// picture cannot be shown before it exists, so the sound waits for it instead. Only ever
    /// longer (a gap is heard once, when it grows); the delay is dropped when the input is fed
    /// without capture times. Does nothing before the age is known.
    pub fn delay_to(&mut self, q: &mut VecDeque<f32>, wanted_age_us: u64) {
        let Some(age) = self.age_us else { return };
        let wanted = wanted_age_us.min(LATENCY_MAX_US) as f64;
        if wanted < age + DELAY_STEP_US as f64 {
            return;
        }
        let extra_us = (wanted - age) as i64;
        let frames = (extra_us * RATE / 1_000_000) as usize;
        let room = QUEUE_MAX_FRAMES.saturating_sub(q.len());
        let frames = frames.min(room);
        for _ in 0..frames {
            q.push_front(0.0);
        }
        if let Some(h) = &mut self.head_us {
            *h -= frames_us(frames);
        }
        self.age_us = Some(age + frames_us(frames) as f64);
    }

    /// How old this input's sound is when it is mixed (smoothed), once known.
    pub fn age_us(&self) -> Option<u64> {
        self.age_us.map(|a| a.round().max(0.0) as u64)
    }
}

/// The latency the pictures are made to wait: how old the oldest timed input's sound is when it
/// is mixed, plus what the mixer itself adds (plug-in latency), within [`LATENCY_MAX_US`]. 0 when
/// no input has capture times. (A picture older than that on arrival is shown as soon as it
/// can be, and the sound is made as old: [`InputClock::delay_to`].)
pub fn picture_latency_us<'a>(
    clocks: impl IntoIterator<Item = &'a InputClock>,
    mixer_latency_us: u64,
) -> u64 {
    clocks
        .into_iter()
        .filter_map(InputClock::age_us)
        .max()
        .map_or(0, |a| (a + mixer_latency_us).min(LATENCY_MAX_US))
}

/// How old a picture is when it reaches the host (smoothed), for [`picture_latency_us`] callers
/// that follow the cameras: 5% of the way to each new age.
pub fn smooth_picture_age(old_us: Option<u64>, new_us: u64) -> u64 {
    match old_us {
        None | Some(0) => new_us,
        Some(o) => (o as f64 + (new_us as f64 - o as f64) * 0.05).round() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Buffers of 4800 frames (100 ms) captured back to back, each reaching the host 130 ms
    /// after its first sample was captured, taken by the mixer 1600 frames at a time on the
    /// show clock: the age at the mix is what it was in arrival (130 ms) plus how long the sound
    /// waited in the queue, and it is steady.
    #[test]
    fn the_age_of_sound_at_the_mix_is_steady_and_measured() {
        let mut q = VecDeque::new();
        let mut c = InputClock::default();
        let mut next_block = 0i64; // show clock of the next block, µs
        let mut ages = Vec::new();
        for k in 0..60i64 {
            // buffer k covers [100k, 100k+100) ms; it arrives 100 ms later plus 30 ms of pipeline
            let arrive = k * 100_000 + 130_000;
            let samples = vec![0.1f32; 4800];
            // mix everything due up to the arrival first
            while next_block + 33_333 <= arrive {
                let _ = c.take_block(&mut q, 1600, next_block);
                next_block += 33_333;
            }
            c.feed(&mut q, &samples, arrive, 130_000);
            if let Some(a) = c.age_us() {
                ages.push(a);
            }
        }
        let late = &ages[30..];
        let (lo, hi) = (late.iter().min().unwrap(), late.iter().max().unwrap());
        assert!(hi - lo < 4_000, "the age wanders: {lo}..{hi} µs");
        // The first sample of a buffer was captured 100 ms (the buffer) before its last: the sound
        // is never mixed younger than that (the mix position runs a block or so behind arrival,
        // so it can be younger than the 130 ms it took to arrive).
        assert!(*lo >= 95_000, "{lo}");
    }

    #[test]
    fn sound_without_capture_times_has_no_age_and_no_latency() {
        let mut q = VecDeque::new();
        let mut c = InputClock::default();
        c.feed_untimed(&mut q, &[0.0; 4800]);
        let _ = c.take_block(&mut q, 1600, 0);
        assert_eq!(c.age_us(), None);
        assert_eq!(picture_latency_us([&c], 5_000), 0);
    }

    #[test]
    fn the_latency_is_the_oldest_input_plus_the_mixers_own_and_is_bounded() {
        let mut a = InputClock::default();
        let mut b = InputClock::default();
        a.age_us = Some(120_000.0);
        b.age_us = Some(80_000.0);
        assert_eq!(picture_latency_us([&a, &b], 10_000), 130_000);
        a.age_us = Some(900_000.0);
        assert_eq!(picture_latency_us([&a, &b], 0), LATENCY_MAX_US);
        assert_eq!(picture_latency_us([], 10_000), 0);
    }

    #[test]
    fn a_break_in_capture_time_sets_the_queue_time_again() {
        let mut q = VecDeque::new();
        let mut c = InputClock::default();
        c.feed(&mut q, &[0.0; 4800], 200_000, 100_000); // captured 100_000..200_000
        c.feed(&mut q, &[0.0; 4800], 300_000, 100_000); // contiguous
        assert_eq!(c.head_us, Some(100_000));
        // a route change: the next sound was captured 500 ms later than it should have been
        c.feed(&mut q, &[0.0; 4800], 900_000, 100_000);
        assert_eq!(c.head_us, Some(800_000 - frames_us(9_600)));
    }

    #[test]
    fn the_queue_keeps_a_second_and_its_capture_time_follows() {
        let mut q = VecDeque::new();
        let mut c = InputClock::default();
        // 1.5 s fed at once, captured 1.5 s before now = 2 s
        c.feed(&mut q, &vec![0.0; 72_000], 2_000_000, 1_500_000);
        assert_eq!(q.len(), QUEUE_MAX_FRAMES);
        // the first second kept is the last: captured from 1.0 s
        assert_eq!(c.head_us, Some(1_000_000));
    }
}
