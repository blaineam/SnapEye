//! Where audio comes from and goes to. The engine never talks to a device; a backend does, and
//! calls the engine once per block. The test backend generates input and captures output so the
//! whole engine is tested without hardware.

/// One block of input: `(channel id, mono samples)` per input.
pub type Inputs<'a> = Vec<(&'a str, &'a [f32])>;

/// Something that can be driven by the engine (device callback, file, test).
pub trait Backend {
    fn sample_rate(&self) -> u32;
    /// Frames per callback the device asked for.
    fn block_frames(&self) -> usize;
}

/// A backend with no device: a fixed rate and block size.
pub struct NullBackend {
    pub rate: u32,
    pub block: usize,
}

impl Backend for NullBackend {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn block_frames(&self) -> usize {
        self.block
    }
}

/// A sine tone generator for feeding tests, phase-continuous across blocks.
pub struct Tone {
    rate: u32,
    freq: f32,
    amp: f32,
    n: u64,
}

impl Tone {
    pub fn new(rate: u32, freq: f32, amp: f32) -> Self {
        Tone {
            rate,
            freq,
            amp,
            n: 0,
        }
    }
    pub fn next_block(&mut self, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|_| {
                let t = self.n as f32 / self.rate as f32;
                self.n += 1;
                self.amp * (2.0 * std::f32::consts::PI * self.freq * t).sin()
            })
            .collect()
    }
}
