//! A source's own file whose writer fails is started again as a new part (`iso-cam-2.mp4`) instead of being given up for the rest of the
//! recording; the manifest lists the parts in time order, says plainly what happened, and a re-render reads the source through its parts.
//! (Owner phone 2026-12-24: three camera files died after five pictures and were gone for the rest of the recording.)

use std::sync::{Arc, Mutex};

use studio_core::edit::EditList;
use studio_core::time::Fps;
use studio_video::record::{FrameSink, IsoRecorder, RecordError, SinkFactory};
use studio_video::rerender::{IsoReader, MemoryIso, PartsIso};
use studio_video::Frame;

type Log = Arc<Mutex<Vec<(String, Vec<u64>)>>>; // file name, pts of each picture written

struct Sink {
    name: String,
    log: Log,
    fail_after: Option<usize>,
    n: usize,
}
impl FrameSink for Sink {
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        if self.fail_after.is_some_and(|k| self.n >= k) {
            return Err(RecordError::Manifest(
                "the video file has no picture memory".into(),
            ));
        }
        self.n += 1;
        let mut l = self.log.lock().unwrap();
        l.iter_mut()
            .find(|(n, _)| *n == self.name)
            .unwrap()
            .1
            .push(f.pts);
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        Ok(self.n as u64)
    }
}
struct Factory {
    log: Log,
    /// How many of the first files made fail (each after five pictures).
    failing_files: usize,
    made: usize,
}
impl SinkFactory for Factory {
    fn create(
        &mut self,
        p: &std::path::Path,
        _: u32,
        _: u32,
        _: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        self.log.lock().unwrap().push((name.clone(), vec![]));
        let fail_after = (self.made < self.failing_files).then_some(5);
        self.made += 1;
        Ok(Box::new(Sink {
            name,
            log: self.log.clone(),
            fail_after,
            n: 0,
        }))
    }
}

fn run(failing_files: usize) -> (Vec<(String, Vec<u64>)>, studio_video::record::Manifest) {
    let log: Log = Default::default();
    let dir = tempfile::tempdir().unwrap();
    let mut iso = IsoRecorder::start(
        dir.path(),
        0,
        Fps::F25,
        (8, 8),
        Box::new(Factory {
            log: log.clone(),
            failing_files,
            made: 0,
        }),
        false,
    )
    .unwrap();
    iso.begin(0);
    for k in 0..250u64 {
        // ten seconds at 25 a second, every picture different
        iso.source_frame(
            "cam",
            &Frame::solid(8, 8, [k as u8, (k / 7) as u8, 3, 255], k * 40_000),
        )
        .unwrap();
    }
    let m = iso
        .finish(
            &EditList::new(Fps::F25),
            10_000_000,
            None,
            &Default::default(),
        )
        .unwrap();
    let l = log.lock().unwrap().clone();
    (l, m)
}

#[test]
fn a_source_file_that_fails_carries_on_in_a_new_part() {
    let (log, m) = run(1);
    assert_eq!(
        log.len(),
        2,
        "a second file was made: {:?}",
        log.iter().map(|l| &l.0).collect::<Vec<_>>()
    );
    assert_eq!(log[0].0, "iso-cam.mp4");
    assert_eq!(log[1].0, "iso-cam-2.mp4");
    assert_eq!(
        log[0].1.len(),
        5,
        "the first file holds what it took before it failed"
    );
    // the new part starts one second after the failure (at the sixth picture, 200 ms in) and runs to the end
    assert_eq!(*log[1].1.first().unwrap(), 1_200_000);
    assert_eq!(*log[1].1.last().unwrap(), 249 * 40_000);
    // both parts are in the manifest, in time order, the second says where it starts
    assert_eq!(m.sources.len(), 2, "{:?}", m.sources);
    assert_eq!(
        (m.sources[0].file.as_str(), m.sources[0].start_us),
        ("iso-cam.mp4", None)
    );
    assert_eq!(
        (m.sources[1].file.as_str(), m.sources[1].start_us),
        ("iso-cam-2.mp4", Some(1_200_000))
    );
    // and the reason is in the manifest, with what happened next
    let note = m
        .problems
        .iter()
        .find(|p| p.starts_with("cam: its own file stopped at 0.2 s"))
        .unwrap_or_else(|| panic!("{:?}", m.problems));
    assert!(
        note.contains("no picture memory")
            && note.contains("a new file part for it starts at about 1.2 s"),
        "{note}"
    );
}

#[test]
fn a_source_that_keeps_failing_is_given_up_after_four_files() {
    let (log, m) = run(99);
    assert_eq!(
        log.len(),
        4,
        "the first file and three restarts: {:?}",
        log.iter().map(|l| &l.0).collect::<Vec<_>>()
    );
    assert_eq!(m.sources.len(), 4, "every part that held pictures is kept");
    assert_eq!(
        m.problems
            .iter()
            .filter(|p| p.starts_with("cam: its own file stopped"))
            .count(),
        4
    );
}

#[test]
fn a_source_with_parts_is_read_as_one_source() {
    let f = |pts: u64, v: u8| Frame::solid(2, 2, [v, 0, 0, 255], pts);
    let first = MemoryIso::new(vec![f(0, 1), f(40_000, 2)]);
    let second = MemoryIso::new(vec![f(1_200_000, 9), f(1_240_000, 10)]);
    let mut r = PartsIso::new(vec![
        (1_200_000, Box::new(second) as Box<dyn IsoReader>),
        (0, Box::new(first)),
    ]);
    assert_eq!(r.frame_at(40_000).unwrap().rgba[0], 2);
    assert_eq!(
        r.frame_at(600_000).unwrap().rgba[0],
        2,
        "between the parts the first part's last picture is held"
    );
    assert_eq!(r.frame_at(1_200_000).unwrap().rgba[0], 9);
    assert_eq!(r.frame_at(5_000_000).unwrap().rgba[0], 10);
}
