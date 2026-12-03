//! Live captions for recordings. The recorder hands over its sound (an [`AudioTap`]); this crate
//! turns it into 16 kHz mono, gives it to a recogniser, keeps the caption that is showing now, and
//! at the end writes `.srt` and `.vtt` files beside the video.
//!
//! The recogniser is local (Vosk, loaded at run time with a model the user downloads) and nothing
//! leaves the computer. The recogniser sits behind [`Transcriber`] so everything else is tested
//! without one.

use snapeye_core::recording::AudioTap;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use studio_captions::{format::write_sidecars, Cue, Rules};
use studio_speech::{
    audio::to_16k_i16,
    captions::CaptionSession,
    vosk::{CaptionRecogniser, Vosk},
};

/// What turns sound into caption cues.
pub trait Transcriber: Send {
    /// 16 kHz mono sound starting `at_us` microseconds into the recording.
    fn feed(&mut self, at_us: u64, pcm: &[i16]) -> Vec<Cue>;
    /// The recording ended: whatever is left.
    fn finish(&mut self) -> Vec<Cue>;
}

impl Transcriber for CaptionSession {
    fn feed(&mut self, at_us: u64, pcm: &[i16]) -> Vec<Cue> {
        CaptionSession::feed(self, at_us, pcm)
    }
    fn finish(&mut self) -> Vec<Cue> {
        CaptionSession::finish(self)
    }
}

struct State {
    transcriber: Box<dyn Transcriber>,
    /// Finished captions, in order. A provisional guess is replaced by the final one with its id.
    cues: Vec<Cue>,
    /// What is on screen now.
    current: Option<Cue>,
    /// Where the current caption was last updated, in microseconds of recording time.
    updated_us: u64,
}

impl State {
    fn take(&mut self, cues: Vec<Cue>, now_us: u64) {
        for c in cues {
            if !c.provisional {
                // A final cue replaces any earlier cue with the same id (a long utterance is cut
                // into several final cues sharing one id by the segmenter's own ids; keep order).
                if let Some(old) = self
                    .cues
                    .iter_mut()
                    .find(|o| o.id == c.id && o.text == c.text)
                {
                    *old = c.clone();
                } else {
                    self.cues.push(c.clone());
                }
            }
            self.current = Some(c);
            self.updated_us = now_us;
        }
    }
}

/// How long a caption stays up after the last word of it.
const LINGER_US: u64 = 3_000_000;

#[derive(Clone)]
pub struct LiveCaptions {
    state: Arc<Mutex<State>>,
    /// The audio track to caption (the first one: the mix, or the only one).
    track: usize,
}

impl LiveCaptions {
    pub fn new(transcriber: Box<dyn Transcriber>) -> Self {
        LiveCaptions {
            state: Arc::new(Mutex::new(State {
                transcriber,
                cues: Vec::new(),
                current: None,
                updated_us: 0,
            })),
            track: 0,
        }
    }

    /// Captions from Vosk: `library` is `libvosk.dll`, `model` the unpacked model folder.
    pub fn from_vosk(library: &Path, model: &Path) -> Result<Self, String> {
        let vosk = Vosk::load(library).map_err(|e| e.to_string())?;
        let model = Arc::new(vosk.model(model).map_err(|e| e.to_string())?);
        let rec = CaptionRecogniser::new(model, 16_000).map_err(|e| e.to_string())?;
        Ok(Self::new(Box::new(CaptionSession::new(
            rec,
            Rules::default(),
            16_000,
        ))))
    }

    /// Where Vosk and its model are looked for when not named: `SNAPEYE_VOSK_LIB` and
    /// `SNAPEYE_VOSK_MODEL`.
    pub fn from_env() -> Result<Self, String> {
        let get = |k: &str| {
            std::env::var_os(k)
                .map(PathBuf::from)
                .ok_or_else(|| format!("{k} is not set"))
        };
        Self::from_vosk(&get("SNAPEYE_VOSK_LIB")?, &get("SNAPEYE_VOSK_MODEL")?)
    }

    /// The listener to give the recorder (`RecordOptions::audio_tap`).
    pub fn tap(&self) -> AudioTap {
        let me = self.clone();
        AudioTap(Arc::new(move |track, pts_100ns, pcm| {
            me.hear(track, pts_100ns, pcm)
        }))
    }

    /// One block of recorded sound: 48 kHz stereo 16-bit PCM at `pts_100ns` into the recording.
    pub fn hear(&self, track: usize, pts_100ns: i64, pcm: &[u8]) {
        if track != self.track || pcm.len() < 4 {
            return;
        }
        let mono: Vec<f32> = pcm
            .as_chunks::<4>()
            .0
            .iter()
            .map(|f| {
                let l = f32::from(i16::from_le_bytes([f[0], f[1]]));
                let r = f32::from(i16::from_le_bytes([f[2], f[3]]));
                (l + r) / 65_536.0
            })
            .collect();
        let at_us = (pts_100ns.max(0) / 10) as u64;
        let small = to_16k_i16(&mono, snapeye_core::audio::RATE);
        if let Ok(mut s) = self.state.lock() {
            let cues = s.transcriber.feed(at_us, &small);
            s.take(cues, at_us);
        }
    }

    /// The caption to show now, if any. It stays up a little after it was last updated.
    pub fn current_text(&self, now_us: u64) -> String {
        let Ok(s) = self.state.lock() else {
            return String::new();
        };
        match &s.current {
            Some(c) if now_us.saturating_sub(s.updated_us) <= LINGER_US => c.text.clone(),
            _ => String::new(),
        }
    }

    /// The finished captions so far.
    pub fn cues(&self) -> Vec<Cue> {
        self.state
            .lock()
            .map(|s| s.cues.clone())
            .unwrap_or_default()
    }

    /// The recording is over: finish recognising and write `<recording>.srt` and `.vtt` beside it.
    pub fn finish(&self, recording: &Path) -> std::io::Result<(PathBuf, PathBuf, usize)> {
        let cues = {
            let mut s = self
                .state
                .lock()
                .map_err(|_| std::io::Error::other("captions are locked"))?;
            let last = s.transcriber.finish();
            let at = s.updated_us;
            s.take(last, at);
            s.cues.clone()
        };
        let (vtt, srt) = write_sidecars(recording, &cues)?;
        Ok((srt, vtt, cues.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says "hello world" for every 100 ms of sound it is given after the first, as one provisional
    /// guess that the end of the recording turns into a final cue.
    struct Fake {
        heard_samples: usize,
        first_at: Option<u64>,
    }

    impl Transcriber for Fake {
        fn feed(&mut self, at_us: u64, pcm: &[i16]) -> Vec<Cue> {
            self.first_at.get_or_insert(at_us);
            self.heard_samples += pcm.len();
            vec![Cue {
                id: 1,
                start_us: self.first_at.unwrap_or(0),
                end_us: at_us + 100_000,
                text: "hello".into(),
                provisional: true,
            }]
        }
        fn finish(&mut self) -> Vec<Cue> {
            vec![Cue {
                id: 1,
                start_us: self.first_at.unwrap_or(0),
                end_us: 2_000_000,
                text: "hello world".into(),
                provisional: false,
            }]
        }
    }

    fn block(frames: usize, value: i16) -> Vec<u8> {
        (0..frames * 2).flat_map(|_| value.to_le_bytes()).collect()
    }

    fn fake() -> LiveCaptions {
        LiveCaptions::new(Box::new(Fake {
            heard_samples: 0,
            first_at: None,
        }))
    }

    #[test]
    fn sound_is_given_over_as_16k_mono_with_its_time() {
        let c = fake();
        // 20 ms of 48 kHz stereo is 960 frames, which becomes 320 samples at 16 kHz.
        c.hear(0, 5_000_000, &block(960, 1000));
        assert_eq!(c.current_text(500_000), "hello");
        let s = c.state.lock().unwrap();
        let t = s.current.as_ref().unwrap();
        assert_eq!(t.start_us, 500_000, "100 ns ticks become microseconds");
    }

    #[test]
    fn only_the_chosen_track_is_heard() {
        let c = fake();
        c.hear(1, 0, &block(960, 1000));
        c.hear(0, 0, &[1, 2]); // not even one frame
        assert_eq!(c.current_text(0), "");
        assert!(c.cues().is_empty());
    }

    #[test]
    fn a_caption_stays_up_a_few_seconds_then_goes() {
        let c = fake();
        c.hear(0, 0, &block(960, 1000));
        assert_eq!(c.current_text(2_000_000), "hello");
        assert_eq!(c.current_text(4_000_000), "");
    }

    #[test]
    fn finishing_writes_both_files_beside_the_video_with_the_final_text() {
        let d = std::env::temp_dir().join(format!("snapeye-captions-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let video = d.join("Screen Recording.mp4");
        let c = fake();
        c.hear(0, 0, &block(960, 1000));
        assert!(c.cues().is_empty(), "a guess is not a finished caption");
        let (srt, vtt, n) = c.finish(&video).unwrap();
        assert_eq!(n, 1);
        assert_eq!(srt.file_name().unwrap(), "Screen Recording.srt");
        assert!(std::fs::read_to_string(&srt)
            .unwrap()
            .contains("hello world"));
        assert!(std::fs::read_to_string(&vtt).unwrap().starts_with("WEBVTT"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_tap_feeds_the_same_listener() {
        let c = fake();
        (c.tap().0)(0, 0, &block(960, 1000));
        assert_eq!(c.current_text(0), "hello");
    }

    #[test]
    fn missing_vosk_is_said_plainly() {
        let e = LiveCaptions::from_vosk(Path::new("nowhere/libvosk.dll"), Path::new("nowhere"));
        assert!(e.is_err());
    }
}
