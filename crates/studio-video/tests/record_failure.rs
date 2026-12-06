//! A file writer that fails while recording ends the recording at once: the engine finishes the
//! files that can be finished, says why in the manifest, and the show's ticks carry on. (A writer
//! that has failed does not recover, so there is nothing to tell a passing error from.)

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

struct FailingFactory {
    inner: MemoryFactory,
    fail_picture: Option<usize>,
    fail_audio: Option<usize>,
}

impl SinkFactory for FailingFactory {
    fn create(
        &mut self,
        path: &Path,
        w: u32,
        h: u32,
        fps: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        Ok(Box::new(Failing {
            inner: self.inner.create(path, w, h, fps)?,
            pictures: 0,
            blocks: 0,
            fail_picture: self.fail_picture,
            fail_audio: self.fail_audio,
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

/// Record until the writer fails, then check what the engine did about it.
fn run(fail_picture: Option<usize>, fail_audio: Option<usize>) {
    let Some(mut eng) = engine() else { return };
    let store = MemoryStore::default();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let factory = FailingFactory {
        inner: MemoryFactory(store.clone()),
        fail_picture,
        fail_audio,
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
        "the recording ended when the writer failed"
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
    // The ISO files that could be finished are in the manifest and hold what was written.
    assert_eq!(m.sources.len(), 1, "{:?}", m.sources);
    let kept = store.frames(&dir.join(&m.sources[0].file));
    assert!(!kept.is_empty(), "the pictures before the failure are kept");
    if let Some(n) = fail_picture {
        assert!(kept.len() < n, "no picture after the failure was written");
    }
    // Taken once, and the show can record again.
    assert!(eng.take_failed_recording().is_none());
    let again = MemoryFactory(MemoryStore::default());
    eng.start_recording(Fps::F25.time_of(30), &dir, Box::new(again))
        .expect("a new recording can start");
    eng.tick(Fps::F25.time_of(31)).unwrap();
}

#[test]
fn a_picture_write_that_fails_ends_the_recording_and_says_why() {
    run(Some(5), None);
}

#[test]
fn a_sound_write_that_fails_ends_the_recording_and_says_why() {
    run(None, Some(3));
}
