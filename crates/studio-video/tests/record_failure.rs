//! A file writer that fails while recording. The PROGRAM file failing ends the recording at once: the engine finishes the files
//! that can be finished, says why in the manifest, and the show's ticks carry on. (A writer that has failed does not recover, so
//! there is nothing to tell a passing error from.) A source's OWN (ISO) file failing does not: that file is dropped with a note
//! in the manifest and the program keeps recording to the end (owner's phone, 2026-12-24: four of six recordings were ended by
//! one per-source file failing while the program file was fine).

use std::path::Path;

use studio_core::audio_track::AudioBlock;
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::engine::{Engine, RecordingPhase};
use studio_video::program::Program;
use studio_video::record::{FrameSink, MemoryFactory, MemoryStore, RecordError, SinkFactory};
use studio_video::sources::ColorSource;
use studio_video::{gpu_for_tests, Frame};

/// The memory writer, failing from its `picture`th picture or its `audio`th sound block on.
struct Failing {
    inner: Box<dyn FrameSink>,
    pictures: usize,
    blocks: usize,
    fail_picture: Option<usize>,
    fail_audio: Option<usize>,
}

impl FrameSink for Failing {
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        self.pictures += 1;
        if self.fail_picture.is_some_and(|n| self.pictures >= n) {
            return Err(RecordError::Sink("the writer gave up".into()));
        }
        self.inner.write(f)
    }
    fn write_audio(&mut self, b: &AudioBlock) -> Result<(), RecordError> {
        self.blocks += 1;
        if self.fail_audio.is_some_and(|n| self.blocks >= n) {
            return Err(RecordError::Sink("the sound writer gave up".into()));
        }
        self.inner.write_audio(b)
    }
    fn carries_audio(&self) -> bool {
        true
    }
    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        self.inner.finish()
    }
}

/// Which files the failure applies to.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Program,
    Iso,
}

struct FailingFactory {
    inner: MemoryFactory,
    fail_picture: Option<usize>,
    fail_audio: Option<usize>,
    target: Target,
}

impl SinkFactory for FailingFactory {
    fn create(
        &mut self,
        path: &Path,
        w: u32,
        h: u32,
        fps: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let is_program = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("program"));
        let hit = is_program == (self.target == Target::Program);
        Ok(Box::new(Failing {
            inner: self.inner.create(path, w, h, fps)?,
            pictures: 0,
            blocks: 0,
            fail_picture: self.fail_picture.filter(|_| hit),
            fail_audio: self.fail_audio.filter(|_| hit),
        }))
    }
}

fn engine() -> Option<Engine> {
    let gpu = gpu_for_tests()?;
    let mut p = Project::new("t");
    p.canvas.width = 64;
    p.canvas.height = 36;
    p.fps = Fps::F25;
    p.sources.push(Source {
        id: "cam".into(),
        name: "cam".into(),
        kind: SourceKind::Camera {
            device: "cam".into(),
        },
    });
    p.scenes.push(Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("cam")],
    });
    let mut eng = Engine::new(Studio::new(p), Program::new(gpu, 64, 36));
    eng.add_source(
        "cam",
        Box::new(ColorSource::new(64, 36, [200, 40, 20, 255])),
    );
    eng.studio.switch(0, "s", None, Origin::Manual).unwrap();
    Some(eng)
}

fn block(i: u64) -> AudioBlock {
    AudioBlock {
        at_us: i * 10_000,
        rate: 48_000,
        channels: 2,
        samples: vec![0.1; 480 * 2],
    }
}

/// Record until the PROGRAM writer fails, then check what the engine did about it.
fn run(fail_picture: Option<usize>, fail_audio: Option<usize>) {
    let Some(mut eng) = engine() else { return };
    let store = MemoryStore::default();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let factory = FailingFactory {
        inner: MemoryFactory(store.clone()),
        fail_picture,
        fail_audio,
        target: Target::Program,
    };
    eng.start_recording(0, &dir, Box::new(factory)).unwrap();
    assert_eq!(eng.recording_phase(), RecordingPhase::Recording);
    let mut audio = eng.audio_sinks().expect("recording");
    for n in 0..20u64 {
        audio.program.write(&block(n)).unwrap();
        // The tick never fails because of the writer: the show goes on.
        eng.tick(Fps::F25.time_of(n))
            .unwrap_or_else(|e| panic!("tick {n} failed: {e}"));
        if eng.recording_phase() == RecordingPhase::Idle {
            break;
        }
    }
    assert_eq!(
        eng.recording_phase(),
        RecordingPhase::Idle,
        "the recording ended when the program's writer failed"
    );
    let failed = eng.take_failed_recording().expect("the failure is kept");
    assert!(failed.reason.contains("gave up"), "{}", failed.reason);
    let m = failed.manifest.expect("the files were finished");
    assert!(
        m.problems.iter().any(|p| p.contains("recording stopped")),
        "the manifest says why: {:?}",
        m.problems
    );
    assert!(m.problems.iter().any(|p| p.contains("gave up")));
    // The source's own file was healthy: it is in the manifest and holds what was written.
    assert_eq!(m.sources.len(), 1, "{:?}", m.sources);
    let kept = store.frames(&dir.join(&m.sources[0].file));
    assert!(!kept.is_empty(), "the pictures before the failure are kept");
    // Taken once, and the show can record again.
    assert!(eng.take_failed_recording().is_none());
    let again = MemoryFactory(MemoryStore::default());
    eng.start_recording(Fps::F25.time_of(30), &dir, Box::new(again))
        .expect("a new recording can start");
    eng.tick(Fps::F25.time_of(31)).unwrap();
}

#[test]
fn a_program_picture_write_that_fails_ends_the_recording_and_says_why() {
    run(Some(5), None);
}

#[test]
fn a_program_sound_write_that_fails_ends_the_recording_and_says_why() {
    run(None, Some(3));
}

/// Record 20 ticks with only the sources' own files failing: the recording must run to the end.
fn run_iso_failure(fail_picture: Option<usize>, fail_audio: Option<usize>) {
    let Some(mut eng) = engine() else { return };
    let store = MemoryStore::default();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let factory = FailingFactory {
        inner: MemoryFactory(store.clone()),
        fail_picture,
        fail_audio,
        target: Target::Iso,
    };
    eng.start_recording(0, &dir, Box::new(factory)).unwrap();
    let mut audio = eng.audio_sinks().expect("recording");
    for n in 0..20u64 {
        audio.program.write(&block(n)).unwrap();
        if let Some(cam) = audio.sources.get_mut("cam") {
            cam.write(&block(n)).unwrap();
        }
        eng.tick(Fps::F25.time_of(n))
            .unwrap_or_else(|e| panic!("tick {n} failed: {e}"));
        assert_eq!(
            eng.recording_phase(),
            RecordingPhase::Recording,
            "tick {n}: a source's own file failing must not end the recording"
        );
    }
    assert!(
        eng.take_failed_recording().is_none(),
        "nothing stopped the recording"
    );
    let m = eng
        .stop_recording(Fps::F25.time_of(20))
        .expect("the recording finishes");
    // The program file is complete and listed.
    let program = m.program.clone().expect("the program file is listed");
    let frames = store.frames(&dir.join(&program));
    assert!(
        frames.len() >= 19,
        "the program kept every picture: {}",
        frames.len()
    );
    // A failed source's file is started again as a new part; whatever part held pictures is listed (never an empty file), and the reason
    // is in the manifest, never silent.
    for f in &m.sources {
        assert!(
            !store.frames(&dir.join(&f.file)).is_empty(),
            "a listed file holds pictures: {f:?}"
        );
    }
    let note = m
        .problems
        .iter()
        .find(|p| p.starts_with("cam: its own file stopped"))
        .unwrap_or_else(|| panic!("a note names the source: {:?}", m.problems));
    assert!(note.contains("gave up"), "and the writer's reason: {note}");
    assert!(
        note.contains("program recording carried on"),
        "and says the program went on: {note}"
    );
    assert!(
        !m.problems.iter().any(|p| p.contains("recording stopped")),
        "{:?}",
        m.problems
    );
}

#[test]
fn a_source_picture_write_that_fails_drops_only_that_file() {
    run_iso_failure(Some(1), None);
}

/// The still colour source is written once; the second write is the hold to the stop time.
#[test]
fn a_source_file_that_fails_while_closing_drops_only_that_file() {
    run_iso_failure(Some(2), None);
}

#[test]
fn a_source_sound_write_that_fails_drops_only_that_file() {
    run_iso_failure(None, Some(3));
}

#[test]
fn a_source_file_that_cannot_be_opened_drops_only_that_file() {
    struct NoIso(MemoryFactory);
    impl SinkFactory for NoIso {
        fn create(
            &mut self,
            path: &Path,
            w: u32,
            h: u32,
            fps: Fps,
        ) -> Result<Box<dyn FrameSink>, RecordError> {
            if path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("iso-"))
            {
                return Err(RecordError::Sink("no encoder session was free".into()));
            }
            self.0.create(path, w, h, fps)
        }
    }
    let Some(mut eng) = engine() else { return };
    let store = MemoryStore::default();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    eng.start_recording(0, &dir, Box::new(NoIso(MemoryFactory(store.clone()))))
        .expect("the program file opens, so recording starts");
    for n in 0..10u64 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
        assert_eq!(eng.recording_phase(), RecordingPhase::Recording);
    }
    let m = eng.stop_recording(Fps::F25.time_of(10)).unwrap();
    assert!(m.program.is_some());
    assert!(
        m.problems
            .iter()
            .any(|p| p.contains("cam") && p.contains("no encoder session was free")),
        "{:?}",
        m.problems
    );
}
