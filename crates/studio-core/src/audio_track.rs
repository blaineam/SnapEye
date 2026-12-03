//! The audio that goes into a recording: plain types shared by the audio engine (which produces
//! blocks) and the video engine (whose file writers take them and mux them with the pictures).
//! Pure data, no audio or video dependencies.

/// A run of audio: interleaved 32-bit float samples.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioBlock {
    /// When the first sample plays, in microseconds since the recording started (the same clock
    /// the pictures' times use). The first block of a stream may start later than zero: the file
    /// then begins with silence up to that time.
    pub at_us: u64,
    pub rate: u32,
    /// 1 or 2.
    pub channels: u8,
    pub samples: Vec<f32>,
}

impl AudioBlock {
    /// Sample frames (one per channel group) in the block.
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }
}

/// Takes the blocks of one stream, in order and gap-free (each starts where the last ended, at a
/// fixed rate), and writes them into a file.
pub trait AudioSink: Send {
    fn write(&mut self, block: &AudioBlock) -> Result<(), String>;
    /// End the stream; returns the sample frames written.
    fn finish(self: Box<Self>) -> Result<u64, String>;
}
