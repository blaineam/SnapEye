//! Standby and resume by voice: the state machine between a spoken command and the switch.
//!
//! A recognised command does not act at once. It waits out the cancel window (with an on-screen
//! confirmation the operator can cancel, or the cancel phrase), then takes effect. Commands that
//! make no sense in the current state (resume while live) are ignored.

use studio_core::time::Micros;

use crate::keyword::{match_phrase, Grammar, Hypothesis, VoiceAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Live,
    Standby,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub action: VoiceAction,
    pub deadline: Micros,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Show "going to standby in N seconds, cancel?" until `deadline`.
    Confirm {
        action: VoiceAction,
        deadline: Micros,
    },
    /// Do it now.
    Execute(VoiceAction),
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct VoiceControl {
    grammar: Grammar,
    phase: Phase,
    pending: Option<Pending>,
}

impl VoiceControl {
    pub fn new(grammar: Grammar) -> Self {
        VoiceControl {
            grammar,
            phase: Phase::Live,
            pending: None,
        }
    }

    pub fn grammar(&self) -> &Grammar {
        &self.grammar
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn pending(&self) -> Option<&Pending> {
        self.pending.as_ref()
    }

    /// Tell the machine the show went to or left standby by other means (a button).
    pub fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.pending = None;
    }

    /// A recogniser produced text.
    pub fn hear(&mut self, now: Micros, h: &Hypothesis) -> Vec<Effect> {
        let Some(m) = match_phrase(&self.grammar, h) else {
            return vec![];
        };
        match m.action {
            VoiceAction::Cancel => self.cancel(),
            a @ (VoiceAction::Standby | VoiceAction::Resume) => {
                let sensible = matches!(
                    (&a, self.phase),
                    (VoiceAction::Standby, Phase::Live) | (VoiceAction::Resume, Phase::Standby)
                );
                if !sensible || self.pending.is_some() {
                    return vec![];
                }
                let deadline = now.saturating_add(self.grammar.cancel_window_us);
                self.pending = Some(Pending {
                    action: a.clone(),
                    deadline,
                });
                vec![Effect::Confirm {
                    action: a,
                    deadline,
                }]
            }
            custom @ VoiceAction::Custom { .. } => {
                if self.pending.is_some() {
                    return vec![];
                }
                vec![Effect::Execute(custom)]
            }
        }
    }

    /// Cancel a pending command (the operator pressed Cancel, or said the cancel phrase).
    pub fn cancel(&mut self) -> Vec<Effect> {
        if self.pending.take().is_some() {
            vec![Effect::Cancelled]
        } else {
            vec![]
        }
    }

    /// Let time pass: a command whose window has closed takes effect.
    pub fn tick(&mut self, now: Micros) -> Vec<Effect> {
        match &self.pending {
            Some(p) if now >= p.deadline => {
                let a = p.action.clone();
                self.pending = None;
                self.phase = if a == VoiceAction::Standby {
                    Phase::Standby
                } else {
                    Phase::Live
                };
                vec![Effect::Execute(a)]
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_core::time::secs;

    fn h(text: &str, at: Micros) -> Hypothesis {
        Hypothesis {
            text: text.into(),
            confidence: 0.9,
            at,
        }
    }

    #[test]
    fn standby_waits_out_the_window_then_executes() {
        let mut v = VoiceControl::new(Grammar::default());
        let e = v.hear(secs(10), &h("studio cut the feed", secs(10)));
        assert_eq!(
            e,
            [Effect::Confirm {
                action: VoiceAction::Standby,
                deadline: secs(13)
            }]
        );
        assert!(v.tick(secs(12)).is_empty());
        assert_eq!(
            v.phase(),
            Phase::Live,
            "not on standby until the window closes"
        );
        assert_eq!(v.tick(secs(13)), [Effect::Execute(VoiceAction::Standby)]);
        assert_eq!(v.phase(), Phase::Standby);
        assert!(v.tick(secs(99)).is_empty());
    }

    #[test]
    fn the_cancel_phrase_and_the_button_both_cancel() {
        let mut v = VoiceControl::new(Grammar::default());
        v.hear(0, &h("studio cut the feed", 0));
        assert_eq!(
            v.hear(secs(1), &h("studio cancel", secs(1))),
            [Effect::Cancelled]
        );
        assert!(v.tick(secs(10)).is_empty());
        assert_eq!(v.phase(), Phase::Live);
        v.hear(secs(20), &h("studio cut the feed", secs(20)));
        assert_eq!(v.cancel(), [Effect::Cancelled]);
        assert!(v.cancel().is_empty(), "nothing left to cancel");
    }

    #[test]
    fn resume_works_only_from_standby_and_standby_only_from_live() {
        let mut v = VoiceControl::new(Grammar::default());
        assert!(
            v.hear(0, &h("studio we're back", 0)).is_empty(),
            "resume while live is ignored"
        );
        v.set_phase(Phase::Standby);
        assert!(
            v.hear(0, &h("studio cut the feed", 0)).is_empty(),
            "standby while on standby is ignored"
        );
        assert_eq!(v.hear(secs(5), &h("studio we're back", secs(5))).len(), 1);
        assert_eq!(v.tick(secs(8)), [Effect::Execute(VoiceAction::Resume)]);
        assert_eq!(v.phase(), Phase::Live);
    }

    #[test]
    fn repeats_while_pending_do_not_extend_or_stack() {
        let mut v = VoiceControl::new(Grammar::default());
        v.hear(0, &h("studio cut the feed", 0));
        assert!(v
            .hear(secs(1), &h("studio cut the feed", secs(1)))
            .is_empty());
        assert_eq!(v.pending().unwrap().deadline, secs(3));
        assert!(v.hear(secs(1), &h("studio we're back", secs(1))).is_empty());
    }

    #[test]
    fn nothing_that_is_not_a_command_does_anything() {
        let mut v = VoiceControl::new(Grammar::default());
        for t in [
            "good morning everyone",
            "let us pray",
            "we should cut the feed",
        ] {
            assert!(v.hear(0, &h(t, 0)).is_empty());
        }
        assert!(v.pending().is_none());
    }

    #[test]
    fn a_button_press_that_changes_phase_drops_a_pending_command() {
        let mut v = VoiceControl::new(Grammar::default());
        v.hear(0, &h("studio cut the feed", 0));
        v.set_phase(Phase::Standby);
        assert!(v.pending().is_none());
        assert!(v.tick(secs(10)).is_empty());
    }

    #[test]
    fn custom_actions_pass_straight_through() {
        let mut g = Grammar::default();
        g.phrases.push(crate::keyword::Phrase {
            id: "m".into(),
            text: "music on".into(),
            action: VoiceAction::Custom {
                name: "music".into(),
            },
        });
        let mut v = VoiceControl::new(g);
        assert_eq!(
            v.hear(0, &h("studio music on", 0)),
            [Effect::Execute(VoiceAction::Custom {
                name: "music".into()
            })]
        );
    }
}
