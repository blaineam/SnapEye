//! Audio for recordings: PCM blocks with times on the recording clock, handed to whatever writes
//! the file (the MP4 writers in `studio-video` encode and mux them).
//!
//! A [`TrackFeeder`] sits in front of a sink and keeps the stream gap-free: each block it passes on
//! starts exactly where the previous one ended, so the writer can treat the audio as one unbroken
//! sample stream. Silence fills a gap (a device that stalled), overlap is trimmed, and the stream
//! always starts at time zero so the file lines up with the picture.

use std::sync::{Arc, Mutex};

/// A block of interleaved 32-bit float PCM.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioBlock {
    /// Time of the first sample, in microseconds since the recording started.
    pub at_us: u64,
    pub rate: u32,
    /// 1 or 2.
    pub channels: u8,
    pub samples: Vec<f32>,
}

impl AudioBlock {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }
}

/// Where recorded audio goes: a file writer.
pub trait AudioSink: Send {
    fn write(&mut self, block: &AudioBlock) -> Result<(), String>;
    /// Finish the file; returns how many frames it holds.
    fn finish(self: Box<Self>) -> Result<u64, String>;
}

/// Passes blocks to a sink with no gaps and no overlaps.
pub struct TrackFeeder {
    sink: Box<dyn AudioSink>,
    rate: u32,
    channels: u8,
    /// Frames written so far (the next block must start here).
    next: u64,
    pub filled_frames: u64,
    pub trimmed_frames: u64,
    error: Option<String>,
}

impl TrackFeeder {
    pub fn new(sink: Box<dyn AudioSink>, rate: u32, channels: u8) -> Self {
        TrackFeeder {
            sink,
            rate,
            channels: channels.clamp(1, 2),
            next: 0,
            filled_frames: 0,
            trimmed_frames: 0,
            error: None,
        }
    }

    fn at_us(&self, frame: u64) -> u64 {
        frame * 1_000_000 / self.rate.max(1) as u64
    }

    fn write(&mut self, frame: u64, samples: Vec<f32>) {
        if samples.is_empty() || self.error.is_some() {
            return;
        }
        let b = AudioBlock {
            at_us: self.at_us(frame),
            rate: self.rate,
            channels: self.channels,
            samples,
        };
        if let Err(e) = self.sink.write(&b) {
            self.error = Some(e);
        }
        self.next = frame + b.frames() as u64;
    }

    /// A block whose first sample is at `at_us` on the recording clock.
    pub fn push(&mut self, at_us: u64, interleaved: &[f32]) {
        let ch = self.channels as usize;
        let start = (at_us as u128 * self.rate as u128 / 1_000_000) as u64;
        let frames = (interleaved.len() / ch) as u64;
        if start > self.next {
            // a gap: silence up to the block
            let gap = start - self.next;
            self.filled_frames += gap;
            self.write(self.next, vec![0.0; gap as usize * ch]);
        }
        if start + frames <= self.next {
            self.trimmed_frames += frames;
            return; // entirely before what has been written
        }
        let skip = self.next.saturating_sub(start);
        self.trimmed_frames += skip;
        let from = skip as usize * ch;
        self.write(self.next, interleaved[from..frames as usize * ch].to_vec());
    }

    /// Frames written so far.
    pub fn frames(&self) -> u64 {
        self.next
    }

    /// Pad with silence to `at_us` (the end of the recording) and finish the file.
    pub fn finish(mut self, end_us: u64) -> Result<u64, String> {
        let end = (end_us as u128 * self.rate as u128 / 1_000_000) as u64;
        if end > self.next {
            let gap = end - self.next;
            self.filled_frames += gap;
            self.write(self.next, vec![0.0; gap as usize * self.channels as usize]);
        }
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        self.sink.finish()
    }
}

/// Keeps everything it is given in memory, for tests.
#[derive(Clone, Default)]
pub struct MemoryAudio(pub Arc<Mutex<MemoryAudioInner>>);

#[derive(Default)]
pub struct MemoryAudioInner {
    pub blocks: Vec<AudioBlock>,
    pub finished: bool,
}

impl MemoryAudio {
    /// All samples, interleaved, in order.
    pub fn samples(&self) -> Vec<f32> {
        self.0
            .lock()
            .map(|g| g.blocks.iter().flat_map(|b| b.samples.clone()).collect())
            .unwrap_or_default()
    }
    pub fn blocks(&self) -> Vec<AudioBlock> {
        self.0.lock().map(|g| g.blocks.clone()).unwrap_or_default()
    }
    pub fn finished(&self) -> bool {
        self.0.lock().map(|g| g.finished).unwrap_or(false)
    }
}

impl AudioSink for MemoryAudio {
    fn write(&mut self, b: &AudioBlock) -> Result<(), String> {
        self.0
            .lock()
            .map_err(|e| e.to_string())?
            .blocks
            .push(b.clone());
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<u64, String> {
        let mut g = self.0.lock().map_err(|e| e.to_string())?;
        g.finished = true;
        let ch = g.blocks.first().map_or(1, |b| b.channels.max(1) as usize);
        Ok((g.blocks.iter().map(|b| b.samples.len()).sum::<usize>() / ch) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feeder(ch: u8) -> (TrackFeeder, MemoryAudio) {
        let m = MemoryAudio::default();
        (TrackFeeder::new(Box::new(m.clone()), 1000, ch), m)
    }

    #[test]
    fn blocks_in_step_pass_through_untouched_and_contiguous() {
        let (mut f, m) = feeder(1);
        f.push(0, &[1.0; 100]);
        f.push(100_000, &[2.0; 100]);
        let b = m.blocks();
        assert_eq!(b.len(), 2);
        assert_eq!((b[0].at_us, b[1].at_us), (0, 100_000));
        assert_eq!(f.frames(), 200);
        assert_eq!((f.filled_frames, f.trimmed_frames), (0, 0));
    }

    #[test]
    fn the_stream_starts_at_zero_and_gaps_are_filled_with_silence() {
        let (mut f, m) = feeder(1);
        f.push(50_000, &[1.0; 100]); // audio began 50 ms after the recording did
        f.push(250_000, &[2.0; 50]); // and 100 ms went missing in the middle
        let s = m.samples();
        assert_eq!(s.len(), 300);
        assert!(s[..50].iter().all(|v| *v == 0.0));
        assert!(s[50..150].iter().all(|v| *v == 1.0));
        assert!(s[150..250].iter().all(|v| *v == 0.0));
        assert!(s[250..].iter().all(|v| *v == 2.0));
        assert_eq!(f.filled_frames, 150);
        // every block starts where the previous ended
        let b = m.blocks();
        let mut at = 0;
        for x in &b {
            assert_eq!(x.at_us, at * 1_000_000 / 1000);
            at += x.frames() as u64;
        }
    }

    #[test]
    fn overlap_is_trimmed_and_a_stale_block_is_dropped() {
        let (mut f, m) = feeder(2); // stereo: 2 samples per frame
        f.push(0, &(0..40).map(|i| i as f32).collect::<Vec<_>>()); // 20 frames
        f.push(10_000, &(100..140).map(|i| i as f32).collect::<Vec<_>>()); // 10 frames overlap
        f.push(5_000, &[9.0; 10]); // entirely in the past
        let s = m.samples();
        assert_eq!(s.len(), 60);
        assert_eq!(
            s[40], 120.0,
            "the first 10 frames of the second block were already covered"
        );
        assert_eq!(f.trimmed_frames, 15);
    }

    #[test]
    fn finishing_pads_to_the_end_of_the_recording() {
        let (mut f, m) = feeder(1);
        f.push(0, &[1.0; 100]);
        let frames = f.finish(300_000).unwrap();
        assert_eq!(frames, 300);
        assert!(m.finished());
        assert_eq!(m.samples().len(), 300);
    }
}
