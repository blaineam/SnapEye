//! Host cues from the engine, sorted by who acts on them. The tick drains `Studio::take_host_cues`
//! into the bus; each part takes its own target (`guests`, `comments`, `destinations`, ...).

use std::sync::{Arc, Mutex};

use studio_core::studio::HostCue;

#[derive(Clone, Default)]
pub struct CueBus(Arc<Mutex<Vec<HostCue>>>);

impl CueBus {
    pub fn fill(&self, cues: Vec<HostCue>) {
        if cues.is_empty() {
            return;
        }
        let mut q = self.0.lock().unwrap();
        q.extend(cues);
        let over = q.len().saturating_sub(1024);
        q.drain(..over);
    }

    /// Take every cue for `target`, oldest first; the others stay.
    pub fn take(&self, target: &str) -> Vec<HostCue> {
        let mut q = self.0.lock().unwrap();
        let (mine, rest): (Vec<_>, Vec<_>) = q.drain(..).partition(|c| c.target == target);
        *q = rest;
        mine
    }
}
