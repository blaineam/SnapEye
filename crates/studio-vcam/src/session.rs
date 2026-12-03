//! The running camera: takes finished pictures from SnapEye, makes them the camera's format
//! (letterbox, mirror/flip, BGRA), publishes them to the ring, and shows the no-signal card when
//! the feed stops. One clean on/off.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::card;
use crate::config::{Mirror, VcamConfig, VcamFormat};
use crate::health::{Health, HealthTracker};
use crate::ring::{Producer, Ring, RingError};
use crate::transform;

/// No frame for this long and readers get the no-signal card.
pub const NO_SIGNAL_AFTER: Duration = Duration::from_millis(750);

pub struct Session {
    cfg: VcamConfig,
    producer: Producer,
    health: HealthTracker,
    start: Instant,
    last_push: Option<Instant>,
    showing_card: bool,
    pub frames_sent: u64,
}

impl Session {
    /// Start feeding `ring`. The ring must be big enough for the configured format.
    pub fn start(ring: Arc<Ring>, cfg: VcamConfig, now: Instant) -> Result<Session, RingError> {
        let cfg = VcamConfig {
            format: cfg.format.clamped(),
            ..cfg
        };
        let producer = Producer::new(ring);
        producer.set_format(cfg.format)?;
        let mut health = HealthTracker::new(NO_SIGNAL_AFTER);
        health.set_running(true);
        let mut s = Session {
            cfg,
            producer,
            health,
            start: now,
            last_push: None,
            showing_card: false,
            frames_sent: 0,
        };
        s.push_card(now)?; // readers never see an empty ring
        Ok(s)
    }

    pub fn config(&self) -> &VcamConfig {
        &self.cfg
    }

    fn micros(&self, now: Instant) -> u64 {
        now.duration_since(self.start).as_micros() as u64
    }

    fn push_card(&mut self, now: Instant) -> Result<(), RingError> {
        let c = card::no_signal(self.cfg.format, &self.cfg.name);
        self.producer.push(&c, self.micros(now), self.micros(now))?;
        self.showing_card = true;
        Ok(())
    }

    /// Send one picture (RGBA, any size; it is letterboxed to the camera format).
    pub fn send_rgba(
        &mut self,
        rgba: &[u8],
        w: u32,
        h: u32,
        now: Instant,
    ) -> Result<(), RingError> {
        let f = self.cfg.format;
        let mut px = transform::fit_letterbox(
            rgba,
            w as usize,
            h as usize,
            f.width as usize,
            f.height as usize,
        );
        transform::swap_rb(&mut px);
        self.send_prepared(px, now)
    }

    /// Send one picture (BGRA, any size; letterboxed to the camera format).
    pub fn send_bgra_fit(
        &mut self,
        bgra: &[u8],
        w: u32,
        h: u32,
        now: Instant,
    ) -> Result<(), RingError> {
        let f = self.cfg.format;
        let px = transform::fit_letterbox(
            bgra,
            w as usize,
            h as usize,
            f.width as usize,
            f.height as usize,
        );
        self.send_prepared(px, now)
    }

    /// Send one picture already in the camera size, BGRA.
    pub fn send_bgra(&mut self, bgra: &[u8], now: Instant) -> Result<(), RingError> {
        self.send_prepared(bgra.to_vec(), now)
    }

    fn send_prepared(&mut self, mut px: Vec<u8>, now: Instant) -> Result<(), RingError> {
        let f = self.cfg.format;
        transform::mirror_flip(
            &mut px,
            f.width as usize,
            f.height as usize,
            self.cfg.mirror,
        );
        self.producer
            .push(&px, self.micros(now), self.micros(now))?;
        self.last_push = Some(now);
        self.showing_card = false;
        self.frames_sent += 1;
        self.health.frame_sent(now);
        Ok(())
    }

    /// Call at least a few times a second: keeps the heartbeat and swaps in the no-signal card when
    /// the feed has gone quiet.
    pub fn tick(&mut self, now: Instant) -> Result<(), RingError> {
        self.health.set_readers(self.producer.ring().readers());
        let quiet = self
            .last_push
            .is_none_or(|t| now.duration_since(t) > NO_SIGNAL_AFTER);
        if quiet {
            // Repeat the card at the camera rate so readers keep getting timestamps.
            self.push_card(now)?;
        } else {
            self.producer.beat(self.micros(now));
        }
        Ok(())
    }

    pub fn set_mirror(&mut self, m: Mirror) {
        self.cfg.mirror = m;
    }

    pub fn set_format(&mut self, f: VcamFormat, now: Instant) -> Result<(), RingError> {
        self.cfg.format = f.clamped();
        self.producer.set_format(self.cfg.format)?;
        self.push_card(now)
    }

    pub fn health(&mut self, now: Instant) -> Health {
        self.health.set_readers(self.producer.ring().readers());
        self.health.health(now)
    }

    pub fn showing_no_signal(&self) -> bool {
        self.showing_card
    }

    /// Clean off: readers see the no-signal card then the stopped flag.
    pub fn stop(mut self) {
        self.health.set_running(false);
        let _ = self.push_card(Instant::now());
        self.producer.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::{Consumer, ReadOutcome};

    fn fmt() -> VcamFormat {
        VcamFormat {
            width: 320,
            height: 180,
            fps: 30,
        }
    }

    fn setup() -> (Arc<Ring>, Session, Instant) {
        let ring = Ring::in_memory(3, fmt(), fmt());
        let t0 = Instant::now();
        let s = Session::start(
            ring.clone(),
            VcamConfig {
                format: fmt(),
                ..Default::default()
            },
            t0,
        )
        .unwrap();
        (ring, s, t0)
    }

    fn latest(c: &mut Consumer) -> Vec<u8> {
        let mut b = Vec::new();
        assert!(
            matches!(c.read_latest(&mut b), ReadOutcome::Frame { .. }),
            "no frame"
        );
        b
    }

    #[test]
    fn starts_on_card_then_shows_pictures_then_card_again() {
        let (ring, mut s, t0) = setup();
        let mut c = Consumer::new(ring);
        assert!(s.showing_no_signal());
        assert_eq!(s.health(t0), Health::NoSignal);
        let rgba = card::test_pattern(fmt(), 0)
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], 255])
            .collect::<Vec<u8>>();
        s.send_rgba(&rgba, 320, 180, t0 + Duration::from_millis(10))
            .unwrap();
        assert!(!s.showing_no_signal());
        let got = latest(&mut c);
        let (x, y) = card::quadrant_centre(fmt(), 0);
        assert_eq!(
            &got[(y * 320 + x) * 4..(y * 320 + x) * 4 + 3],
            &card::QUADRANTS[0]
        );
        // feed stops
        s.tick(t0 + Duration::from_secs(2)).unwrap();
        assert!(s.showing_no_signal());
        assert!(card::looks_like_no_signal(&latest(&mut c), fmt()));
    }

    #[test]
    fn mirror_and_size_change_apply() {
        let (ring, mut s, t0) = setup();
        let mut c = Consumer::new(ring.clone());
        s.set_mirror(Mirror {
            horizontal: true,
            vertical: false,
        });
        s.send_bgra(&card::test_pattern(fmt(), 0), t0).unwrap();
        let got = latest(&mut c);
        let (x, y) = card::quadrant_centre(fmt(), 0);
        // red quadrant is now on the right
        let i = (y * 320 + (320 - 1 - x)) * 4;
        assert_eq!(&got[i..i + 3], &card::QUADRANTS[0]);
        s.set_format(
            VcamFormat {
                width: 160,
                height: 90,
                fps: 30,
            },
            t0,
        )
        .unwrap();
        assert_eq!(ring.format().width, 160);
        assert_eq!(latest(&mut c).len(), 160 * 90 * 4);
    }

    #[test]
    fn stop_sets_stopped_flag() {
        let (ring, s, _) = setup();
        assert!(!ring.stopped());
        s.stop();
        assert!(ring.stopped());
    }
}
