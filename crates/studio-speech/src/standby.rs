//! Spoken standby and resume wired to live audio and the engine: microphone blocks go in, the
//! recogniser listens for the configured phrases, the state machine waits out the cancel window,
//! and the engine ducks the microphones and brings up the music bed (and back).

use studio_audio_rt::engine::{Engine, StandbyPlan};
use studio_auto::keyword::VoiceAction;
use studio_auto::recogniser::Recogniser;
use studio_auto::voice::{Effect, VoiceControl};

use crate::audio::to_16k_i16;

pub struct StandbyListener<R: Recogniser> {
    rec: R,
    voice: VoiceControl,
    plan: StandbyPlan,
    /// Show-clock time of the next sample, in µs.
    clock: u64,
}

impl<R: Recogniser> StandbyListener<R> {
    pub fn new(mut rec: R, voice: VoiceControl, plan: StandbyPlan) -> Self {
        rec.set_phrases(&voice.grammar().recogniser_phrases());
        StandbyListener {
            rec,
            voice,
            plan,
            clock: 0,
        }
    }

    /// Turn the standby plan on or off for the engine according to what was heard.
    pub fn plan(&self) -> &StandbyPlan {
        &self.plan
    }

    pub fn voice(&self) -> &VoiceControl {
        &self.voice
    }

    /// One block of mono microphone audio at `rate`. Returns what the show should know: a pending
    /// confirmation to put on screen, the switch itself, or a cancel. The engine is updated for
    /// the switch.
    pub fn feed(&mut self, engine: &mut Engine, mono: &[f32], rate: u32) -> Vec<Effect> {
        let out = self.listen(mono, rate);
        self.apply(engine, &out);
        out
    }

    /// As [`feed`](Self::feed) but without the engine: for a listener thread that cannot touch
    /// it. Hand the effects to the thread that owns the engine and call [`apply`](Self::apply).
    pub fn listen(&mut self, mono: &[f32], rate: u32) -> Vec<Effect> {
        let pcm = to_16k_i16(mono, rate);
        let mut out = vec![];
        for h in self.rec.accept(self.clock, &pcm, 16_000) {
            out.extend(self.voice.hear(self.clock, &h));
        }
        self.clock += mono.len() as u64 * 1_000_000 / rate.max(1) as u64;
        out.extend(self.voice.tick(self.clock));
        out
    }

    /// The operator pressed Cancel.
    pub fn cancel(&mut self) -> Vec<Effect> {
        self.voice.cancel()
    }

    pub fn apply(&self, engine: &mut Engine, effects: &[Effect]) {
        apply_effects(&self.plan, engine, effects);
    }
}

/// Put what was decided into effect on the engine: standby on `Execute(Standby)`, back on
/// `Execute(Resume)`.
pub fn apply_effects(plan: &StandbyPlan, engine: &mut Engine, effects: &[Effect]) {
    for e in effects {
        if let Effect::Execute(a) = e {
            match a {
                VoiceAction::Standby => engine.enter_standby(plan),
                VoiceAction::Resume => engine.leave_standby(),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_audio::mixer::{Bus, Channel};
    use studio_auto::keyword::Grammar;
    use studio_auto::recogniser::FakeRecogniser;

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

    fn plan() -> StandbyPlan {
        StandbyPlan {
            duck: vec!["mic".into()],
            music_bed: Some("music".into()),
            music_gain_db: -10.0,
        }
    }

    /// Feed `secs` seconds of silence in 100 ms blocks.
    fn run(
        l: &mut StandbyListener<FakeRecogniser>,
        e: &mut Engine,
        secs: u64,
        log: &mut Vec<Effect>,
    ) {
        for _ in 0..secs * 10 {
            log.extend(l.feed(e, &[0.0; 1600], 16_000));
        }
    }

    #[test]
    fn the_phrase_goes_to_standby_after_the_cancel_window_and_another_resumes() {
        let rec = FakeRecogniser::new(&[
            (1_000_000, "studio cut the feed", 0.95),
            (12_000_000, "studio we're back", 0.95),
        ]);
        let mut l = StandbyListener::new(rec, VoiceControl::new(Grammar::default()), plan());
        let mut e = engine();
        let mut log = vec![];
        run(&mut l, &mut e, 2, &mut log);
        assert!(matches!(log[0], Effect::Confirm { .. }));
        assert!(!e.in_standby(), "still inside the cancel window");
        run(&mut l, &mut e, 5, &mut log);
        assert!(e.in_standby());
        assert!(log.contains(&Effect::Execute(VoiceAction::Standby)));
        run(&mut l, &mut e, 8, &mut log);
        assert!(!e.in_standby());
        assert_eq!(
            log.iter()
                .filter(|x| matches!(x, Effect::Execute(_)))
                .count(),
            2
        );
    }

    #[test]
    fn saying_cancel_inside_the_window_keeps_the_show_live() {
        let rec = FakeRecogniser::new(&[
            (1_000_000, "studio cut the feed", 0.95),
            (2_000_000, "studio cancel", 0.95),
        ]);
        let mut l = StandbyListener::new(rec, VoiceControl::new(Grammar::default()), plan());
        let mut e = engine();
        let mut log = vec![];
        run(&mut l, &mut e, 8, &mut log);
        assert!(log.contains(&Effect::Cancelled));
        assert!(!e.in_standby());
    }

    #[test]
    fn near_misses_and_low_confidence_do_nothing() {
        let rec = FakeRecogniser::new(&[
            (500_000, "studio cut the seed", 0.95),
            (1_500_000, "studio cut the feed", 0.3),
            (2_500_000, "cut the feed", 0.99),
        ]);
        let mut l = StandbyListener::new(rec, VoiceControl::new(Grammar::default()), plan());
        let mut e = engine();
        let mut log = vec![];
        run(&mut l, &mut e, 8, &mut log);
        assert!(log.is_empty() && !e.in_standby(), "{log:?}");
    }

    #[test]
    fn the_listener_gives_the_recogniser_the_grammar() {
        let l = StandbyListener::new(
            FakeRecogniser::default(),
            VoiceControl::new(Grammar::default()),
            plan(),
        );
        assert!(l.rec.phrases.iter().any(|p| p == "studio cut the feed"));
    }
}
