//! Delay lines: the program delay (so the director can look ahead) and latency compensation (so
//! channels with plugins stay in step with channels without).

use std::collections::BTreeMap;

use studio_core::scene::Id;

pub fn delay_samples(delay_ms: f64, sample_rate: u32) -> usize {
    (delay_ms * sample_rate as f64 / 1000.0).round().max(0.0) as usize
}

/// A sample delay with a fixed maximum. Changing the delay while running does not click-protect;
/// the caller changes it between shows or accepts a glitch.
#[derive(Clone, Debug)]
pub struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
    delay: usize,
}

impl DelayLine {
    pub fn new(max_samples: usize) -> Self {
        DelayLine {
            buf: vec![0.0; max_samples + 1],
            pos: 0,
            delay: 0,
        }
    }
    pub fn max(&self) -> usize {
        self.buf.len() - 1
    }
    pub fn delay(&self) -> usize {
        self.delay
    }
    /// The delay is clamped to the maximum.
    pub fn set_delay(&mut self, samples: usize) {
        self.delay = samples.min(self.max());
    }
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let n = self.buf.len();
        self.buf[self.pos] = x;
        let out = self.buf[(self.pos + n - self.delay) % n];
        self.pos = (self.pos + 1) % n;
        out
    }
    pub fn process(&mut self, block: &mut [f32]) {
        for s in block {
            *s = self.process_sample(*s);
        }
    }
}

/// Extra delay each channel needs so that all reach the mix together: the slowest channel gets
/// none, the others wait for it. Returns `(per-channel delay, total latency)`.
pub fn compensation(latencies: &[(Id, u32)]) -> (BTreeMap<Id, u32>, u32) {
    let max = latencies.iter().map(|(_, l)| *l).max().unwrap_or(0);
    (
        latencies
            .iter()
            .map(|(id, l)| (id.clone(), max - l))
            .collect(),
        max,
    )
}

/// Memory to hold a delayed program: both streams for `delay_s`, with `headroom` (1.25 means a
/// quarter extra for keyframe bursts and container overhead). Compressed, so bitrate decides.
pub fn program_delay_bytes(delay_s: f64, video_bps: u64, audio_bps: u64, headroom: f64) -> u64 {
    (((video_bps + audio_bps) as f64 / 8.0) * delay_s.max(0.0) * headroom.max(1.0)).ceil() as u64
}

/// The longest delay a memory budget allows.
pub fn max_delay_s(budget_bytes: u64, video_bps: u64, audio_bps: u64, headroom: f64) -> f64 {
    let per_s = (video_bps + audio_bps) as f64 / 8.0 * headroom.max(1.0);
    if per_s <= 0.0 {
        return 0.0;
    }
    budget_bytes as f64 / per_s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_impulse_comes_out_exactly_n_samples_later() {
        for n in [0usize, 1, 7, 100] {
            let mut d = DelayLine::new(128);
            d.set_delay(n);
            let out: Vec<f32> = (0..200)
                .map(|i| d.process_sample(if i == 0 { 1.0 } else { 0.0 }))
                .collect();
            assert_eq!(out.iter().position(|&x| x == 1.0), Some(n), "delay {n}");
            assert_eq!(out.iter().filter(|&&x| x != 0.0).count(), 1);
        }
    }

    #[test]
    fn the_delay_is_clamped_and_blocks_work() {
        let mut d = DelayLine::new(4);
        d.set_delay(99);
        assert_eq!(d.delay(), 4);
        let mut b = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        d.process(&mut b);
        assert_eq!(b, [0.0, 0.0, 0.0, 0.0, 1.0, 2.0]);
    }

    #[test]
    fn samples_from_milliseconds() {
        assert_eq!(delay_samples(10_000.0, 48_000), 480_000);
        assert_eq!(delay_samples(-5.0, 48_000), 0);
    }

    #[test]
    fn compensation_waits_for_the_slowest() {
        let (c, total) = compensation(&[
            ("mic".into(), 0),
            ("vocal".into(), 512),
            ("room".into(), 128),
        ]);
        assert_eq!((c["mic"], c["vocal"], c["room"], total), (512, 0, 384, 512));
        assert_eq!(compensation(&[]).1, 0);
    }

    #[test]
    fn program_delay_memory() {
        // 6 Mbit/s video + 128 kbit/s audio for 10 s with a quarter headroom
        let b = program_delay_bytes(10.0, 6_000_000, 128_000, 1.25);
        assert_eq!(b, 9_575_000);
        assert!((max_delay_s(b, 6_000_000, 128_000, 1.25) - 10.0).abs() < 1e-6);
        assert_eq!(program_delay_bytes(-1.0, 1, 1, 1.0), 0);
        assert_eq!(max_delay_s(1000, 0, 0, 1.0), 0.0);
    }
}
