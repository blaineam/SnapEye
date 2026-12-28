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

/// The owner's "Mic delay" trim, in milliseconds: how much later (positive) or earlier (negative)
/// the microphone is in the recording than the computed alignment puts it. 0 is the computed
/// alignment. The real phone's offset has never been measured, so the person can always move it.
pub const TRIM_MIN_MS: i32 = -300;
pub const TRIM_MAX_MS: i32 = 500;

/// How far past the longest age the model can explain (see [`InputClock::heal`]) the sound waiting
/// in an input may be before the surplus is let go.
pub const HEAL_SLACK_US: i64 = 60_000;

/// A mixer block, 1600 frames, in microseconds (the host's clock counts it floored).
const BLOCK_US: i64 = 33_334;

/// Sound fed without capture times waits at most this long (a quarter of a second, the same bound
/// the desktop capture keeps), so a stalled mixer never leaves it a second behind for good.
pub const UNTIMED_MAX_FRAMES: usize = 12_000;

/// At the start of a recording, sound fed without capture times is cut to this much (100 ms).
pub const UNTIMED_START_FRAMES: usize = 4_800;

/// What the host knows of the capture time of the sound waiting in one input's queue.
#[derive(Debug, Clone, Default)]
pub struct InputClock {
    /// The capture time (show clock, microseconds) of the first sample in the queue, once sound
    /// with a capture time has arrived.
    head_us: Option<i64>,
    /// How old the sound was when the mixer took it, smoothed.
    age_us: Option<f64>,
    /// "Mic delay" below zero: the sound is stamped this much older than it was said to be, so
    /// the pictures wait this much longer and the sound is earlier against them.
    advance_us: i64,
    /// "Mic delay" above zero: the sound waits in this line before it joins the input's queue
    /// (its length is the delay), and the pictures do not wait for it.
    line: VecDeque<f32>,
    /// The stamps of what is queued must be made again (the advance changed).
    rebase: bool,
    /// The last buffer's age as said by the shell and as used, and its length (for the diary).
    last: Option<(i64, i64, usize)>,
    /// All the stale sound let go so far, in frames (for the diary).
    shed_total: usize,
}

/// What a fresh measurement at the start of a recording found (for the diary).
#[derive(Debug, Clone, PartialEq)]
pub struct Remeasured {
    /// How old the sound at the head of the queue was before, µs (`None`: nothing queued or untimed).
    pub age_before_us: Option<u64>,
    /// How old it is now, µs.
    pub age_after_us: Option<u64>,
    /// Stale sound let go, ms.
    pub shed_ms: i64,
    /// Sound waiting now, ms.
    pub queue_ms: i64,
}

/// What the diary says of one input (every few seconds, with `-SNAPEYE_DIAG`).
#[derive(Debug, Clone, PartialEq)]
pub struct InputDiag {
    /// The newest buffer's age as the shell said it (µs), as used (after the buffer-length floor), and its length in ms.
    pub said_age_us: i64,
    pub used_age_us: i64,
    pub buffer_ms: i64,
    /// How old the sound is when mixed (smoothed), µs.
    pub age_at_mix_us: Option<u64>,
    /// The sound waiting in the queue, ms.
    pub queue_ms: i64,
    /// The trim in force: the stamp advance and the delay line, ms.
    pub advance_ms: i64,
    pub delay_ms: i64,
    /// All the stale sound let go since the input was first fed, ms.
    pub shed_ms: i64,
}

fn frames_us(frames: usize) -> i64 {
    (frames as i64) * 1_000_000 / RATE
}

impl InputClock {
    /// Sound arrived: `mono` (48 kHz), whose first sample was captured `age_us` before `now_us`
    /// (the show clock at this call). Puts it behind what is queued in `q`, keeps at most
    /// [`QUEUE_MAX_FRAMES`] (the oldest go), and keeps the capture time of the queue's head.
    pub fn feed(&mut self, q: &mut VecDeque<f32>, mono: &[f32], now_us: i64, age_us: i64) {
        // The whole buffer is here, so its last sample was captured before now: its first sample is
        // at least the buffer's length old, whatever the shell's time for it says (a time that is
        // the delivery time of the buffer, not its first sample's, would have put it 100 ms too young
        // and the sound 100 ms late against the pictures).
        let said = age_us;
        let used = age_us.max(0).max(frames_us(mono.len()));
        self.last = Some((said, used, mono.len()));
        let delayed;
        let mono = if self.line.is_empty() {
            mono
        } else {
            self.line.extend(mono.iter().copied());
            delayed = self.line.drain(..mono.len()).collect::<Vec<f32>>();
            &delayed[..]
        };
        let before = q.len();
        let first = now_us - used - self.advance_us;
        match self.head_us {
            Some(_) if self.rebase => {
                self.rebase = false;
                self.head_us = Some(first - frames_us(before));
            }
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
        self.last = None;
        q.extend(mono.iter().copied());
        let extra = q.len().saturating_sub(UNTIMED_MAX_FRAMES);
        if extra > 0 {
            q.drain(..extra);
            self.shed_total += extra;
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

    /// The longest age at the mix that the model explains for this input: the last buffer's own
    /// age and length, a block or two of waiting, and the person's advance.
    fn natural_age_us(&self) -> Option<i64> {
        let (_, used, len) = self.last?;
        Some(used + frames_us(len) + 2 * BLOCK_US + self.advance_us)
    }

    /// Let go of the sound that has been waiting longer than the model can explain. The mixer takes
    /// sound as fast as it arrives, so a queue that is deep stays that deep for ever: after the
    /// mixer's turns stopped for a while (opening a big video file takes the tick for seconds; a
    /// slow tick mixes three blocks of the five it owes and gives the rest up) the queue holds up
    /// to a second of sound that was captured long ago, and every later sound is mixed that much
    /// late, in every recording, against pictures that wait at most [`LATENCY_MAX_US`]. The sound
    /// that is older than the pictures are made to wait (`wanted_age_us`, from the cameras) or
    /// than the queue's own buffers explain (plus [`HEAL_SLACK_US`]) is dropped from the front, the
    /// age measured again from what is left, and the number of frames dropped is returned. Call it
    /// after the mixer's turn, with `block_us` the show-clock time of the next block. Does nothing
    /// for sound fed without capture times.
    pub fn heal(&mut self, q: &mut VecDeque<f32>, block_us: i64, wanted_age_us: u64) -> usize {
        self.shed(q, block_us, wanted_age_us, HEAL_SLACK_US)
    }

    fn shed(
        &mut self,
        q: &mut VecDeque<f32>,
        block_us: i64,
        wanted_age_us: u64,
        slack_us: i64,
    ) -> usize {
        let (Some(head), Some(natural)) = (self.head_us, self.natural_age_us()) else {
            return 0;
        };
        if q.is_empty() {
            return 0;
        }
        let allowed = (wanted_age_us as i64).max(natural);
        let age = block_us - head;
        if age <= allowed + slack_us {
            return 0;
        }
        let drop = (((age - allowed) * RATE / 1_000_000) as usize).min(q.len());
        q.drain(..drop);
        self.head_us = Some(head + frames_us(drop));
        self.age_us = Some((block_us - head - frames_us(drop)).max(0) as f64);
        self.shed_total += drop;
        drop
    }

    /// How old the sound at the head of the queue would be at `block_us` (for the diary).
    pub fn age_at(&self, q: &VecDeque<f32>, block_us: i64) -> Option<u64> {
        self.head_us
            .filter(|_| !q.is_empty())
            .map(|h| (block_us - h).max(0) as u64)
    }

    /// A recording starts: the alignment is measured again from what is here now, never carried
    /// over from before. Whatever sound is older than the model explains is let go (nothing is
    /// recorded from before the start, so nothing is lost), the smoothed age is taken afresh from
    /// the sound that is left, and sound fed without capture times is cut to
    /// [`UNTIMED_START_FRAMES`]. `block_us` is the show-clock time of the first block of the
    /// recording.
    pub fn remeasure(
        &mut self,
        q: &mut VecDeque<f32>,
        block_us: i64,
        wanted_age_us: u64,
    ) -> Remeasured {
        let age_before_us = self.age_at(q, block_us);
        let mut shed = self.shed(q, block_us, wanted_age_us, 0);
        if self.head_us.is_none() {
            let extra = q.len().saturating_sub(UNTIMED_START_FRAMES);
            q.drain(..extra);
            self.shed_total += extra;
            shed += extra;
        }
        self.age_us = match (self.head_us, q.is_empty()) {
            (Some(h), false) => Some((block_us - h).max(0) as f64),
            _ => None,
        };
        Remeasured {
            age_before_us,
            age_after_us: self.age_us(),
            shed_ms: frames_us(shed) / 1000,
            queue_ms: frames_us(q.len()) / 1000,
        }
    }

    /// How old this input's sound is when it is mixed (smoothed), once known.
    pub fn age_us(&self) -> Option<u64> {
        self.age_us.map(|a| a.round().max(0.0) as u64)
    }

    /// The person's "Mic delay" in milliseconds (clamped to [`TRIM_MIN_MS`], [`TRIM_MAX_MS`]):
    /// positive puts the sound later in the recording against the pictures (it waits in a line
    /// before the queue, and the pictures do not wait for it), negative earlier (the sound is
    /// stamped older, so the pictures wait longer). 0 is the computed alignment.
    pub fn set_trim_ms(&mut self, ms: i32) {
        let ms = ms.clamp(TRIM_MIN_MS, TRIM_MAX_MS);
        let advance = i64::from((-ms).max(0)) * 1000;
        if advance != self.advance_us {
            self.advance_us = advance;
            self.rebase = true;
        }
        let want = ms.max(0) as usize * (RATE as usize / 1000);
        match want.cmp(&self.line.len()) {
            std::cmp::Ordering::Greater => {
                for _ in 0..want - self.line.len() {
                    self.line.push_front(0.0);
                }
            }
            std::cmp::Ordering::Less => {
                let drop = self.line.len() - want;
                self.line.drain(..drop);
            }
            std::cmp::Ordering::Equal => {}
        }
    }

    /// The trim in force, in milliseconds (0 when none).
    pub fn trim_ms(&self) -> i32 {
        if self.advance_us > 0 {
            -((self.advance_us / 1000) as i32)
        } else {
            (frames_us(self.line.len()) / 1000) as i32
        }
    }

    /// How much older than said the sound is stamped, µs (the pictures may wait that long more).
    pub fn advance_us(&self) -> u64 {
        self.advance_us.max(0) as u64
    }

    /// What the diary says of this input, given how many frames wait in its queue.
    pub fn diag(&self, queued_frames: usize) -> Option<InputDiag> {
        let (said, used, len) = self.last?;
        Some(InputDiag {
            said_age_us: said,
            used_age_us: used,
            buffer_ms: frames_us(len) / 1000,
            age_at_mix_us: self.age_us(),
            queue_ms: frames_us(queued_frames) / 1000,
            advance_ms: self.advance_us / 1000,
            delay_ms: frames_us(self.line.len()) / 1000,
            shed_ms: frames_us(self.shed_total) / 1000,
        })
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
    let clocks: Vec<&InputClock> = clocks.into_iter().collect();
    // The person's advance ("Mic delay" below zero) is on top of the bound.
    let extra = clocks.iter().map(|c| c.advance_us()).max().unwrap_or(0);
    clocks
        .iter()
        .filter_map(|c| c.age_us())
        .max()
        .map_or(0, |a| (a + mixer_latency_us).min(LATENCY_MAX_US + extra))
}

/// The hold the program's pictures are given: the aligned latency while anything takes the
/// program (a recording, a stream, the virtual camera, NDI), none otherwise. The operator's own
/// view never uses it (the engine draws that from the newest pictures).
pub fn program_hold_us(latency_us: u64, program_taken: bool) -> u64 {
    if program_taken {
        latency_us
    } else {
        0
    }
}

/// How old the sound of an input must be when it is mixed for the pictures' sake: the cameras'
/// smoothed picture age (0: none known) and the wait for the next tick, less what the mixer itself
/// adds.
pub fn wanted_sound_age_us(smoothed_picture_age_us: u64, mixer_us: u64) -> u64 {
    match smoothed_picture_age_us {
        0 => 0,
        a => (a + TICK_WAIT_US).saturating_sub(mixer_us),
    }
}

/// How old a picture is when it reaches the host (smoothed), for [`picture_latency_us`] callers
/// that follow the cameras: 5% of the way to each new age.
pub fn smooth_picture_age(old_us: Option<u64>, new_us: u64) -> u64 {
    match old_us {
        None | Some(0) => new_us,
        Some(o) => (o as f64 + (new_us as f64 - o as f64) * 0.05).round() as u64,
    }
}

/// Fold the age of a picture that has just arrived into the smoothed picture age in `cell`. The
/// cell is shared with the tick thread, which takes it (`swap(0)`) when a recording starts so the
/// alignment is measured afresh: a read of the old value and a write of the new one as two steps
/// could put back, after that reset, a value smoothed from the age that was just thrown away. One
/// compare-and-swap loop never does: when the cell was taken in between, the fold is made again
/// from the empty cell.
pub fn fold_picture_age(cell: &std::sync::atomic::AtomicU64, new_us: u64) {
    fold_picture_age_with(cell, new_us, &mut || {});
}

/// [`fold_picture_age`], calling `between` after the old value is read and before the new one is
/// written (each time it is tried): the moment a reset can come in. For the tests.
#[doc(hidden)]
pub fn fold_picture_age_with(
    cell: &std::sync::atomic::AtomicU64,
    new_us: u64,
    between: &mut dyn FnMut(),
) {
    use std::sync::atomic::Ordering::Relaxed;
    let mut old = cell.load(Relaxed);
    loop {
        between();
        let new = smooth_picture_age(Some(old), new_us);
        match cell.compare_exchange_weak(old, new, Relaxed, Relaxed) {
            Ok(_) => return,
            Err(now) => old = now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_age_folded_while_a_recording_resets_it_is_not_put_back() {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        // The cell holds 100 ms; a picture 200 ms old is being folded in, and the tick thread
        // takes the cell (a recording starts) after the old value was read and before the new one
        // was written. The age that was thrown away must not come back smoothed into the new one:
        // the cell ends with the picture's own age.
        let cell = AtomicU64::new(100_000);
        let mut reset = false;
        fold_picture_age_with(&cell, 200_000, &mut || {
            if !reset {
                reset = true;
                assert_eq!(cell.swap(0, Relaxed), 100_000);
            }
        });
        assert_eq!(
            cell.load(Relaxed),
            200_000,
            "the age that was reset came back"
        );
        // And with no reset the fold smooths as before.
        let cell = AtomicU64::new(100_000);
        fold_picture_age(&cell, 200_000);
        assert_eq!(
            cell.load(Relaxed),
            smooth_picture_age(Some(100_000), 200_000)
        );
    }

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
    fn a_buffer_is_never_younger_than_its_own_length() {
        let mut q = VecDeque::new();
        let mut c = InputClock::default();
        // said to be 5 ms old, but 4800 frames (100 ms) of it are here: the first was captured 100 ms ago
        c.feed(&mut q, &[0.0; 4800], 1_000_000, 5_000);
        assert_eq!(c.head_us, Some(900_000));
        let d = c.diag(q.len()).unwrap();
        assert_eq!(
            (d.said_age_us, d.used_age_us, d.buffer_ms, d.queue_ms),
            (5_000, 100_000, 100, 100)
        );
        // older than its length is kept as said
        let mut c = InputClock::default();
        c.feed(&mut VecDeque::new(), &[0.0; 4800], 1_000_000, 130_000);
        assert_eq!(c.head_us, Some(870_000));
    }

    #[test]
    fn the_mic_delay_is_a_line_before_the_queue_or_an_older_stamp() {
        let mut q = VecDeque::new();
        let mut c = InputClock::default();
        c.set_trim_ms(100);
        assert_eq!(c.trim_ms(), 100);
        // 100 ms of silence first, the sound after it; the queue is no longer, the stamps unchanged
        c.feed(&mut q, &[1.0; 4800], 1_000_000, 100_000);
        assert_eq!(q.len(), 4800);
        assert!(q.iter().take(4800).all(|v| *v == 0.0));
        assert_eq!(c.head_us, Some(900_000));
        c.feed(&mut q, &[1.0; 4800], 1_100_000, 100_000);
        assert_eq!(q.iter().filter(|v| **v == 1.0).count(), 4800);
        c.set_trim_ms(0);
        assert_eq!(c.trim_ms(), 0);
        // below zero: stamped older, the pictures may wait that much longer
        c.set_trim_ms(-250);
        assert_eq!(c.trim_ms(), -250);
        assert_eq!(c.advance_us(), 250_000);
        let mut q = VecDeque::new();
        c.feed(&mut q, &[0.0; 4800], 2_000_000, 100_000);
        assert_eq!(c.head_us, Some(1_650_000));
        let _ = c.take_block(&mut q, 1600, 2_000_000);
        assert!(c.age_us().unwrap() >= 350_000);
        assert_eq!(picture_latency_us([&c], 0), c.age_us().unwrap());
        // out of range is clamped
        c.set_trim_ms(10_000);
        assert_eq!(c.trim_ms(), TRIM_MAX_MS);
        c.set_trim_ms(-10_000);
        assert_eq!(c.trim_ms(), TRIM_MIN_MS);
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

    /// A second of sound waits in the queue after the mixer's turns stopped; the model explains
    /// about 250 ms of it (a 100 ms buffer 120 ms old, a block or two of waiting).
    fn stalled() -> (VecDeque<f32>, InputClock) {
        let mut q = VecDeque::new();
        let mut c = InputClock::default();
        for k in 0..10 {
            // ten buffers, each handed over 20 ms after it was complete, 100 ms apart
            c.feed(&mut q, &[0.0; 4800], 1_000_000 + k * 100_000, 120_000);
        }
        (q, c)
    }

    #[test]
    fn sound_older_than_the_model_explains_is_let_go_from_the_front() {
        let (mut q, mut c) = stalled();
        assert_eq!(q.len(), QUEUE_MAX_FRAMES);
        // the next block is taken at 2.0 s; the head was captured at 0.88 s: 1.12 s old
        let shed = c.heal(&mut q, 2_000_000, 0);
        assert!(shed > 0);
        let age = c.age_at(&q, 2_000_000).unwrap();
        // what is left is what the model explains: 120 ms + 100 ms + two blocks
        assert!((age as i64 - 286_668).abs() < 2_000, "{age}");
        assert_eq!(c.age_us(), Some(age));
        // and a queue that is as it should be is left alone
        assert_eq!(c.heal(&mut q, 2_000_000, 0), 0);
    }

    #[test]
    fn the_pictures_age_is_kept_when_it_is_the_larger() {
        let (mut q, mut c) = stalled();
        // the cameras' pictures are 700 ms old when shown: the sound is made as old, not cut shorter
        let shed = c.heal(&mut q, 2_000_000, 700_000);
        let age = c.age_at(&q, 2_000_000).unwrap();
        assert!((age as i64 - 700_000).abs() < 2_000, "{age} after {shed}");
    }

    #[test]
    fn a_recording_start_measures_the_age_again_and_forgets_the_smoothed_one() {
        let (mut q, mut c) = stalled();
        c.age_us = Some(1_100_000.0);
        let r = c.remeasure(&mut q, 2_000_000, 0);
        assert!(r.shed_ms > 800, "{r:?}");
        assert_eq!(r.age_after_us, c.age_us());
        assert!(r.age_before_us.unwrap() > 1_000_000);
        assert!(
            (r.age_after_us.unwrap() as i64 - 286_668).abs() < 2_000,
            "{r:?}"
        );
        // an empty queue has no age to carry over
        let mut q = VecDeque::new();
        let r = c.remeasure(&mut q, 9_000_000, 0);
        assert_eq!((r.age_after_us, c.age_us()), (None, None));
    }

    #[test]
    fn sound_without_capture_times_is_bounded_and_cut_at_a_recording_start() {
        let mut q = VecDeque::new();
        let mut c = InputClock::default();
        c.feed_untimed(&mut q, &vec![0.0; 40_000]);
        assert_eq!(q.len(), UNTIMED_MAX_FRAMES);
        let r = c.remeasure(&mut q, 1_000_000, 0);
        assert_eq!(q.len(), UNTIMED_START_FRAMES);
        assert_eq!((r.age_after_us, r.queue_ms), (None, 100));
        assert_eq!(c.heal(&mut q, 2_000_000, 0), 0);
    }
}
