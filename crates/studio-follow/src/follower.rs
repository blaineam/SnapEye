//! What the autopilot controller needs from a tracker, so songs, sermons and scripts all plug in.

use crate::model::{Estimate, Micros, Moved, TimedWord};
use crate::song::SongTracker;

pub trait Follower {
    /// Feed one recognised word; `Some` when the committed place changes to another slide.
    fn push(&mut self, w: &TimedWord) -> Option<Moved>;
    /// The operator moved the show to this slide: continue from there.
    fn relocate(&mut self, slide: usize);
    /// Forget everything: back to the start of the event.
    fn reset(&mut self);
    /// The committed place, if any.
    fn place(&self) -> Option<Estimate>;
    /// The best guess right now (may differ from the committed place while evidence builds).
    fn guess(&self) -> Option<Estimate>;
    /// Time passes with no words (a spoken reference may now be complete).
    fn tick(&mut self, _now: Micros) -> Option<Moved> {
        None
    }
}

impl Follower for SongTracker {
    fn push(&mut self, w: &TimedWord) -> Option<Moved> {
        SongTracker::push(self, w)
    }
    fn relocate(&mut self, slide: usize) {
        SongTracker::relocate(self, slide)
    }
    fn reset(&mut self) {
        SongTracker::reset(self)
    }
    fn place(&self) -> Option<Estimate> {
        self.committed_estimate()
    }
    fn guess(&self) -> Option<Estimate> {
        self.estimate()
    }
}
