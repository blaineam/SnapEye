//! An IP camera as a Studio source that looks after itself: connects, delivers pictures with a
//! timeline that keeps counting across reconnects (so ISO recordings and the edit list stay
//! consistent), reconnects with backoff when the camera drops or goes quiet, stops with a plain
//! message when the credentials are wrong, and keeps a health indicator.

use crate::rtp::AccessUnit;
use crate::rtsp::{Codec, Event, RtspConfig, RtspError, RtspSession, RtspStats, TrackInfo};
use crate::stream::Backoff;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CameraState {
    Connecting,
    Live,
    Reconnecting {
        attempt: u32,
    },
    /// Stopped for a reason retrying will not fix (the text is fit to show).
    Failed(String),
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Good,
    Fair,
    Poor,
}

/// What the indicator beside the camera shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Health {
    pub level: Level,
    pub summary: String,
    pub fps: f64,
    pub kbps: f64,
    pub loss_percent: f64,
    pub jitter_ms: f64,
    /// Rough delay the receive path adds (network jitter and any reordering hold), not the
    /// camera's own encoding delay, which only a test with a clock in the picture can measure.
    pub added_latency_ms: f64,
}

pub fn health(s: &RtspStats, expected_fps: f64, reorder_ms: f64, now: Instant) -> Health {
    let quiet = s
        .last_packet
        .is_none_or(|t| now.duration_since(t) > Duration::from_secs(2));
    let total = (s.packets + s.lost).max(1) as f64;
    let loss = s.lost as f64 * 100.0 / total;
    let level = if quiet || loss > 5.0 || (s.fps > 0.0 && s.fps < expected_fps * 0.6) {
        Level::Poor
    } else if loss > 0.5 || s.jitter_ms > 30.0 || (s.fps > 0.0 && s.fps < expected_fps * 0.9) {
        Level::Fair
    } else {
        Level::Good
    };
    let summary = match level {
        _ if quiet => "No pictures arriving".to_owned(),
        Level::Good => "Steady".to_owned(),
        Level::Fair => format!(
            "Some network trouble ({loss:.1}% lost, {:.0} ms jitter)",
            s.jitter_ms
        ),
        Level::Poor => format!(
            "Poor connection ({loss:.1}% lost, {:.0} frames a second)",
            s.fps
        ),
    };
    Health {
        level,
        summary,
        fps: s.fps,
        kbps: s.kbps,
        loss_percent: loss,
        jitter_ms: s.jitter_ms,
        added_latency_ms: s.jitter_ms * 2.0 + reorder_ms,
    }
}

pub enum CameraEvent {
    /// The camera's streams, on every (re)connection.
    Tracks(Vec<TrackInfo>),
    /// A picture on the source's own continuous timeline.
    Picture {
        pts_ms: u64,
        codec: Codec,
        unit: AccessUnit,
    },
    Audio {
        pts_ms: u64,
        payload: Vec<u8>,
    },
    State(CameraState),
}

pub struct CameraSource {
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<CameraState>>,
    stats: Arc<Mutex<RtspStats>>,
    cfg: RtspConfig,
    thread: Option<JoinHandle<()>>,
}

impl CameraSource {
    pub fn start(
        cfg: RtspConfig,
        backoff: Backoff,
        mut on_event: impl FnMut(CameraEvent) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(CameraState::Connecting));
        let stats = Arc::new(Mutex::new(RtspStats::default()));
        let (s2, st2, ss2, cfg2) = (stop.clone(), state.clone(), stats.clone(), cfg.clone());
        let thread = std::thread::spawn(move || {
            let set = |on_event: &mut dyn FnMut(CameraEvent), s: CameraState| {
                *st2.lock().unwrap() = s.clone();
                on_event(CameraEvent::State(s));
            };
            let mut attempt = 0u32;
            // The timeline keeps counting across connections.
            let mut offset_ms: u64 = 0;
            let mut last_pts: Option<u64> = None;
            let mut frame_gap_ms: u64 = 33;
            while !s2.load(Ordering::Relaxed) {
                match RtspSession::connect(&cfg2) {
                    Ok(session) => {
                        let codec = session
                            .tracks
                            .iter()
                            .find(|t| t.video)
                            .map(|t| t.codec.clone())
                            .unwrap_or(Codec::H264);
                        on_event(CameraEvent::Tracks(session.tracks.clone()));
                        set(&mut on_event, CameraState::Live);
                        let mut first = true;
                        let mut prev_in_session: Option<u32> = None;
                        'play: while !s2.load(Ordering::Relaxed) {
                            *ss2.lock().unwrap() = session.stats();
                            match session.next(Duration::from_millis(100)) {
                                Some(Event::Video { pts_ms, unit }) => {
                                    attempt = 0;
                                    if first {
                                        // A new connection continues one frame after the last picture.
                                        offset_ms = last_pts.map_or(0, |l| l + frame_gap_ms);
                                        first = false;
                                    }
                                    if let Some(p) = prev_in_session {
                                        if pts_ms > p {
                                            frame_gap_ms = u64::from(pts_ms - p).clamp(1, 1000);
                                        }
                                    }
                                    prev_in_session = Some(pts_ms);
                                    let pts = offset_ms + u64::from(pts_ms);
                                    last_pts = Some(pts);
                                    on_event(CameraEvent::Picture {
                                        pts_ms: pts,
                                        codec: codec.clone(),
                                        unit,
                                    });
                                }
                                Some(Event::Audio { pts_ms, payload }) => {
                                    on_event(CameraEvent::Audio {
                                        pts_ms: offset_ms + u64::from(pts_ms),
                                        payload,
                                    })
                                }
                                Some(Event::Ended(_)) => break 'play,
                                Some(Event::Tracks(_)) | None => {}
                            }
                        }
                    }
                    Err(RtspError::Unauthorized) => {
                        set(&mut on_event, CameraState::Failed("The camera did not accept the user name or password. Check them in the camera's settings page.".into()));
                        return;
                    }
                    Err(e @ (RtspError::Unsupported(_) | RtspError::BadUrl(_))) => {
                        set(&mut on_event, CameraState::Failed(e.to_string()));
                        return;
                    }
                    Err(_) => {}
                }
                if s2.load(Ordering::Relaxed) {
                    break;
                }
                attempt += 1;
                set(&mut on_event, CameraState::Reconnecting { attempt });
                let until = Instant::now() + backoff.delay(attempt);
                while Instant::now() < until && !s2.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            set(&mut on_event, CameraState::Stopped);
        });
        Self {
            stop,
            state,
            stats,
            cfg,
            thread: Some(thread),
        }
    }

    pub fn state(&self) -> CameraState {
        self.state.lock().unwrap().clone()
    }

    pub fn health(&self, expected_fps: f64) -> Health {
        let reorder_ms = self.cfg.reorder_packets as f64 * 2.0;
        health(
            &self.stats.lock().unwrap(),
            expected_fps,
            reorder_ms,
            Instant::now(),
        )
    }
}

impl Drop for CameraSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(packets: u64, lost: u64, jitter: f64, fps: f64) -> RtspStats {
        RtspStats {
            packets,
            lost,
            jitter_ms: jitter,
            fps,
            last_packet: Some(Instant::now()),
            ..Default::default()
        }
    }

    #[test]
    fn the_indicator_follows_loss_jitter_and_frame_rate() {
        let now = Instant::now();
        assert_eq!(
            health(&stats(1000, 0, 2.0, 30.0), 30.0, 0.0, now).level,
            Level::Good
        );
        assert_eq!(
            health(&stats(1000, 10, 2.0, 30.0), 30.0, 0.0, now).level,
            Level::Fair
        );
        assert_eq!(
            health(&stats(1000, 0, 60.0, 30.0), 30.0, 0.0, now).level,
            Level::Fair
        );
        assert_eq!(
            health(&stats(1000, 100, 2.0, 30.0), 30.0, 0.0, now).level,
            Level::Poor
        );
        assert_eq!(
            health(&stats(1000, 0, 2.0, 10.0), 30.0, 0.0, now).level,
            Level::Poor
        );
        let mut quiet = stats(1000, 0, 0.0, 30.0);
        quiet.last_packet = Some(now - Duration::from_secs(5));
        let h = health(&quiet, 30.0, 0.0, now);
        assert_eq!(
            (h.level, h.summary.as_str()),
            (Level::Poor, "No pictures arriving")
        );
        assert_eq!(
            health(&stats(1000, 0, 10.0, 30.0), 30.0, 8.0, now).added_latency_ms,
            28.0
        );
    }
}
