//! Microphone clean-up for ordinary recordings (quick mode): the same self-tuning engine Studio
//! uses, on the microphone's 48 kHz stereo packets, before they go onto the recording timeline.
//!
//! It runs the "quick microphone" preset: mains hum removal, noise reduction, a gentle gate and a
//! leveller. The cleaned sound is [`MicCleaner::latency_frames`] late; [`MicCleaner::process`]
//! returns the timeline position the packet then belongs at, so the microphone stays in step
//! with the system sound and the picture.

use crate::audio::{CHANNELS, RATE};
use studio_clean::{Cleanup, Preset, Role, Settings};

pub struct MicCleaner {
    cleanup: Cleanup,
    latency: i64,
    mono: Vec<f32>,
}

impl Default for MicCleaner {
    fn default() -> Self {
        Self::new()
    }
}

impl MicCleaner {
    pub fn new() -> Self {
        let cleanup = Cleanup::new(
            RATE as f32,
            1,
            Role::Feed,
            Settings::preset(Preset::QuickMic),
        );
        MicCleaner {
            latency: i64::from(cleanup.latency_samples()),
            cleanup,
            mono: Vec::new(),
        }
    }

    /// How late the cleaned sound is, in frames.
    pub fn latency_frames(&self) -> i64 {
        self.latency
    }

    /// Clean a stretch of a continuous stream in place (interleaved stereo at 48 kHz), for hosts
    /// whose audio keeps its own clock (a pipeline) rather than a [`crate::audio::Timeline`]. The
    /// sound comes out [`MicCleaner::latency_frames`] late.
    pub fn clean_stream(&mut self, interleaved: &mut [f32]) {
        self.mono.clear();
        self.mono.extend(
            interleaved
                .as_chunks::<CHANNELS>()
                .0
                .iter()
                .map(|f| f.iter().sum::<f32>() / CHANNELS as f32),
        );
        self.cleanup.process(&mut self.mono);
        for (f, m) in interleaved
            .as_chunks_mut::<CHANNELS>()
            .0
            .iter_mut()
            .zip(&self.mono)
        {
            f.fill(*m);
        }
    }

    /// Clean one packet of interleaved stereo in place. `pos` is where the packet starts on the
    /// recording timeline (frames); the return value is where the cleaned packet starts. It is
    /// earlier by the latency, so the cleaned sound lines up with the other sources. The first
    /// `latency` frames of the stream (the clean-up's own silence before the first sound arrives)
    /// would land before the start of the recording and are dropped from the front here, because
    /// the timeline's jitter tolerance would otherwise keep part of them and shift the rest.
    pub fn process(&mut self, pos: i64, interleaved: &mut Vec<f32>) -> i64 {
        self.mono.clear();
        self.mono.extend(
            interleaved
                .as_chunks::<CHANNELS>()
                .0
                .iter()
                .map(|f| f.iter().sum::<f32>() / CHANNELS as f32),
        );
        self.cleanup.process(&mut self.mono);
        for (f, m) in interleaved
            .as_chunks_mut::<CHANNELS>()
            .0
            .iter_mut()
            .zip(&self.mono)
        {
            f.fill(*m);
        }
        let at = pos - self.latency;
        if at < 0 {
            let frames = (interleaved.len() / CHANNELS) as i64;
            let drop = (-at).min(frames);
            interleaved.drain(..drop as usize * CHANNELS);
            return at + drop;
        }
        at
    }
}
