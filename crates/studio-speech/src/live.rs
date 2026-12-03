//! Standby by voice from a live microphone: a thread reads the blocks an engine input tap hands
//! over, runs the recogniser and the state machine, and sends what it decided to the thread that
//! owns the engine (the control loop), which applies it between audio blocks. Nothing here runs
//! in the audio callback, and a slow recogniser costs lost listening, never lost audio.

use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;

use studio_audio_rt::engine::{Engine, InputTap, StandbyPlan};
use studio_auto::recogniser::Recogniser;
use studio_auto::voice::Effect;

use crate::standby::{apply_effects, StandbyListener};

pub struct LiveStandby {
    effects: Receiver<Vec<Effect>>,
    plan: StandbyPlan,
    thread: Option<JoinHandle<()>>,
}

impl LiveStandby {
    /// Listen to `tap` (mono blocks at `rate`) until the engine that feeds it goes away.
    pub fn start<R: Recogniser + Send + 'static>(
        mut listener: StandbyListener<R>,
        tap: InputTap,
        rate: u32,
    ) -> LiveStandby {
        let (tx, effects) = mpsc::channel();
        let plan = listener.plan().clone();
        let thread = std::thread::spawn(move || {
            while let Ok(block) = tap.blocks.recv() {
                let out = listener.listen(&block, rate);
                if !out.is_empty() && tx.send(out).is_err() {
                    break;
                }
            }
        });
        LiveStandby {
            effects,
            plan,
            thread: Some(thread),
        }
    }

    /// Call between audio blocks on the thread that owns the engine: applies whatever the
    /// listener decided and returns it (for the confirmation to put on screen).
    pub fn poll(&mut self, engine: &mut Engine) -> Vec<Effect> {
        let mut all = vec![];
        while let Ok(v) = self.effects.try_recv() {
            apply_effects(&self.plan, engine, &v);
            all.extend(v);
        }
        all
    }

    /// Wait for the listener to finish what is queued (the engine must be dropped or its tap
    /// closed first). For tests and shutdown.
    pub fn join(&mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Voice activity from a live input, for the auto-director: a thread reads the input tap, and
/// each flip between speaking and quiet comes out with the show-clock time speech really began
/// or ended. The director's look-ahead delay is what lets it use these before the picture airs.
pub struct LiveActivity {
    changes: Receiver<studio_auto::vad::Change>,
    thread: Option<JoinHandle<()>>,
}

impl LiveActivity {
    pub fn start(tap: InputTap, rate: u32, cfg: studio_auto::vad::VadConfig) -> LiveActivity {
        let (tx, changes) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut vad = studio_auto::vad::Vad::new(cfg);
            let mut at = 0u64;
            while let Ok(block) = tap.blocks.recv() {
                at += block.len() as u64 * 1_000_000 / rate.max(1) as u64;
                let level = studio_auto::vad::rms_dbfs(&block);
                if let Some(c) = vad.update(at, level) {
                    if tx.send(c).is_err() {
                        break;
                    }
                }
            }
        });
        LiveActivity {
            changes,
            thread: Some(thread),
        }
    }

    /// The flips since the last call.
    pub fn poll(&mut self) -> Vec<studio_auto::vad::Change> {
        self.changes.try_iter().collect()
    }

    /// Wait for the thread to finish (the engine must be dropped first).
    pub fn join(&mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_audio::mixer::{Bus, Channel};
    use studio_auto::keyword::Grammar;
    use studio_auto::recogniser::FakeRecogniser;
    use studio_auto::voice::VoiceControl;

    fn engine() -> Engine {
        Engine::new(
            16_000,
            vec![
                Channel::new("mic", "Mic", "pgm"),
                Channel::new("music", "Music", "pgm"),
            ],
            vec![Bus::new("pgm", "Program")],
            "pgm",
        )
    }

    /// The whole live path with the real engine and a scripted recogniser: audio blocks go into
    /// the engine, the tap hands the microphone to the listener thread, the phrase is "heard",
    /// the cancel window passes, and the engine goes to standby, then comes back on the second
    /// phrase. The recogniser is fake here; the Vosk run is the `Studio speech` workflow.
    #[test]
    fn spoken_phrases_from_a_live_input_put_the_engine_in_and_out_of_standby() {
        let mut e = engine();
        let tap = e.tap_input("mic", 4_096);
        let rec = FakeRecogniser::new(&[
            (1_000_000, "studio cut the feed", 0.95),
            (12_000_000, "studio we're back", 0.95),
        ]);
        let plan = StandbyPlan {
            duck: vec!["mic".into()],
            music_bed: Some("music".into()),
            music_gain_db: -10.0,
        };
        let listener = StandbyListener::new(rec, VoiceControl::new(Grammar::default()), plan);
        let mut live = LiveStandby::start(listener, tap, 16_000);
        let block = vec![0.0f32; 1_600];
        let mut seen = vec![];
        let mut wait_for = |e: &mut Engine, live: &mut LiveStandby, want: bool| {
            for _ in 0..500 {
                seen.extend(live.poll(e));
                if e.in_standby() == want {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            false
        };
        for _ in 0..70 {
            e.process(&[("mic", &block[..]), ("music", &block[..])], 1_600);
        }
        assert!(wait_for(&mut e, &mut live, true), "never went to standby");
        for _ in 0..80 {
            e.process(&[("mic", &block[..]), ("music", &block[..])], 1_600);
        }
        assert!(wait_for(&mut e, &mut live, false), "never came back");
        assert!(seen.iter().any(|f| matches!(f, Effect::Confirm { .. })));
        drop(e);
        live.join();
    }

    #[test]
    fn a_live_input_reports_when_speech_began_and_ended() {
        let mut e = engine();
        let mut act = LiveActivity::start(
            e.tap_input("mic", 4_096),
            16_000,
            studio_auto::vad::VadConfig::default(),
        );
        let quiet = vec![0.0f32; 1_600];
        let talk: Vec<f32> = (0..1_600).map(|i| 0.2 * (i as f32 * 0.3).sin()).collect();
        // 1 s quiet, 2 s of talk, 2 s quiet (100 ms blocks)
        for n in 0..50 {
            let b = if (10..30).contains(&n) { &talk } else { &quiet };
            e.process(&[("mic", &b[..])], 1_600);
        }
        drop(e);
        act.join();
        let c = act.poll();
        assert_eq!(c.len(), 2, "{c:?}");
        assert!(c[0].speaking && !c[1].speaking);
        // speech began at the first loud block (the end of block 10 is 1.1 s), not 150 ms later
        assert!(c[0].at.abs_diff(1_100_000) <= 100_000, "{:?}", c[0]);
    }
}
