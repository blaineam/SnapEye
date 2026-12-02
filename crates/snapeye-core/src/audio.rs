//! Audio plumbing that is the same on every OS: keeping a captured stream aligned
//! with the recording clock, mixing two sources, and converting samples.
//!
//! Audio devices don't deliver a perfectly steady stream. Loopback capture sends
//! nothing at all while the system is silent, a microphone may start a moment
//! late, and packets arrive in bursts. The recorder wants exactly one sample per
//! tick of the recording clock, in order, so every source goes through a
//! [`Timeline`] that places arriving packets at their true time, fills gaps with
//! silence and discards overlap.

use std::collections::VecDeque;

pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;

/// Gaps and overlaps smaller than this (10 ms) are timestamp jitter, not real.
const JITTER_FRAMES: i64 = (RATE / 100) as i64;
/// If more than this (250 ms) piles up, the device clock is running ahead of the
/// wall clock; skip the oldest audio to catch up.
const MAX_BACKLOG_FRAMES: i64 = (RATE / 4) as i64;

/// One source's audio, placed on the recording timeline. Positions and counts are
/// in frames (one sample for each channel).
#[derive(Debug, Default)]
pub struct Timeline {
    queue: VecDeque<f32>,
    /// Frames already handed out; the queue's first frame sits at this position.
    emitted: i64,
    pub silence_inserted: i64,
    pub frames_skipped: i64,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    fn queued_frames(&self) -> i64 {
        (self.queue.len() / CHANNELS) as i64
    }

    /// A packet of interleaved stereo frames whose first frame belongs at `pos`
    /// (frames since the recording started).
    pub fn push(&mut self, pos: i64, samples: &[f32]) {
        let frames = (samples.len() / CHANNELS) as i64;
        let end = self.emitted + self.queued_frames();
        if pos > end + JITTER_FRAMES {
            // Nothing arrived for a while (silence on loopback, or a late start).
            let gap = pos - end;
            self.queue
                .extend(std::iter::repeat_n(0.0, gap as usize * CHANNELS));
            self.silence_inserted += gap;
        }
        let end = self.emitted + self.queued_frames();
        let skip = if pos < end - JITTER_FRAMES {
            (end - pos).min(frames)
        } else {
            0
        };
        self.frames_skipped += skip;
        self.queue.extend(&samples[skip as usize * CHANNELS..]);
    }

    /// Hand out everything up to position `until`, padding with silence if the
    /// device hasn't delivered it yet.
    pub fn take_until(&mut self, until: i64) -> Vec<f32> {
        let need = until - self.emitted;
        if need <= 0 {
            return Vec::new();
        }
        let have = self.queued_frames().min(need);
        let mut out: Vec<f32> = self.queue.drain(..have as usize * CHANNELS).collect();
        if have < need {
            out.resize(need as usize * CHANNELS, 0.0);
            self.silence_inserted += need - have;
        }
        self.emitted = until;
        let backlog = self.queued_frames();
        if backlog > MAX_BACKLOG_FRAMES {
            let drop = backlog - MAX_BACKLOG_FRAMES / 2;
            self.queue.drain(..drop as usize * CHANNELS);
            self.frames_skipped += drop;
        }
        out
    }
}

/// Keep a summed signal inside [-1, 1] without hard-clipping the peaks.
pub fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.9;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        x.signum() * (KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh())
    }
}

/// Sum two equal-length signals.
pub fn mix(a: &[f32], b: &[f32]) -> Vec<f32> {
    let n = a.len().max(b.len());
    (0..n)
        .map(|i| soft_clip(a.get(i).copied().unwrap_or(0.0) + b.get(i).copied().unwrap_or(0.0)))
        .collect()
}

/// Float samples to little-endian signed 16-bit PCM.
pub fn to_pcm16(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Turns a stream of any channel count and rate into 48 kHz stereo, one packet at a
/// time, for devices that won't hand out the format the recorder asks for.
pub struct Converter {
    src_rate: u32,
    channels: usize,
    /// Fractional position into the source, carried between packets.
    phase: f64,
    last: [f32; 2],
}

impl Converter {
    pub fn new(src_rate: u32, channels: usize) -> Self {
        Self {
            src_rate,
            channels: channels.max(1),
            phase: 0.0,
            last: [0.0; 2],
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    fn stereo_frame(&self, frame: &[f32]) -> [f32; 2] {
        match self.channels {
            1 => [frame[0], frame[0]],
            2 => [frame[0], frame[1]],
            // Front left/right plus the centre, folded in: enough for 5.1 and 7.1 to sound right.
            _ => {
                let centre = frame.get(2).copied().unwrap_or(0.0) * 0.707;
                [(frame[0] + centre) * 0.8, (frame[1] + centre) * 0.8]
            }
        }
    }

    pub fn convert(&mut self, interleaved: &[f32]) -> Vec<f32> {
        let src: Vec<[f32; 2]> = interleaved
            .chunks_exact(self.channels)
            .map(|f| self.stereo_frame(f))
            .collect();
        if self.src_rate == RATE {
            return src.iter().flatten().copied().collect();
        }
        let step = f64::from(self.src_rate) / f64::from(RATE);
        let mut out = Vec::new();
        // Linear interpolation between neighbouring source frames; index -1 is the last
        // frame of the previous packet, so the join is seamless.
        while self.phase < src.len() as f64 {
            let i = self.phase.floor() as isize;
            let frac = (self.phase - self.phase.floor()) as f32;
            let a = if i < 0 { self.last } else { src[i as usize] };
            let b = src.get((i + 1) as usize).copied().unwrap_or(a);
            out.push(a[0] + (b[0] - a[0]) * frac);
            out.push(a[1] + (b[1] - a[1]) * frac);
            self.phase += step;
        }
        self.phase -= src.len() as f64;
        if let Some(l) = src.last() {
            self.last = *l;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize, value: f32) -> Vec<f32> {
        vec![value; frames * CHANNELS]
    }

    #[test]
    fn contiguous_packets_pass_straight_through() {
        let mut t = Timeline::new();
        t.push(0, &tone(480, 0.5));
        t.push(480, &tone(480, 0.25));
        let out = t.take_until(960);
        assert_eq!(out.len(), 960 * CHANNELS);
        assert_eq!(out[0], 0.5);
        assert_eq!(out[480 * CHANNELS], 0.25);
        assert_eq!(t.silence_inserted, 0);
    }

    #[test]
    fn a_gap_becomes_silence_in_the_right_place() {
        // Loopback sent nothing for 100 ms.
        let mut t = Timeline::new();
        t.push(0, &tone(480, 1.0));
        t.push(480 + 4800, &tone(480, 1.0));
        let out = t.take_until(480 + 4800 + 480);
        assert_eq!(out.len(), (480 + 4800 + 480) * CHANNELS);
        assert_eq!(out[100], 1.0);
        assert_eq!(out[(480 + 100) * CHANNELS], 0.0, "inside the gap");
        assert_eq!(out[(480 + 4800 + 10) * CHANNELS], 1.0);
        assert_eq!(t.silence_inserted, 4800);
    }

    #[test]
    fn a_late_start_is_padded_at_the_front() {
        let mut t = Timeline::new();
        t.push(2400, &tone(480, 0.7)); // first audio 50 ms after recording began
        let out = t.take_until(2400 + 480);
        assert_eq!(out[0], 0.0);
        assert_eq!(out[2399 * CHANNELS], 0.0);
        assert_eq!(out[2400 * CHANNELS], 0.7);
    }

    #[test]
    fn small_timestamp_jitter_is_ignored_but_real_overlap_is_trimmed() {
        let mut t = Timeline::new();
        t.push(0, &tone(480, 1.0));
        t.push(470, &tone(480, 1.0)); // 10 frames early: jitter, kept whole
        assert_eq!(t.take_until(960).len(), 960 * CHANNELS);

        let mut t = Timeline::new();
        t.push(0, &tone(4800, 1.0));
        t.push(2400, &tone(4800, 2.0)); // half of it was already delivered
        let out = t.take_until(7200);
        assert_eq!(out.len(), 7200 * CHANNELS);
        assert_eq!(t.frames_skipped, 2400);
        assert_eq!(out[4900 * CHANNELS], 2.0);
    }

    #[test]
    fn running_dry_pads_silence_and_later_data_is_not_reordered() {
        let mut t = Timeline::new();
        t.push(0, &tone(240, 1.0));
        let out = t.take_until(480);
        assert_eq!(out.len(), 480 * CHANNELS);
        assert_eq!(out[239 * CHANNELS], 1.0);
        assert_eq!(out[240 * CHANNELS], 0.0);
        assert!(t.take_until(480).is_empty(), "nothing new to hand out");
        assert!(t.take_until(100).is_empty(), "never goes backwards");
    }

    #[test]
    fn a_device_running_fast_skips_old_audio_instead_of_lagging() {
        let mut t = Timeline::new();
        t.push(0, &tone(48_000, 0.3)); // a full second queued at once
        let out = t.take_until(480);
        assert_eq!(out.len(), 480 * CHANNELS);
        assert!(t.frames_skipped > 0);
        let next = t.take_until(960);
        assert_eq!(next.len(), 960 * CHANNELS - 480 * CHANNELS);
    }

    #[test]
    fn mixing_adds_and_limits_without_hard_clipping() {
        let m = mix(&[0.2, -0.2], &[0.3, -0.1]);
        assert!((m[0] - 0.5).abs() < 1e-6 && (m[1] + 0.3).abs() < 1e-6);
        let loud = mix(&[0.9], &[0.9])[0];
        assert!(loud > 0.9 && loud <= 1.0, "{loud}");
        assert_eq!(
            mix(&[0.5, 0.5], &[0.1]),
            vec![0.6, 0.5],
            "shorter side counts as silence"
        );
        assert!(soft_clip(50.0) <= 1.0 && soft_clip(-50.0) >= -1.0);
    }

    #[test]
    fn pcm16_clamps_and_rounds() {
        let b = to_pcm16(&[0.0, 1.0, -1.0, 2.0, 0.5]);
        let v: Vec<i16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c))
            .collect();
        assert_eq!(v, vec![0, 32767, -32767, 32767, 16384]);
    }

    #[test]
    fn converter_changes_channels_and_rate_with_a_seamless_join() {
        // Mono 24 kHz to stereo 48 kHz doubles the frames.
        let mut c = Converter::new(24_000, 1);
        let out = c.convert(&vec![0.5; 480]);
        assert_eq!(out.len(), 480 * 2 * 2);
        assert!(out.iter().all(|v| (*v - 0.5).abs() < 1e-6));
        // Splitting a signal across packets gives the same samples as one packet.
        let ramp: Vec<f32> = (0..960).map(|i| i as f32 / 960.0).collect();
        let whole = Converter::new(44_100, 1).convert(&ramp);
        let mut split = Converter::new(44_100, 1);
        let mut joined = split.convert(&ramp[..400]);
        joined.extend(split.convert(&ramp[400..]));
        assert!((whole.len() as i64 - joined.len() as i64).abs() <= 2);
        let n = whole.len().min(joined.len()).saturating_sub(4);
        assert!(whole[..n]
            .iter()
            .zip(&joined[..n])
            .all(|(a, b)| (a - b).abs() < 1e-3));
        // 5.1 folds down to something audible and in range.
        let mut c = Converter::new(48_000, 6);
        let out = c.convert(&[0.5, 0.5, 0.5, 0.0, 0.0, 0.0]);
        assert_eq!(out.len(), 2);
        assert!(out[0] > 0.4 && out[0] < 1.0);
    }
}
