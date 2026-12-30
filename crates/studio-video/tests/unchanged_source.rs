//! A source whose picture does not change (a pause card, a still) must not cost an encoder session at the full frame rate: its
//! own file gets the first picture and then one a second, and the file is held to the end as before. A moving source is
//! written picture for picture. (Owner phone 2026-12-24: the pause card's own file was 3840x2160 at 60 and ended 22 KB.)

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use studio_core::time::Fps;
use studio_video::record::{FrameSink, IsoRecorder, RecordError, SinkFactory};
use studio_video::Frame;

struct Counting(Arc<AtomicU64>);
impl FrameSink for Counting {
    fn write(&mut self, _: &Frame) -> Result<(), RecordError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        Ok(self.0.load(Ordering::SeqCst))
    }
}
struct Factory(Arc<AtomicU64>);
impl SinkFactory for Factory {
    fn create(
        &mut self,
        _: &std::path::Path,
        _: u32,
        _: u32,
        _: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        Ok(Box::new(Counting(self.0.clone())))
    }
}

fn run(moving: bool) -> (u64, u64) {
    let written = Arc::new(AtomicU64::new(0));
    let dir = tempfile::tempdir().unwrap();
    let mut iso = IsoRecorder::start(
        dir.path(),
        0,
        Fps::F25,
        (8, 8),
        Box::new(Factory(written.clone())),
        false,
    )
    .unwrap();
    iso.begin(0);
    for k in 0..75u64 {
        // three seconds at 25 a second
        let px = if moving {
            [k as u8, 0, 0, 255]
        } else {
            [9, 9, 9, 255]
        };
        iso.source_frame("card", &Frame::solid(8, 8, px, k * 40_000))
            .unwrap();
    }
    (
        written.load(Ordering::SeqCst),
        iso.unchanged_skipped("card"),
    )
}

#[test]
fn a_still_source_is_written_once_a_second_not_every_picture() {
    let (written, skipped) = run(false);
    assert!((3..=4).contains(&written), "written {written}");
    assert_eq!(written + skipped, 75);
}

#[test]
fn a_moving_source_is_written_picture_for_picture() {
    let (written, skipped) = run(true);
    assert_eq!((written, skipped), (75, 0));
}
