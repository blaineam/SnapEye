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

/// The sound of a video clip played on a cue, served by position: the audio engine asks for
/// sample frames starting at `start_frame` (from the start of the clip's sound) and plays what it
/// gets. 48 kHz, stereo, interleaved 32-bit float. Called from the audio thread, so it must not
/// block: serve from a prefilled buffer, and answer a short read (fewer frames than asked) when
/// the decoder is behind or the clip has ended; the caller fills the rest with silence.
pub trait ClipAudioSource: Send {
    /// Fill `out` (a multiple of 2 floats) from sample frame `start_frame`; returns the frames
    /// written. A jump to a different `start_frame` is allowed at any time.
    fn read(&mut self, start_frame: u64, out: &mut [f32]) -> usize;

    /// Length of the clip's sound in sample frames.
    fn duration_frames(&self) -> u64;
}
