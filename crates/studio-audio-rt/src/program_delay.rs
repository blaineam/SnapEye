//! The program audio delay: the same 5 to 30 seconds as the video delay, so lips stay on sound.

use studio_audio::delay::DelayLine;

/// A stereo delay set in seconds. Video and audio are delayed by the same amount.
pub struct ProgramDelay {
    rate: u32,
    l: DelayLine,
    r: DelayLine,
}

pub const MAX_DELAY_S: u32 = 30;

impl ProgramDelay {
    pub fn new(sample_rate: u32) -> Self {
        let max = (MAX_DELAY_S * sample_rate) as usize;
        ProgramDelay {
            rate: sample_rate,
            l: DelayLine::new(max),
            r: DelayLine::new(max),
        }
    }

    /// Clamped to 0..=30 s. Returns the delay actually set, in samples.
    pub fn set_seconds(&mut self, s: f64) -> usize {
        let n = (s.clamp(0.0, MAX_DELAY_S as f64) * self.rate as f64).round() as usize;
        self.l.set_delay(n);
        self.r.set_delay(n);
        self.l.delay()
    }

    pub fn samples(&self) -> usize {
        self.l.delay()
    }

    pub fn seconds(&self) -> f64 {
        self.samples() as f64 / self.rate as f64
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.l.process(l);
        self.r.process(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_impulse_comes_out_after_exactly_the_delay() {
        let mut d = ProgramDelay::new(1000);
        assert_eq!(d.set_seconds(5.0), 5000);
        let mut l = vec![0.0; 6000];
        let mut r = vec![0.0; 6000];
        l[10] = 1.0;
        r[20] = 0.5;
        d.process(&mut l, &mut r);
        assert_eq!(l.iter().position(|&x| x == 1.0), Some(5010));
        assert_eq!(r.iter().position(|&x| x == 0.5), Some(5020));
        assert_eq!(d.seconds(), 5.0);
    }

    #[test]
    fn the_delay_is_limited_to_thirty_seconds() {
        let mut d = ProgramDelay::new(8000);
        d.set_seconds(99.0);
        assert_eq!(d.seconds(), 30.0);
        d.set_seconds(-3.0);
        assert_eq!(d.samples(), 0);
    }
}
