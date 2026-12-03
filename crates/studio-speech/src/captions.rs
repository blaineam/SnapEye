//! Live captions from a microphone stream: the open-speech recogniser feeding the captioner.

use studio_captions::{Captioner, Cue, Rules};

use crate::vosk::{CaptionRecogniser, Heard};

/// Everything between audio and cues. Feed 16 kHz mono audio with its show-clock time; get cues
/// back (provisional ones as speech goes, final ones when a phrase ends).
pub struct CaptionSession {
    rec: CaptionRecogniser,
    captioner: Captioner,
    rate: u32,
}

impl CaptionSession {
    pub fn new(rec: CaptionRecogniser, rules: Rules, sample_rate: u32) -> Self {
        CaptionSession {
            rec,
            captioner: Captioner::new(rules),
            rate: sample_rate,
        }
    }

    pub fn feed(&mut self, at: u64, pcm: &[i16]) -> Vec<Cue> {
        let heard = self.rec.accept(at, pcm);
        self.cues(heard)
    }

    /// End of stream: the last phrase.
    pub fn finish(&mut self) -> Vec<Cue> {
        let heard = self.rec.finish();
        self.cues(heard)
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn cues(&mut self, heard: Vec<Heard>) -> Vec<Cue> {
        let mut out = vec![];
        for h in heard {
            match h {
                Heard::Partial { at, text } => out.extend(self.captioner.partial(at, &text)),
                Heard::Final { words } => out.extend(self.captioner.finish(&words)),
            }
        }
        out
    }
}
