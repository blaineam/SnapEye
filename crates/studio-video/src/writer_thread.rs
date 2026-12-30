//! A file's writer on a thread of its own. Turning a 4K picture to the encoder's byte order and copying it into the encoder's own
//! memory moves 66 MB; done on the engine's turn, for the program and for every camera's own file one after the other, it was time in
//! which nothing else could be drawn. Here the turn only hands the picture over (its pixels are shared, not copied) and the files
//! are written side by side.
//!
//! Everything goes through one line in order, sound included. Pictures waiting are bounded: the program's file (and any file made
//! offline) makes the engine wait for room, as it did when it wrote the file itself; a source's own file leaves the picture out
//! and says so at the end. A writer that fails is heard at the next call, or at [`FrameSink::settle`].

use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};

use studio_core::audio_track::AudioBlock;

use crate::frame::Frame;
use crate::perf::STAGES;
use crate::record::{FrameSink, RecordError};

/// The memory pictures waiting for one file may hold, and the fewest and most of them (4 at 4K, 12 at 1080p).
const WAITING_BYTES: usize = 140 << 20;
const WAITING_MIN: usize = 3;
const WAITING_MAX: usize = 12;

enum Item {
    Picture(Frame),
    Sound(AudioBlock),
}

#[derive(Default)]
struct State {
    /// Pictures handed over and not yet written (the one being written included), and all items.
    pictures: usize,
    items: usize,
    error: Option<RecordError>,
    note: Option<String>,
    ended: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn wait<'a>(&self, g: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed.wait(g).unwrap_or_else(|e| e.into_inner())
    }
}

/// Says the thread is gone however it goes, so nobody waits for it for ever.
struct Ending(Arc<Shared>);
impl Drop for Ending {
    fn drop(&mut self) {
        self.0.lock().ended = true;
        self.0.changed.notify_all();
    }
}

pub struct QueuedSink {
    tx: Option<mpsc::Sender<Item>>,
    worker: Option<std::thread::JoinHandle<Box<dyn FrameSink>>>,
    shared: Arc<Shared>,
    may_skip: bool,
    carries_audio: bool,
    left_out: u64,
    first_left_out_us: u64,
}

impl QueuedSink {
    /// `inner` written on a thread of its own. `may_skip`: leave a picture out when too many wait, instead of waiting for room.
    pub fn new(inner: Box<dyn FrameSink>, may_skip: bool) -> Result<QueuedSink, RecordError> {
        let (tx, rx) = mpsc::channel::<Item>();
        let shared = Arc::new(Shared::default());
        let (s, carries_audio) = (shared.clone(), inner.carries_audio());
        let worker = std::thread::Builder::new()
            .name("studio-file-writer".into())
            .spawn(move || {
                crate::qos::live();
                let _ending = Ending(s.clone());
                let mut inner = inner;
                let mut failed = false;
                for item in rx {
                    // After a failure what is left is let go: a writer that failed does not recover.
                    let (picture, result) = match item {
                        Item::Picture(f) => (true, if failed { Ok(()) } else { inner.write(&f) }),
                        Item::Sound(b) => (
                            false,
                            if failed {
                                Ok(())
                            } else {
                                inner.write_audio(&b)
                            },
                        ),
                    };
                    let mut st = s.lock();
                    st.items -= 1;
                    st.pictures -= usize::from(picture);
                    if let Err(e) = result {
                        failed = true;
                        st.error = Some(e);
                    }
                    st.note = inner.note();
                    drop(st);
                    s.changed.notify_all();
                }
                inner
            })
            .map_err(|e| RecordError::Sink(format!("the file's writer could not start: {e}")))?;
        Ok(QueuedSink {
            tx: Some(tx),
            worker: Some(worker),
            shared,
            may_skip,
            carries_audio,
            left_out: 0,
            first_left_out_us: 0,
        })
    }

    fn send(&self, item: Item) -> Result<(), RecordError> {
        let gone = || RecordError::Sink("the file's writer has ended".into());
        self.tx
            .as_ref()
            .ok_or_else(gone)?
            .send(item)
            .map_err(|_| gone())
    }
}

impl FrameSink for QueuedSink {
    fn write(&mut self, frame: &Frame) -> Result<(), RecordError> {
        let room = (WAITING_BYTES / frame.rgba.len().max(1)).clamp(WAITING_MIN, WAITING_MAX);
        {
            let mut st = self.shared.lock();
            if let Some(e) = st.error.take() {
                return Err(e);
            }
            if st.pictures >= room {
                if self.may_skip {
                    if self.left_out == 0 {
                        self.first_left_out_us = frame.pts;
                    }
                    self.left_out += 1;
                    STAGES
                        .source_left_out
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    return Ok(());
                }
                let t = std::time::Instant::now();
                while st.pictures >= room && !st.ended {
                    st = self.shared.wait(st);
                }
                STAGES.queue_wait.add(t.elapsed());
                if let Some(e) = st.error.take() {
                    return Err(e);
                }
            }
            st.pictures += 1;
            st.items += 1;
            STAGES
                .queue_most
                .fetch_max(st.pictures as u64, std::sync::atomic::Ordering::Relaxed);
        }
        self.send(Item::Picture(frame.clone()))
    }

    fn write_audio(&mut self, block: &AudioBlock) -> Result<(), RecordError> {
        {
            let mut st = self.shared.lock();
            if let Some(e) = st.error.take() {
                return Err(e);
            }
            st.items += 1;
        }
        self.send(Item::Sound(block.clone()))
    }

    fn carries_audio(&self) -> bool {
        self.carries_audio
    }

    fn note(&self) -> Option<String> {
        let inner = self.shared.lock().note.clone();
        let here = (self.left_out > 0).then(|| {
            format!(
                "{} pictures were left out of its own file because the video encoder was behind (the first at {:.1} s); the file has gaps there",
                self.left_out,
                self.first_left_out_us as f64 / 1e6
            )
        });
        match (inner, here) {
            (Some(a), Some(b)) => Some(format!("{a}; {b}")),
            (a, b) => a.or(b),
        }
    }

    fn settle(&mut self) -> Result<(), RecordError> {
        let mut st = self.shared.lock();
        while st.items > 0 && !st.ended {
            st = self.shared.wait(st);
        }
        st.error.take().map_or(Ok(()), Err)
    }

    fn finish(mut self: Box<Self>) -> Result<u64, RecordError> {
        self.tx = None; // the thread writes what is waiting and ends
        let inner = self
            .worker
            .take()
            .and_then(|w| w.join().ok())
            .ok_or_else(|| RecordError::Sink("the file's writer stopped".into()))?;
        // The file is closed whatever happened, then a failure nobody has heard yet is said.
        let done = inner.finish();
        match self.shared.lock().error.take() {
            Some(e) => Err(e),
            None => done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    use std::time::Duration;

    #[derive(Default)]
    struct Log {
        lines: Mutex<Vec<String>>,
        /// The writer stands still while this is locked (an encoder that takes nothing).
        gate: Mutex<()>,
        started: AtomicU64,
    }
    struct Fake {
        log: Arc<Log>,
        fail_at: Option<u64>,
    }
    impl FrameSink for Fake {
        fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
            self.log.started.fetch_add(1, SeqCst);
            let _open = self.log.gate.lock().unwrap();
            if self.fail_at == Some(f.pts) {
                return Err(RecordError::Sink("disk full".into()));
            }
            self.log.lines.lock().unwrap().push(format!("p{}", f.pts));
            Ok(())
        }
        fn write_audio(&mut self, b: &AudioBlock) -> Result<(), RecordError> {
            self.log.lines.lock().unwrap().push(format!("a{}", b.at_us));
            Ok(())
        }
        fn carries_audio(&self) -> bool {
            true
        }
        fn finish(self: Box<Self>) -> Result<u64, RecordError> {
            self.log.lines.lock().unwrap().push("end".into());
            Ok(7)
        }
    }
    fn sink(may_skip: bool, fail_at: Option<u64>) -> (Box<QueuedSink>, Arc<Log>) {
        let log = Arc::new(Log::default());
        let fake = Fake {
            log: log.clone(),
            fail_at,
        };
        (
            Box::new(QueuedSink::new(Box::new(fake), may_skip).unwrap()),
            log,
        )
    }
    fn pic(n: u64) -> Frame {
        Frame::solid(2, 2, [1, 2, 3, 255], n)
    }
    fn sound(at_us: u64) -> AudioBlock {
        AudioBlock {
            at_us,
            rate: 48_000,
            channels: 1,
            samples: vec![0.0; 4],
        }
    }

    #[test]
    fn pictures_and_sound_are_written_in_the_order_given_and_the_file_is_closed_last() {
        let (mut s, log) = sink(false, None);
        for n in 0..40 {
            s.write(&pic(n)).unwrap();
            s.write_audio(&sound(n)).unwrap();
        }
        assert!(s.carries_audio());
        s.settle().unwrap();
        assert_eq!(log.lines.lock().unwrap().len(), 80, "settle waits for all");
        assert_eq!(s.finish().unwrap(), 7);
        let mut want: Vec<String> = (0..40)
            .flat_map(|n| [format!("p{n}"), format!("a{n}")])
            .collect();
        want.push("end".into());
        assert_eq!(*log.lines.lock().unwrap(), want);
    }

    #[test]
    fn a_writer_that_stands_still_does_not_hold_the_caller_until_the_line_is_full() {
        let (mut s, log) = sink(true, None);
        let shut = log.gate.lock().unwrap();
        for n in 0..(WAITING_MAX as u64 + 5) {
            s.write(&pic(n)).unwrap(); // returns although nothing can be written
        }
        s.write_audio(&sound(1)).unwrap(); // sound is never left out
        drop(shut);
        s.settle().unwrap();
        let lines = log.lines.lock().unwrap().clone();
        assert_eq!(lines.len(), WAITING_MAX + 1);
        assert_eq!(lines.last().unwrap(), "a1");
        let note = s.note().unwrap();
        assert!(note.starts_with("5 pictures were left out"), "{note}");
    }

    #[test]
    fn the_programs_file_waits_for_room_and_leaves_nothing_out() {
        let (mut s, log) = sink(false, None);
        let shut = log.gate.lock().unwrap();
        let handed = Arc::new(AtomicU64::new(0));
        let h2 = handed.clone();
        let total = WAITING_MAX as u64 + 4;
        std::thread::scope(|sc| {
            let s = &mut s;
            sc.spawn(move || {
                for n in 0..total {
                    s.write(&pic(n)).unwrap();
                    h2.fetch_add(1, SeqCst);
                }
            });
            while handed.load(SeqCst) < WAITING_MAX as u64 {
                std::thread::yield_now();
            }
            std::thread::sleep(Duration::from_millis(30));
            assert_eq!(handed.load(SeqCst), WAITING_MAX as u64, "it waits");
            drop(shut);
        });
        s.settle().unwrap();
        assert_eq!(log.lines.lock().unwrap().len(), total as usize);
        assert_eq!(s.note(), None);
    }

    #[test]
    fn a_failure_is_heard_once_nothing_is_written_after_it_and_the_file_is_still_closed() {
        let (mut s, log) = sink(false, Some(1));
        s.write(&pic(0)).unwrap();
        s.write(&pic(1)).unwrap();
        let e = s.settle().unwrap_err();
        assert!(e.to_string().contains("disk full"));
        s.write(&pic(2)).unwrap();
        s.settle().unwrap();
        assert_eq!(s.finish().unwrap(), 7);
        assert_eq!(*log.lines.lock().unwrap(), ["p0", "end"]);
    }

    #[test]
    fn a_failure_nobody_heard_is_said_when_the_file_is_finished() {
        let (mut s, log) = sink(false, Some(0));
        s.write(&pic(0)).unwrap();
        assert!(s.finish().is_err());
        assert_eq!(*log.lines.lock().unwrap(), ["end"], "closed all the same");
    }

    #[test]
    fn a_4k_line_holds_four_pictures_and_a_small_one_twelve() {
        let room =
            |w: usize, h: usize| (WAITING_BYTES / (w * h * 4)).clamp(WAITING_MIN, WAITING_MAX);
        assert_eq!(room(3840, 2160), 4);
        assert_eq!(room(1920, 1080), 12);
    }
}
