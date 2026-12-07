//! The replay buffer ("save the last N seconds"): logic that is the same on every OS.
//!
//! The picture is kept as a ring of short, independently decodable pieces (each starts with a
//! key frame), so the oldest can be thrown away without re-encoding and the newest N seconds
//! can be joined into one file. The sound is kept as raw PCM (a few megabytes for half a
//! minute) and encoded once when saving, so there is no audible seam where the pieces meet.
//! Both are indexed by the same recording clock, in 100 ns ticks since recording began.

use crate::{audio::RATE, Result};
use std::{collections::VecDeque, path::Path, time::Duration};

/// How long each stored piece of picture is. A save is never shorter than asked and at most this
/// much longer, because the cut has to fall on a key frame.
pub const SEGMENT_SECONDS: u32 = 2;
pub const DEFAULT_SECONDS: u32 = 30;
pub const MIN_SECONDS: u32 = 5;
pub const MAX_SECONDS: u32 = 600;
/// The most compressed picture kept, however long the buffer: protects memory at high bitrates.
pub const MAX_BUFFER_BYTES: usize = 768 * 1024 * 1024;

const TICKS_PER_SECOND: i64 = 10_000_000;

/// Keep a requested length within what the buffer supports.
pub fn clamp_seconds(seconds: u32) -> u32 {
    seconds.clamp(MIN_SECONDS, MAX_SECONDS)
}

/// Frames in one stored piece at this frame rate.
pub fn segment_ticks(fps: u32) -> u64 {
    u64::from(fps.max(1)) * u64::from(SEGMENT_SECONDS)
}

/// One stored piece of picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment<T> {
    /// When it starts, in 100 ns ticks since recording began.
    pub origin: i64,
    /// How long it lasts, in 100 ns ticks.
    pub duration: i64,
    /// Compressed size, for the memory limit.
    pub bytes: usize,
    pub data: T,
}

impl<T> Segment<T> {
    pub fn end(&self) -> i64 {
        self.origin + self.duration
    }
}

/// The newest pieces, oldest first, holding at least `keep` seconds (and at most one piece more).
#[derive(Debug)]
pub struct SegmentRing<T> {
    segments: VecDeque<Segment<T>>,
    keep: i64,
    max_bytes: usize,
    total: i64,
    total_bytes: usize,
}

impl<T> SegmentRing<T> {
    pub fn new(keep_seconds: u32, max_bytes: usize) -> Self {
        Self {
            segments: VecDeque::new(),
            keep: i64::from(keep_seconds) * TICKS_PER_SECOND,
            max_bytes,
            total: 0,
            total_bytes: 0,
        }
    }

    /// Add a finished piece and forget what is no longer needed. Pieces are finished on their own
    /// threads, so a short one can arrive before the longer one recorded ahead of it: each goes in
    /// by the time it starts, not by when it arrives.
    pub fn push(&mut self, segment: Segment<T>) {
        self.total += segment.duration;
        self.total_bytes += segment.bytes;
        let at = self
            .segments
            .iter()
            .rposition(|s| s.origin <= segment.origin)
            .map_or(0, |i| i + 1);
        self.segments.insert(at, segment);
        // Drop the oldest while the rest still covers the wanted length.
        while self.segments.len() > 1
            && self
                .segments
                .front()
                .is_some_and(|f| self.total - f.duration >= self.keep)
        {
            self.pop_oldest();
        }
        // Memory wins over length: keep at least the newest piece.
        while self.segments.len() > 1 && self.total_bytes > self.max_bytes {
            self.pop_oldest();
        }
    }

    fn pop_oldest(&mut self) {
        if let Some(f) = self.segments.pop_front() {
            self.total -= f.duration;
            self.total_bytes -= f.bytes;
        }
    }

    /// The fewest newest pieces that together last at least `seconds`, oldest first (all of them
    /// if there is less than that). Cutting on whole pieces keeps every start on a key frame.
    pub fn select(&self, seconds: u32) -> Vec<&Segment<T>> {
        let want = i64::from(seconds) * TICKS_PER_SECOND;
        let mut got = 0;
        let mut out: Vec<&Segment<T>> = Vec::new();
        for s in self.segments.iter().rev() {
            if got >= want {
                break;
            }
            got += s.duration;
            out.push(s);
        }
        out.reverse();
        out
    }

    /// How much is held.
    pub fn buffered(&self) -> Duration {
        Duration::from_nanos((self.total.max(0) as u64) * 100)
    }

    pub fn bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn len(&self) -> usize {
        self.segments.len()
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Start of the oldest piece held.
    pub fn oldest_origin(&self) -> Option<i64> {
        self.segments.front().map(|s| s.origin)
    }
}

/// Raw sound for one audio track, as 16-bit stereo PCM on the recording clock.
#[derive(Debug, Default)]
pub struct PcmTrack {
    bytes: VecDeque<u8>,
    /// Frame (one sample for each channel) at which the first held byte sits.
    first_frame: i64,
}

const FRAME_BYTES: usize = 4; // 16-bit stereo

fn frame_at(ticks: i64) -> i64 {
    ticks * i64::from(RATE) / TICKS_PER_SECOND
}

impl PcmTrack {
    fn end_frame(&self) -> i64 {
        self.first_frame + (self.bytes.len() / FRAME_BYTES) as i64
    }

    /// A block whose first frame belongs at `pts` ticks. A gap is filled with silence and an
    /// overlap with what is already held is skipped, so the track stays one steady stream.
    pub fn push(&mut self, pts: i64, pcm: &[u8]) {
        let frame = frame_at(pts);
        if self.bytes.is_empty() {
            self.first_frame = frame;
        }
        let end = self.end_frame();
        if frame > end {
            self.bytes.extend(std::iter::repeat_n(
                0u8,
                (frame - end) as usize * FRAME_BYTES,
            ));
        }
        let skip = (end - frame).max(0) as usize * FRAME_BYTES;
        if skip < pcm.len() {
            self.bytes.extend(&pcm[skip..]);
        }
    }

    /// Forget sound before `ticks`.
    pub fn drop_before(&mut self, ticks: i64) {
        let cut =
            (frame_at(ticks) - self.first_frame).clamp(0, (self.bytes.len() / FRAME_BYTES) as i64);
        self.bytes.drain(..cut as usize * FRAME_BYTES);
        self.first_frame += cut;
    }

    /// Exactly the sound from `from` to `to` ticks; silence where nothing is held.
    pub fn slice(&self, from: i64, to: i64) -> Vec<u8> {
        let (a, b) = (frame_at(from), frame_at(to));
        let mut out = Vec::with_capacity((b - a).max(0) as usize * FRAME_BYTES);
        for f in a..b {
            let i = f - self.first_frame;
            if i >= 0 && (i as usize + 1) * FRAME_BYTES <= self.bytes.len() {
                let at = i as usize * FRAME_BYTES;
                out.extend(self.bytes.range(at..at + FRAME_BYTES));
            } else {
                out.extend_from_slice(&[0; FRAME_BYTES]);
            }
        }
        out
    }

    pub fn len_bytes(&self) -> usize {
        self.bytes.len()
    }
}

/// Add two blocks of 16-bit stereo PCM sample by sample, clipping instead of wrapping. Used when
/// two sound tracks have to share one because the file format only takes one.
pub fn mix_pcm16(a: &[u8], b: &[u8]) -> Vec<u8> {
    let n = a.len().max(b.len()) & !1;
    let sample = |x: &[u8], i: usize| {
        x.get(i..i + 2)
            .map_or(0i32, |p| i32::from(i16::from_le_bytes([p[0], p[1]])))
    };
    (0..n)
        .step_by(2)
        .flat_map(|i| {
            let v = (sample(a, i) + sample(b, i)).clamp(-32768, 32767) as i16;
            v.to_le_bytes()
        })
        .collect()
}

impl PcmTrack {
    /// Where the sound held ends, in ticks.
    pub fn end_ticks(&self) -> i64 {
        self.end_frame() * TICKS_PER_SECOND / i64::from(RATE)
    }
}

/// What a finished save looks like.
#[derive(Debug, Clone)]
pub struct ReplaySummary {
    pub path: std::path::PathBuf,
    /// Length of the picture in the file.
    pub duration: Duration,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub segments: usize,
    /// What each audio track holds, in file order.
    pub audio_tracks: Vec<String>,
    pub warnings: Vec<String>,
}

/// A replay buffer that is running: the screen is being kept, and can be saved at any time.
pub trait ReplayBuffer: Send {
    /// Write the last `seconds` (default: the length the buffer was started with) to `path`
    /// (an `.mp4`). Recording carries on.
    fn save(&self, path: &Path, seconds: Option<u32>) -> Result<ReplaySummary>;
    /// How much is held right now.
    fn buffered(&self) -> Duration;
    /// Stop keeping the screen and free the memory.
    fn stop(self: Box<Self>);
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = TICKS_PER_SECOND;

    fn seg(origin_s: i64, dur_s: i64, bytes: usize) -> Segment<u32> {
        Segment {
            origin: origin_s * S,
            duration: dur_s * S,
            bytes,
            data: origin_s as u32,
        }
    }

    fn ring_of(keep: u32, count: i64) -> SegmentRing<u32> {
        let mut r = SegmentRing::new(keep, usize::MAX);
        for i in 0..count {
            r.push(seg(i * 2, 2, 100));
        }
        r
    }

    #[test]
    fn keeps_at_least_the_wanted_length_and_at_most_one_piece_more() {
        let r = ring_of(30, 100); // 200 s recorded, 30 s kept
        let held = r.buffered().as_secs();
        assert!((30..32).contains(&held), "{held}");
        assert_eq!(r.len(), 15);
        assert_eq!(r.oldest_origin(), Some(170 * S));
    }

    #[test]
    fn grows_until_the_wanted_length_is_reached() {
        let r = ring_of(30, 5);
        assert_eq!(r.buffered().as_secs(), 10);
        assert_eq!(r.len(), 5, "nothing is thrown away before it is old enough");
    }

    #[test]
    fn a_short_piece_that_finishes_first_does_not_displace_the_one_before_it() {
        // A save just after a regular cut: the one-frame piece is encoded before the full one.
        let mut r = ring_of(6, 2);
        r.push(Segment {
            origin: 6 * S,
            duration: S / 60,
            bytes: 1,
            data: 6,
        });
        r.push(seg(4, 2, 100));
        let picked = r.select(6);
        let origins: Vec<u32> = picked.iter().map(|s| s.data).collect();
        assert_eq!(origins, [0, 2, 4, 6]);
        assert!(
            picked.windows(2).all(|w| w[0].end() == w[1].origin),
            "the saved pieces follow each other with no gap"
        );
    }

    #[test]
    fn selects_the_fewest_newest_pieces_covering_the_request() {
        let r = ring_of(60, 100);
        for want in [5, 10, 11, 30, 59] {
            let picked = r.select(want);
            let total: i64 = picked.iter().map(|s| s.duration).sum::<i64>() / S;
            assert!(total >= i64::from(want), "{want}: got {total}");
            assert!(
                total < i64::from(want) + i64::from(SEGMENT_SECONDS),
                "{want}: got {total}"
            );
            // contiguous, oldest first, ending at the newest piece
            assert!(picked.windows(2).all(|w| w[0].end() == w[1].origin));
            assert_eq!(picked.last().map(|s| s.end()), Some(200 * S));
        }
    }

    #[test]
    fn asking_for_more_than_is_held_gives_everything() {
        let r = ring_of(30, 3);
        assert_eq!(r.select(600).len(), 3);
        assert!(SegmentRing::<u32>::new(30, 10).select(10).is_empty());
    }

    #[test]
    fn a_short_last_piece_after_a_save_still_counts_by_its_real_length() {
        let mut r = ring_of(30, 20);
        r.push(seg(40, 1, 100)); // a piece cut short by a save
        let picked = r.select(30);
        let total: i64 = picked.iter().map(|s| s.duration).sum();
        assert!(total >= 30 * S);
        assert_eq!(picked.last().map(|s| s.duration), Some(S));
    }

    #[test]
    fn memory_limit_beats_length_but_keeps_the_newest_piece() {
        let mut r = SegmentRing::new(600, 1000);
        for i in 0..10 {
            r.push(seg(i * 2, 2, 400));
        }
        assert!(r.bytes() <= 1000);
        assert_eq!(r.len(), 2);
        r.push(seg(20, 2, 5000)); // one piece larger than the whole limit
        assert_eq!(r.len(), 1);
        assert_eq!(r.select(30)[0].origin, 20 * S);
    }

    #[test]
    fn clamps_and_segment_math() {
        assert_eq!(clamp_seconds(0), MIN_SECONDS);
        assert_eq!(clamp_seconds(30), 30);
        assert_eq!(clamp_seconds(100_000), MAX_SECONDS);
        assert_eq!(segment_ticks(60), 120);
        assert_eq!(segment_ticks(0), 2);
    }

    fn pcm(frames: i64, value: i16) -> Vec<u8> {
        (0..frames * 2).flat_map(|_| value.to_le_bytes()).collect()
    }

    #[test]
    fn pcm_slice_is_sample_exact() {
        let mut t = PcmTrack::default();
        // 1 s: the first half is the value 1, the second half the value 2.
        t.push(0, &pcm(24_000, 1));
        t.push(S / 2, &pcm(24_000, 2));
        let cut = t.slice(S / 4, S * 3 / 4);
        assert_eq!(cut.len(), 24_000 * FRAME_BYTES);
        assert_eq!(i16::from_le_bytes([cut[0], cut[1]]), 1);
        let mid = 12_000 * FRAME_BYTES;
        assert_eq!(i16::from_le_bytes([cut[mid - 4], cut[mid - 3]]), 1);
        assert_eq!(i16::from_le_bytes([cut[mid], cut[mid + 1]]), 2);
    }

    #[test]
    fn pcm_gaps_become_silence_and_overlaps_are_skipped() {
        let mut t = PcmTrack::default();
        t.push(0, &pcm(4_800, 7)); // 0.1 s
        t.push(S / 5, &pcm(4_800, 9)); // starts 0.2 s: a 0.1 s gap
        assert_eq!(t.len_bytes(), 14_400 * FRAME_BYTES);
        t.push(S * 29 / 100, &pcm(4_800, 3)); // starts inside the last block: only the new tail is kept
        assert_eq!(t.len_bytes(), (14_400 + 4_800 - 480) * FRAME_BYTES);
        let gap = t.slice(S * 11 / 100, S * 19 / 100);
        assert!(gap.iter().all(|b| *b == 0));
    }

    #[test]
    fn pcm_before_the_start_or_after_the_end_is_silence_and_length_is_exact() {
        let mut t = PcmTrack::default();
        t.push(S, &pcm(48_000, 5));
        let s = t.slice(0, 3 * S);
        assert_eq!(s.len(), 3 * 48_000 * FRAME_BYTES);
        assert!(s[..48_000 * FRAME_BYTES].iter().all(|b| *b == 0));
        assert_eq!(
            i16::from_le_bytes([s[48_000 * FRAME_BYTES], s[48_000 * FRAME_BYTES + 1]]),
            5
        );
        assert!(s[2 * 48_000 * FRAME_BYTES..].iter().all(|b| *b == 0));
    }

    #[test]
    fn two_tracks_mix_without_wrapping() {
        let v = |x: i16| x.to_le_bytes().to_vec();
        let m = mix_pcm16(&v(30_000), &v(30_000));
        assert_eq!(i16::from_le_bytes([m[0], m[1]]), 32767);
        let m = mix_pcm16(&[v(-30_000), v(1)].concat(), &v(-30_000));
        assert_eq!(i16::from_le_bytes([m[0], m[1]]), -32768);
        assert_eq!(
            i16::from_le_bytes([m[2], m[3]]),
            1,
            "the shorter block counts as silence"
        );
        assert_eq!(m.len(), 4);
    }

    #[test]
    fn a_track_knows_how_far_it_reaches() {
        let mut t = PcmTrack::default();
        assert_eq!(t.end_ticks(), 0);
        t.push(S, &pcm(48_000, 1));
        assert_eq!(t.end_ticks(), 2 * S);
    }

    #[test]
    fn dropping_old_pcm_keeps_later_slices_intact() {
        let mut t = PcmTrack::default();
        t.push(0, &pcm(96_000, 4)); // 2 s
        let before = t.slice(S, 2 * S);
        t.drop_before(S);
        assert_eq!(t.len_bytes(), 48_000 * FRAME_BYTES);
        assert_eq!(t.slice(S, 2 * S), before);
        assert!(
            t.slice(0, S).iter().all(|b| *b == 0),
            "what was dropped reads as silence"
        );
    }
}
