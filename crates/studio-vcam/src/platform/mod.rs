//! Per-OS back ends. Each one turns a [`crate::ring`] into a camera other programs can open.
//!
//! The platform-neutral part is [`Pump`]: a thread that reads the newest ring frame at the camera
//! rate and hands it to a [`FrameSink`] (v4l2loopback, a PipeWire pipeline, a test recorder). The
//! Windows and macOS cameras are different: the operating system's camera service loads our source
//! (a DLL or an extension) which reads the ring itself, so they have no `FrameSink`.

#[cfg(target_os = "linux")]
pub mod linux;
pub mod reader;
#[cfg(windows)]
pub mod windows;
pub mod windows_layout;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::config::VcamFormat;
use crate::ring::{Consumer, ReadOutcome, Ring};

/// Receives each frame to show, always at the format's size, BGRA.
pub trait FrameSink: Send {
    fn write(&mut self, bgra: &[u8], fmt: VcamFormat) -> std::io::Result<()>;
}

/// Counts what a pump did, for tests and the status line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PumpStats {
    pub written: u64,
    pub repeated: u64,
    pub skipped: u64,
    pub errors: u64,
}

pub struct Pump {
    stop: Arc<AtomicBool>,
    stats: Arc<Mutex<PumpStats>>,
    handle: Option<JoinHandle<()>>,
}

impl Pump {
    /// Start reading `ring` at `fmt.fps`. When no new frame arrived the previous picture is written
    /// again (consumers of a camera expect a steady rate).
    pub fn start(ring: Arc<Ring>, mut sink: Box<dyn FrameSink>) -> Pump {
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Mutex::new(PumpStats::default()));
        let (s2, st2) = (stop.clone(), stats.clone());
        let handle = std::thread::spawn(move || {
            let mut c = Consumer::new(ring.clone());
            let mut buf = Vec::new();
            let mut have = false;
            let mut next = Instant::now();
            while !s2.load(Ordering::Relaxed) {
                let fmt = ring.format();
                let mut fresh = false;
                if let ReadOutcome::Frame { skipped, .. } = c.read_latest(&mut buf) {
                    have = true;
                    fresh = true;
                    st2.lock().expect("stats").skipped += skipped;
                }
                if have && buf.len() == fmt.frame_bytes() {
                    let r = sink.write(&buf, fmt);
                    let mut s = st2.lock().expect("stats");
                    match r {
                        Ok(()) if fresh => s.written += 1,
                        Ok(()) => s.repeated += 1,
                        Err(_) => s.errors += 1,
                    }
                }
                next += Duration::from_micros(fmt.interval_us());
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                } else if now - next > Duration::from_millis(250) {
                    next = now; // fell far behind: do not burst to catch up
                }
            }
        });
        Pump {
            stop,
            stats,
            handle: Some(handle),
        }
    }

    pub fn stats(&self) -> PumpStats {
        self.stats.lock().expect("stats").clone()
    }

    pub fn stop(mut self) -> PumpStats {
        self.shutdown();
        self.stats()
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Pump {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::Producer;

    struct Rec(Arc<Mutex<Vec<(usize, u8)>>>);
    impl FrameSink for Rec {
        fn write(&mut self, bgra: &[u8], _: VcamFormat) -> std::io::Result<()> {
            self.0.lock().unwrap().push((bgra.len(), bgra[0]));
            Ok(())
        }
    }

    #[test]
    fn pump_writes_fresh_then_repeats_at_rate() {
        let fmt = VcamFormat {
            width: 160,
            height: 90,
            fps: 60,
        };
        let ring = Ring::in_memory(3, fmt, fmt);
        let log = Arc::new(Mutex::new(Vec::new()));
        let pump = Pump::start(ring.clone(), Box::new(Rec(log.clone())));
        std::thread::sleep(Duration::from_millis(50));
        let p = Producer::new(ring);
        p.push(&vec![5; fmt.frame_bytes()], 0, 0).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let st = pump.stop();
        assert_eq!(st.written, 1);
        assert!(st.repeated >= 5, "repeated {}", st.repeated);
        let l = log.lock().unwrap();
        assert!(l.iter().all(|&(n, b)| n == fmt.frame_bytes() && b == 5));
    }
}
