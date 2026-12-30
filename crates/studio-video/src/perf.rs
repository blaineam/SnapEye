//! Where the time of a picture goes, from the camera to the file: one small meter per stage, added to by whichever thread does the
//! work and read (and cleared) every five seconds by the host's diary (`-SNAPEYE_DIAG`). A few atomic additions a picture, so they
//! are always counted; nothing is printed without the diary.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// One stage's count, total and longest time since it was last read.
#[derive(Default)]
pub struct Stage {
    n: AtomicU64,
    total_us: AtomicU64,
    max_us: AtomicU64,
}

/// What a [`Stage`] held.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub n: u64,
    pub mean_ms: f64,
    pub max_ms: f64,
}

impl Stage {
    pub const fn new() -> Stage {
        Stage {
            n: AtomicU64::new(0),
            total_us: AtomicU64::new(0),
            max_us: AtomicU64::new(0),
        }
    }

    pub fn add(&self, d: Duration) {
        let us = d.as_micros() as u64;
        self.n.fetch_add(1, Relaxed);
        self.total_us.fetch_add(us, Relaxed);
        self.max_us.fetch_max(us, Relaxed);
    }

    /// Run `f`, counting how long it took.
    pub fn time<T>(&self, f: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let r = f();
        self.add(t.elapsed());
        r
    }

    /// What was counted since the last call, and start again.
    pub fn take(&self) -> Reading {
        let n = self.n.swap(0, Relaxed);
        let total = self.total_us.swap(0, Relaxed);
        Reading {
            n,
            mean_ms: total as f64 / 1000.0 / n.max(1) as f64,
            max_ms: self.max_us.swap(0, Relaxed) as f64 / 1000.0,
        }
    }
}

impl std::fmt::Display for Reading {
    /// `mean/longest`, in milliseconds, or `-` when the stage did not run.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.n == 0 {
            return write!(f, "-");
        }
        write!(f, "{:.1}/{:.0}", self.mean_ms, self.max_ms)
    }
}

/// The stages of one picture, in the order it meets them.
#[derive(Default)]
pub struct Stages {
    /// A camera's picture made upright RGBA for the engine (the camera's thread).
    pub convert: Stage,
    /// The camera's thread waiting to hand it over.
    pub hand_over: Stage,
    /// Sending the new source pictures to the GPU.
    pub upload: Stage,
    /// Telling the GPU to draw the program, the operator's view and the preview.
    pub draw: Stage,
    /// Waiting for the GPU to finish them all.
    pub gpu: Stage,
    /// Copying the finished pictures out of the GPU's memory.
    pub read_back: Stage,
    /// One whole turn of the engine.
    pub tick: Stage,
    /// The engine waiting for room in the program file's queue (the encoder is behind).
    pub queue_wait: Stage,
    /// A picture of the program file: turned to the encoder's byte order, and taken by the writer.
    pub program_swap: Stage,
    pub program_write: Stage,
    /// The same for the sources' own files.
    pub source_swap: Stage,
    pub source_write: Stage,
    /// Pictures left out of a source's own file because its encoder was behind.
    pub source_left_out: AtomicU64,
    /// The most pictures that waited for a file's encoder at once.
    pub queue_most: AtomicU64,
}

/// The process's meters (one engine runs at a time in the apps).
pub static STAGES: Stages = Stages {
    convert: Stage::new(),
    hand_over: Stage::new(),
    upload: Stage::new(),
    draw: Stage::new(),
    gpu: Stage::new(),
    read_back: Stage::new(),
    tick: Stage::new(),
    queue_wait: Stage::new(),
    program_swap: Stage::new(),
    program_write: Stage::new(),
    source_swap: Stage::new(),
    source_write: Stage::new(),
    source_left_out: AtomicU64::new(0),
    queue_most: AtomicU64::new(0),
};

impl Stages {
    /// The diary's line for the last `secs` seconds: what the program is made at and its rate, how many pictures were drawn of
    /// those the rate allows, and every stage as `mean/longest` ms. Clears the meters.
    pub fn line(&self, secs: f64, size: (u32, u32), rate: f64, recording: bool) -> String {
        let tick = self.tick.take();
        let (convert, hand_over) = (self.convert.take(), self.hand_over.take());
        let (upload, draw) = (self.upload.take(), self.draw.take());
        let (gpu, read_back) = (self.gpu.take(), self.read_back.take());
        let (wait, ps, pw) = (
            self.queue_wait.take(),
            self.program_swap.take(),
            self.program_write.take(),
        );
        let (ss, sw) = (self.source_swap.take(), self.source_write.take());
        let (left_out, most) = (
            self.source_left_out.swap(0, Relaxed),
            self.queue_most.swap(0, Relaxed),
        );
        let missed = ((secs * rate).round() as u64).saturating_sub(tick.n);
        format!(
            "frames {secs:.0}s: program {}x{} at {rate:.0}, recording {}: {:.1} fps drawn ({} pictures, {missed} missed) | \
             ms mean/longest | capture: {} pictures, convert {convert}, hand over {hand_over} | \
             composite: upload {upload}, draw {draw}, gpu {gpu}, read back {read_back} | \
             encode: program {} pictures, swap {ps}, writer {pw}, engine waited {wait}; sources {} pictures, swap {ss}, writer {sw}, {left_out} left out; most waiting {most} | \
             whole turn {tick}",
            size.0,
            size.1,
            if recording { "yes" } else { "no" },
            tick.n as f64 / secs.max(0.001),
            tick.n,
            convert.n,
            pw.n,
            sw.n,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_reads_its_count_mean_and_longest_and_starts_again() {
        let s = Stage::new();
        s.add(Duration::from_millis(10));
        s.add(Duration::from_millis(30));
        let r = s.take();
        assert_eq!((r.n, r.mean_ms, r.max_ms), (2, 20.0, 30.0));
        assert_eq!(r.to_string(), "20.0/30");
        assert_eq!(s.take().to_string(), "-", "read once, then empty");
    }

    #[test]
    fn the_line_says_the_rate_the_missed_pictures_and_every_stage_then_clears() {
        let s = Stages::default();
        for _ in 0..38 {
            s.tick.add(Duration::from_millis(131));
        }
        s.gpu.add(Duration::from_millis(12));
        s.program_write.add(Duration::from_millis(9));
        s.source_left_out.fetch_add(3, Relaxed);
        let l = s.line(5.0, (3840, 2160), 30.0, true);
        for want in [
            "program 3840x2160 at 30, recording yes",
            "7.6 fps drawn (38 pictures, 112 missed)",
            "gpu 12.0/12",
            "program 1 pictures, swap -, writer 9.0/9",
            "3 left out",
            "whole turn 131.0/131",
        ] {
            assert!(l.contains(want), "{want:?} in {l}");
        }
        assert!(s
            .line(5.0, (3840, 2160), 30.0, true)
            .contains("0.0 fps drawn (0 pictures, 150 missed)"));
    }
}
