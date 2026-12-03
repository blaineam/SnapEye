//! Health states shown in the status line and the on-air indicator.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    /// Not running (or uninstalled).
    Off,
    /// Registered but no application is reading it yet.
    Idle,
    /// Frames are flowing and at least one reader is attached.
    Live,
    /// The producer stopped sending: readers see the no-signal card.
    NoSignal,
    /// The camera source is not installed or approved (macOS approval, older Windows, no v4l2loopback).
    Unavailable,
}

impl Health {
    pub fn text(&self) -> &'static str {
        match self {
            Health::Off => "Virtual camera off",
            Health::Idle => "Virtual camera on, no app is using it yet",
            Health::Live => "Virtual camera live",
            Health::NoSignal => "Virtual camera on, showing the no-signal card",
            Health::Unavailable => "Virtual camera not available on this computer",
        }
    }

    /// Whether the on-air indicator should light.
    pub fn indicator_on(&self) -> bool {
        matches!(self, Health::Live | Health::Idle | Health::NoSignal)
    }
}

/// Derives [`Health`] from what the producer and readers do. Time is passed in so tests are exact.
pub struct HealthTracker {
    running: bool,
    available: bool,
    last_frame: Option<Instant>,
    readers: u32,
    timeout: Duration,
}

impl HealthTracker {
    pub fn new(timeout: Duration) -> Self {
        Self {
            running: false,
            available: true,
            last_frame: None,
            readers: 0,
            timeout,
        }
    }
    pub fn set_running(&mut self, on: bool) {
        self.running = on;
        if !on {
            self.last_frame = None;
        }
    }
    pub fn set_available(&mut self, a: bool) {
        self.available = a;
    }
    pub fn frame_sent(&mut self, now: Instant) {
        self.last_frame = Some(now);
    }
    pub fn set_readers(&mut self, n: u32) {
        self.readers = n;
    }
    pub fn health(&self, now: Instant) -> Health {
        if !self.available {
            return Health::Unavailable;
        }
        if !self.running {
            return Health::Off;
        }
        match self.last_frame {
            Some(t) if now.duration_since(t) <= self.timeout => {
                if self.readers > 0 {
                    Health::Live
                } else {
                    Health::Idle
                }
            }
            _ => Health::NoSignal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_through_states() {
        let t0 = Instant::now();
        let mut h = HealthTracker::new(Duration::from_millis(500));
        assert_eq!(h.health(t0), Health::Off);
        h.set_running(true);
        assert_eq!(h.health(t0), Health::NoSignal);
        h.frame_sent(t0);
        assert_eq!(h.health(t0), Health::Idle);
        h.set_readers(2);
        assert_eq!(h.health(t0), Health::Live);
        assert_eq!(h.health(t0 + Duration::from_secs(2)), Health::NoSignal);
        h.set_available(false);
        assert_eq!(h.health(t0), Health::Unavailable);
        assert!(!Health::Off.indicator_on());
        assert!(Health::Live.indicator_on());
    }
}
