//! What a camera source (the Windows media source DLL, the macOS extension's Rust twin, a feeder)
//! does with the ring: open it whenever it appears, keep the newest picture, and give back a BGRA
//! frame in exactly the size the camera app asked for, with the no-signal card whenever the
//! producer is gone, stopped or silent.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::card;
use crate::config::VcamFormat;
use crate::ring::{Consumer, ReadOutcome, Ring};
use crate::transform;

/// How long the write count may stand still before the picture is replaced by the card.
pub const STALE_AFTER: Duration = Duration::from_millis(1500);

pub struct RingReader {
    path: PathBuf,
    consumer: Option<Consumer>,
    ring: Option<std::sync::Arc<Ring>>,
    buf: Vec<u8>,
    have: bool,
    last_fmt: VcamFormat,
    last_count: u64,
    last_change: Instant,
    last_open_try: Option<Instant>,
}

impl RingReader {
    pub fn new(path: PathBuf, now: Instant) -> Self {
        RingReader {
            path,
            consumer: None,
            ring: None,
            buf: Vec::new(),
            have: false,
            last_fmt: VcamFormat::DEFAULT,
            last_count: 0,
            last_change: now,
            last_open_try: None,
        }
    }

    fn ensure_open(&mut self, now: Instant) {
        if self.ring.is_some() {
            return;
        }
        if self
            .last_open_try
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
        {
            return;
        }
        self.last_open_try = Some(now);
        if let Ok(r) = Ring::open_file_readonly(&self.path) {
            self.last_count = r.write_count();
            self.last_change = now;
            self.consumer = Some(Consumer::new(r.clone()));
            self.ring = Some(r);
        }
    }

    /// True when the picture the next [`RingReader::frame`] returns comes from the producer.
    pub fn live(&self, now: Instant) -> bool {
        self.have
            && self.ring.as_ref().is_some_and(|r| !r.stopped())
            && now.duration_since(self.last_change) <= STALE_AFTER
    }

    /// The camera picture for `target` (BGRA, `target.frame_bytes()` long).
    pub fn frame(&mut self, target: VcamFormat, now: Instant) -> Vec<u8> {
        self.ensure_open(now);
        if let (Some(c), Some(r)) = (self.consumer.as_mut(), self.ring.as_ref()) {
            if let ReadOutcome::Frame { format, .. } = c.read_latest(&mut self.buf) {
                self.have = true;
                self.last_fmt = format;
            }
            let wc = r.write_count();
            if wc != self.last_count {
                self.last_count = wc;
                self.last_change = now;
            }
        }
        if !self.live(now) {
            return card::no_signal(target, "SnapEye Camera");
        }
        let f = self.last_fmt;
        if self.buf.len() != f.frame_bytes() {
            return card::no_signal(target, "SnapEye Camera");
        }
        transform::fit_letterbox(
            &self.buf,
            f.width as usize,
            f.height as usize,
            target.width as usize,
            target.height as usize,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::Producer;

    fn fmt() -> VcamFormat {
        VcamFormat {
            width: 160,
            height: 90,
            fps: 30,
        }
    }

    #[test]
    fn card_until_producer_appears_then_picture_then_card_when_stale_or_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("r.ring");
        let t0 = Instant::now();
        let mut rd = RingReader::new(path.clone(), t0);
        let target = VcamFormat {
            width: 320,
            height: 180,
            fps: 30,
        };
        assert!(card::looks_like_no_signal(&rd.frame(target, t0), target));

        let ring = Ring::create_file(&path, 3, fmt(), fmt()).unwrap();
        let p = Producer::new(ring);
        let t1 = t0 + Duration::from_secs(1);
        assert!(card::looks_like_no_signal(&rd.frame(target, t1), target)); // opened, nothing sent yet
        p.push(&card::test_pattern(fmt(), 1), 0, 0).unwrap();
        let t2 = t1 + Duration::from_millis(100);
        let f = rd.frame(target, t2);
        assert!(!card::looks_like_no_signal(&f, target));
        let (x, y) = card::quadrant_centre(target, 3);
        assert_eq!(
            &f[(y * 320 + x) * 4..(y * 320 + x) * 4 + 3],
            &[255, 255, 255]
        );
        // silence: stale
        assert!(card::looks_like_no_signal(
            &rd.frame(target, t2 + Duration::from_secs(3)),
            target
        ));
        // new frame brings it back, then a clean close shows the card at once
        p.push(&card::test_pattern(fmt(), 2), 1, 1).unwrap();
        let t3 = t2 + Duration::from_secs(4);
        assert!(!card::looks_like_no_signal(&rd.frame(target, t3), target));
        p.close();
        assert!(card::looks_like_no_signal(&rd.frame(target, t3), target));
    }
}
