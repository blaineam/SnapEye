//! An engine that cannot keep its rate says so: the manifest names how many pictures were skipped to keep up, and a recording that kept
//! its rate says nothing.

use studio_core::edit::EditList;
use studio_core::time::Fps;
use studio_video::record::{FrameSink, IsoRecorder, RecordError, SinkFactory};
use studio_video::Frame;

struct Null;
impl FrameSink for Null {
    fn write(&mut self, _: &Frame) -> Result<(), RecordError> {
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        Ok(0)
    }
}
struct Factory;
impl SinkFactory for Factory {
    fn create(
        &mut self,
        _: &std::path::Path,
        _: u32,
        _: u32,
        _: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        Ok(Box::new(Null))
    }
}

fn run(every: u64) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let mut iso =
        IsoRecorder::start(dir.path(), 0, Fps::F25, (8, 8), Box::new(Factory), true).unwrap();
    iso.open_program((8, 8)).unwrap();
    iso.begin(0);
    for k in (0..100u64).step_by(every as usize) {
        iso.program_frame(&Frame::solid(8, 8, [1, 2, 3, 255], k * 40_000))
            .unwrap();
    }
    let m = iso
        .finish(
            &EditList::new(Fps::F25),
            4_000_000,
            None,
            &Default::default(),
        )
        .unwrap();
    m.problems
}

#[test]
fn a_recording_that_kept_its_rate_says_nothing() {
    assert!(
        run(1).iter().all(|p| !p.contains("skipped")),
        "{:?}",
        run(1)
    );
}

#[test]
fn a_recording_that_drew_every_third_picture_says_how_many_were_skipped() {
    let p = run(3);
    let line = p
        .iter()
        .find(|l| l.contains("skipped to keep up"))
        .unwrap_or_else(|| panic!("{p:?}"));
    assert!(
        line.starts_with("program: 66 pictures were skipped"),
        "{line}"
    );
}

#[test]
fn the_manifest_says_how_many_pictures_were_drawn_and_how_many_the_rate_allows() {
    fn counts(every: u64) -> (Option<u64>, Option<u64>) {
        let dir = tempfile::tempdir().unwrap();
        let mut iso =
            IsoRecorder::start(dir.path(), 0, Fps::F25, (8, 8), Box::new(Factory), true).unwrap();
        iso.open_program((8, 8)).unwrap();
        iso.begin(0);
        for k in (0..100u64).step_by(every as usize) {
            iso.program_frame(&Frame::solid(8, 8, [1, 2, 3, 255], k * 40_000))
                .unwrap();
        }
        let m = iso
            .finish(
                &EditList::new(Fps::F25),
                4_000_000,
                None,
                &Default::default(),
            )
            .unwrap();
        // The file on disk says the same as the value returned.
        let text = std::fs::read_to_string(dir.path().join("iso.json")).unwrap();
        let back: studio_video::record::Manifest = serde_json::from_str(&text).unwrap();
        assert_eq!(back.program_pictures, m.program_pictures);
        (m.program_pictures, m.program_expected)
    }
    assert_eq!(counts(1), (Some(100), Some(100)), "every picture drawn");
    assert_eq!(
        counts(3),
        (Some(34), Some(100)),
        "every third: 34 drawn of 100"
    );
}
