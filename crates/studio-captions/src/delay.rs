//! Holding cues so captions can be shown against a delayed program.

use crate::cue::{Cue, Micros};

/// Cues in undelayed show time, queried in delayed program time. A provisional cue is replaced by
/// whatever arrives with the same id.
#[derive(Default)]
pub struct CueBuffer {
    cues: Vec<Cue>,
    delay_us: Micros,
}

impl CueBuffer {
    pub fn new(delay_us: Micros) -> Self {
        CueBuffer {
            cues: vec![],
            delay_us,
        }
    }

    pub fn set_delay(&mut self, delay_us: Micros) {
        self.delay_us = delay_us;
    }

    pub fn delay_us(&self) -> Micros {
        self.delay_us
    }

    /// Add a cue. A provisional cue with the same id is dropped; finals of one utterance (which
    /// share the first cue's id only) are all kept.
    pub fn push(&mut self, cue: Cue) {
        self.cues.retain(|c| !(c.provisional && c.id == cue.id));
        if cue.provisional {
            self.cues.push(cue);
        } else {
            let at = self.cues.partition_point(|c| c.start_us <= cue.start_us);
            self.cues.insert(at, cue);
        }
    }

    /// The cue on screen at program time `t` (the program is `delay_us` behind the show).
    pub fn active(&self, program_time: Micros) -> Option<&Cue> {
        let show = program_time.checked_sub(self.delay_us)?;
        self.cues
            .iter()
            .rev()
            .find(|c| c.start_us <= show && show < c.end_us)
    }

    /// Everything final, shifted to program time (what a sidecar file of the recording holds).
    pub fn finals_shifted(&self) -> Vec<Cue> {
        self.cues
            .iter()
            .filter(|c| !c.provisional)
            .map(|c| c.shifted(self.delay_us))
            .collect()
    }

    /// Forget cues that ended before `program_time` (keeps memory flat in a long show).
    pub fn prune(&mut self, program_time: Micros) {
        let d = self.delay_us;
        self.cues.retain(|c| c.end_us + d > program_time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(id: u64, s: u64, e: u64, p: bool) -> Cue {
        Cue {
            id,
            start_us: s,
            end_us: e,
            text: format!("c{id}"),
            provisional: p,
        }
    }

    #[test]
    fn captions_appear_when_the_delayed_program_reaches_the_speech() {
        let mut b = CueBuffer::new(5_000_000);
        b.push(cue(1, 1_000_000, 3_000_000, false));
        assert!(
            b.active(1_000_000).is_none(),
            "the program has not got there yet"
        );
        assert!(b.active(5_900_000).is_none());
        assert_eq!(b.active(6_000_000).unwrap().id, 1);
        assert!(b.active(8_000_000).is_none());
    }

    #[test]
    fn a_final_replaces_its_provisional() {
        let mut b = CueBuffer::new(0);
        b.push(cue(7, 0, 1_500_000, true));
        b.push(cue(7, 100_000, 2_000_000, false));
        assert_eq!(b.active(500_000).unwrap().text, "c7");
        assert!(!b.active(500_000).unwrap().provisional);
        assert_eq!(b.finals_shifted().len(), 1);
    }

    #[test]
    fn the_sidecar_is_in_program_time() {
        let mut b = CueBuffer::new(10_000_000);
        b.push(cue(1, 2_000_000, 3_000_000, false));
        let f = b.finals_shifted();
        assert_eq!((f[0].start_us, f[0].end_us), (12_000_000, 13_000_000));
    }

    #[test]
    fn old_cues_are_pruned() {
        let mut b = CueBuffer::new(0);
        b.push(cue(1, 0, 1_000_000, false));
        b.push(cue(2, 5_000_000, 6_000_000, false));
        b.prune(3_000_000);
        assert!(b.active(500_000).is_none() && b.active(5_500_000).is_some());
    }
}
