//! ISO recording, the edit list on disk, and re-render equals live.

use std::collections::HashMap;

use studio_core::edit::{EditList, Origin};
use studio_core::project::Project;
use studio_core::scene::{Layer, Rect, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, secs, Fps};
use studio_core::transition::{Direction, Transition};
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::record::{Manifest, MemoryFactory, MemoryStore, EDIT_LIST_NAME};
use studio_video::rerender::{self, IsoReader, MemoryIso};
use studio_video::sources::TestPattern;
use studio_video::{gpu_for_tests, Frame};

const W: u32 = 160;
const H: u32 = 90;

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    for id in ["cam1", "cam2"] {
        p.sources.push(Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
    }
    p.scenes.push(Scene {
        id: "wide".into(),
        name: "wide".into(),
        layers: vec![Layer::full("cam1")],
    });
    p.scenes.push(Scene {
        id: "speaker".into(),
        name: "speaker".into(),
        layers: vec![Layer::full("cam2")],
    });
    // A picture-in-picture scene exercises more than a full-frame copy.
    let mut pip = Layer::full("cam2");
    pip.transform.rect = Rect {
        x: 0.6,
        y: 0.6,
        w: 0.35,
        h: 0.35,
    };
    p.scenes.push(Scene {
        id: "both".into(),
        name: "both".into(),
        layers: vec![Layer::full("cam1"), pip],
    });
    p
}

/// Run a 6 second show with a few switches, recording from 1 s to 5 s.
fn run(dir: &std::path::Path, store: &MemoryStore) -> Option<(Manifest, Vec<Frame>, Project)> {
    let gpu = gpu_for_tests()?;
    let proj = project();
    let mut eng = Engine::new(Studio::new(proj.clone()), Program::new(gpu, W, H));
    // The two cameras have different native sizes and rates: the ISO keeps each as it is.
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.add_source("cam2", Box::new(TestPattern::new(96, 54, Fps::F30)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    let rec_start = secs(1);
    let mut program_frames = Vec::new();
    let switches = [
        (
            secs(2),
            "speaker",
            Transition::Fade {
                duration_us: ms(800),
            },
        ),
        (
            ms(3500),
            "both",
            Transition::Slide {
                duration_us: ms(600),
                direction: Direction::Left,
            },
        ),
        (secs(4), "wide", Transition::Cut),
    ];
    let mut next = 0;
    let mut manifest = None;
    let total = Fps::F25.frame_at(secs(6));
    for n in 0..total {
        let now = Fps::F25.time_of(n);
        if now == rec_start {
            eng.start_recording(now, dir, Box::new(MemoryFactory(store.clone())))
                .unwrap();
        }
        while next < switches.len() && switches[next].0 <= now {
            let (_, scene, tr) = &switches[next];
            eng.studio
                .switch(now, scene, Some(tr.clone()), Origin::Manual)
                .unwrap();
            next += 1;
        }
        let out = eng.tick(now).unwrap();
        if eng.recording() && now >= rec_start && now < secs(5) {
            program_frames.push(out.live);
        }
        if now == secs(5) - Fps::F25.time_of(1) {
            // The last frame recorded; stop right after it.
        }
        if now + Fps::F25.time_of(1) == secs(5) {
            manifest = Some(eng.stop_recording(secs(5)).unwrap());
        }
    }
    Some((manifest?, program_frames, proj))
}

#[test]
fn every_source_is_recorded_on_its_own_and_the_program_too() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let Some((m, program, _)) = run(dir.path(), &store) else {
        return;
    };
    assert_eq!(m.sources.len(), 2);
    let c1 = store.frames(&dir.path().join("iso-cam1.mp4"));
    let c2 = store.frames(&dir.path().join("iso-cam2.mp4"));
    // cam1: the picture it was showing at the start plus a new one every 40 ms for 4 s.
    assert_eq!(c1.len(), 1 + 100, "the start picture, then 25 fps for 4 s");
    assert!(
        c2.len() >= 100 && c2.len() <= 123,
        "30 fps for 4 s: {}",
        c2.len()
    );
    assert_eq!(
        (c2[0].width, c2[0].height),
        (96, 54),
        "ISO keeps the original size"
    );
    assert_eq!(
        m.sources.iter().find(|s| s.source == "cam2").unwrap().width,
        96
    );
    assert!(
        c1.windows(2).all(|w| w[0].pts <= w[1].pts),
        "times only go forward"
    );
    assert_eq!(c1[0].pts, 0);
    // The counter in each picture still matches the time it is stamped with.
    for f in &c1[1..] {
        assert_eq!(
            TestPattern::read_counter(f),
            Fps::F25.frame_at(f.pts + secs(1))
        );
    }
    let prog = store.frames(&dir.path().join("program.mp4"));
    assert_eq!(
        prog.len(),
        100,
        "one program frame per tick: 25 fps for 4 s"
    );
    assert_eq!(prog.len(), program.len());
    assert_eq!(prog[0].pts, 0);
    assert_eq!(prog[99].pts, Fps::F25.time_of(99));
    assert_eq!(m.length_us, secs(4));
}

#[test]
fn the_edit_list_and_manifest_are_written_beside_the_files() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let Some((m, _, _)) = run(dir.path(), &store) else {
        return;
    };
    let read = Manifest::read(dir.path()).unwrap();
    assert_eq!(read, m);
    let text = std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap();
    let list = EditList::from_json(&text).unwrap();
    // wide at 0 (recording started on it), then speaker, both, wide, relative to the start.
    let scenes: Vec<&str> = list.events.iter().map(|e| e.scene.as_str()).collect();
    assert_eq!(scenes, ["wide", "speaker", "both", "wide"]);
    let times: Vec<u64> = list.events.iter().map(|e| e.at).collect();
    assert_eq!(times, [0, secs(1), ms(2520), secs(3)]);
}

#[test]
fn re_rendering_the_recording_gives_the_live_program_frame_for_frame() {
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let Some((m, live, proj)) = run(dir.path(), &store) else {
        return;
    };
    let list =
        EditList::from_json(&std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap())
            .unwrap();
    let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
    for s in &m.sources {
        readers.insert(
            s.source.clone(),
            Box::new(MemoryIso::new(store.frames(&dir.path().join(&s.file)))),
        );
    }
    // Separate program, as the editor would have.
    let mut program = Program::new(gpu, W, H);
    let out_store = MemoryStore::default();
    let mut factory = MemoryFactory(out_store.clone());
    let path = dir.path().join("final.mp4");
    let mut sink =
        studio_video::record::SinkFactory::create(&mut factory, &path, W, H, m.fps).unwrap();
    let sum = rerender::render(
        &proj,
        &list,
        &mut readers,
        &mut program,
        m.fps,
        m.length_us,
        sink.as_mut(),
    )
    .unwrap();
    assert_eq!(sum.frames, 100);
    let rendered = out_store.frames(&path);
    assert_eq!(rendered.len(), live.len());
    for (i, (a, b)) in rendered.iter().zip(&live).enumerate() {
        assert_eq!(
            a.rgba, b.rgba,
            "frame {i} differs between the re-render and the live program"
        );
    }
}

#[test]
fn a_changed_edit_list_changes_the_mix_without_touching_the_sources() {
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let Some((m, live, proj)) = run(dir.path(), &store) else {
        return;
    };
    let mut list =
        EditList::from_json(&std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap())
            .unwrap();
    // The editor moves the first cut from 1 s to 2 s: the speaker shot starts later.
    list.events[1].at = secs(2);
    let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
    for s in &m.sources {
        readers.insert(
            s.source.clone(),
            Box::new(MemoryIso::new(store.frames(&dir.path().join(&s.file)))),
        );
    }
    let mut program = Program::new(gpu, W, H);
    let out = MemoryStore::default();
    let mut f = MemoryFactory(out.clone());
    let path = dir.path().join("edited.mp4");
    let mut sink = studio_video::record::SinkFactory::create(&mut f, &path, W, H, m.fps).unwrap();
    rerender::render(
        &proj,
        &list,
        &mut readers,
        &mut program,
        m.fps,
        m.length_us,
        sink.as_mut(),
    )
    .unwrap();
    let edited = out.frames(&path);
    // Before the old cut both agree; at 1.5 s the live show had moved to the speaker, the edit has not.
    assert_eq!(edited[10].rgba, live[10].rgba);
    assert_ne!(edited[37].rgba, live[37].rgba);
}

#[test]
fn memory_iso_reader_finds_the_newest_picture_at_or_before_a_time() {
    let mut r = MemoryIso::new(
        (0..5)
            .map(|i| Frame::solid(2, 2, [i as u8, 0, 0, 255], i * 100))
            .collect(),
    );
    assert!(r.frame_at(0).is_some());
    assert_eq!(r.frame_at(250).unwrap().pts, 200);
    assert_eq!(r.frame_at(10_000).unwrap().pts, 400);
    assert_eq!(r.frame_at(150).unwrap().pts, 100, "can step back");
}

/// A sink that cannot be finished, as an encoder can fail on a machine without a video card.
struct FailsToFinish;
impl studio_video::record::FrameSink for FailsToFinish {
    fn write(&mut self, _: &Frame) -> Result<(), studio_video::record::RecordError> {
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<u64, studio_video::record::RecordError> {
        Err(studio_video::record::RecordError::Sink(
            "encoder gone".into(),
        ))
    }
}

struct PickyFactory(MemoryFactory);
impl studio_video::record::SinkFactory for PickyFactory {
    fn create(
        &mut self,
        path: &std::path::Path,
        w: u32,
        h: u32,
        fps: Fps,
    ) -> Result<Box<dyn studio_video::record::FrameSink>, studio_video::record::RecordError> {
        if path.ends_with("iso-cam2.mp4") {
            return Ok(Box::new(FailsToFinish));
        }
        self.0.create(path, w, h, fps)
    }
}

#[test]
fn one_file_that_cannot_be_finished_does_not_lose_the_rest() {
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu, W, H));
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.add_source("cam2", Box::new(TestPattern::new(96, 54, Fps::F30)));
    eng.studio.switch(0, "both", None, Origin::Manual).unwrap();
    eng.start_recording(
        0,
        dir.path(),
        Box::new(PickyFactory(MemoryFactory(store.clone()))),
    )
    .unwrap();
    for n in 0..25 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
    }
    let m = eng.stop_recording(secs(1)).unwrap();
    assert_eq!(m.sources.len(), 1, "the good camera is listed");
    assert_eq!(m.sources[0].source, "cam1");
    assert_eq!(m.problems.len(), 1);
    assert!(m.problems[0].contains("cam2") && m.problems[0].contains("encoder gone"));
    assert!(
        dir.path().join("iso.json").exists(),
        "the manifest is written"
    );
    assert!(
        dir.path().join(EDIT_LIST_NAME).exists(),
        "so is the edit list"
    );
    assert!(m.program.is_some(), "and the program file is kept");
}

/// Like a real encoder: a file is made at one size and refuses pictures of another.
struct StrictFactory(MemoryFactory);
struct StrictSink {
    inner: Box<dyn studio_video::record::FrameSink>,
    w: u32,
    h: u32,
}
impl studio_video::record::FrameSink for StrictSink {
    fn write(&mut self, f: &Frame) -> Result<(), studio_video::record::RecordError> {
        if (f.width, f.height) != (self.w, self.h) {
            return Err(studio_video::record::RecordError::Sink(
                "picture is smaller than the file".into(),
            ));
        }
        self.inner.write(f)
    }
    fn finish(self: Box<Self>) -> Result<u64, studio_video::record::RecordError> {
        self.inner.finish()
    }
}
impl studio_video::record::SinkFactory for StrictFactory {
    fn create(
        &mut self,
        path: &std::path::Path,
        w: u32,
        h: u32,
        fps: Fps,
    ) -> Result<Box<dyn studio_video::record::FrameSink>, studio_video::record::RecordError> {
        Ok(Box::new(StrictSink {
            inner: self.0.create(path, w, h, fps)?,
            w,
            h,
        }))
    }
}

#[test]
fn the_program_file_follows_the_size_the_engine_renders_not_the_projects_canvas() {
    // The host renders a small preview-size program while the project canvas is 1080p.
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut proj = project();
    proj.canvas.width = 1920;
    proj.canvas.height = 1080;
    let mut eng = Engine::new(Studio::new(proj), Program::new(gpu, 160, 90));
    eng.add_source("cam1", Box::new(TestPattern::new(160, 90, Fps::F25)));
    eng.add_source("cam2", Box::new(TestPattern::new(96, 54, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.start_recording(
        0,
        dir.path(),
        Box::new(StrictFactory(MemoryFactory(store.clone()))),
    )
    .unwrap();
    for n in 0..25 {
        eng.tick(Fps::F25.time_of(n)).expect("every tick records");
    }
    let m = eng.stop_recording(secs(1)).unwrap();
    assert!(m.problems.is_empty(), "{:?}", m.problems);
    let prog = store.frames(&dir.path().join("program.mp4"));
    assert_eq!(prog.len(), 25, "a program picture every tick");
    assert_eq!((prog[0].width, prog[0].height), (160, 90));
    assert_eq!((m.canvas_width, m.canvas_height), (160, 90));
}

#[test]
fn an_engine_at_canvas_size_records_the_program_at_the_canvas_and_previews_small() {
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut proj = project();
    proj.canvas.width = 640;
    proj.canvas.height = 360;
    let mut eng = Engine::at_canvas_size(Studio::new(proj), gpu);
    eng.add_source("cam1", Box::new(TestPattern::new(160, 90, Fps::F25)));
    eng.add_source("cam2", Box::new(TestPattern::new(96, 54, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.start_recording(
        0,
        dir.path(),
        Box::new(StrictFactory(MemoryFactory(store.clone()))),
    )
    .unwrap();
    let mut preview = None;
    for n in 0..10 {
        let out = eng.tick(Fps::F25.time_of(n)).unwrap();
        preview = Some(out.live.scaled(160, 90));
    }
    let m = eng.stop_recording(secs(1)).unwrap();
    let prog = store.frames(&dir.path().join("program.mp4"));
    assert_eq!(
        (prog[0].width, prog[0].height),
        (640, 360),
        "the file is at the canvas size"
    );
    assert_eq!((m.canvas_width, m.canvas_height), (640, 360));
    let p = preview.unwrap();
    assert_eq!(
        (p.width, p.height),
        (160, 90),
        "the preview is separate and small"
    );
}

#[test]
fn scaling_a_picture_keeps_flat_colour_and_the_aspect_of_the_pixels() {
    let f = Frame::solid(64, 36, [10, 200, 30, 255], 7);
    for (w, h) in [(32, 18), (16, 9), (128, 72), (50, 50)] {
        let s = f.scaled(w, h);
        assert_eq!((s.width, s.height, s.pts), (w, h, 7));
        assert!(s.rgba.chunks(4).all(|p| p == [10, 200, 30, 255]), "{w}x{h}");
    }
    // A half-and-half picture keeps its halves.
    let mut two = Frame::solid(8, 2, [255, 0, 0, 255], 0);
    for y in 0..2 {
        for x in 4..8 {
            let i = (y * 8 + x) * 4;
            two.rgba[i..i + 4].copy_from_slice(&[0, 0, 255, 255]);
        }
    }
    let s = two.scaled(4, 1);
    assert_eq!(s.pixel(0, 0)[..3], [255, 0, 0]);
    assert_eq!(s.pixel(3, 0)[..3], [0, 0, 255]);
}

#[test]
fn audio_blocks_land_in_the_program_and_source_files_after_silence_up_to_their_start() {
    use studio_core::audio_track::AudioBlock;
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu, W, H));
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.add_source("cam2", Box::new(TestPattern::new(96, 54, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    assert!(eng.audio_sinks().is_none(), "not recording yet");
    eng.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    let mut audio = eng.audio_sinks().expect("recording");
    // One second of 48 kHz stereo that starts half a second in; blocks of 10 ms.
    let block = |at: u64, v: f32| AudioBlock {
        at_us: at,
        rate: 48_000,
        channels: 2,
        samples: vec![v; 480 * 2],
    };
    for i in 0..100u64 {
        let at = 500_000 + i * 10_000;
        audio.program.write(&block(at, 0.25)).unwrap();
        // Mono for a source, to check each file keeps its own layout.
        audio
            .sources
            .get_mut("cam1")
            .unwrap()
            .write(&AudioBlock {
                at_us: at,
                rate: 48_000,
                channels: 1,
                samples: vec![0.5; 480],
            })
            .unwrap();
    }
    for n in 0..50u64 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
    }
    let m = eng.stop_recording(secs(2)).unwrap();
    assert!(m.problems.is_empty(), "{:?}", m.problems);
    let prog = store
        .audio(&dir.path().join("program.mp4"))
        .expect("program audio");
    assert_eq!((prog.rate, prog.channels), (48_000, 2));
    // 0.5 s of silence, 1 s of signal, then silence up to the 2 s the recording ran.
    assert_eq!(prog.samples.len(), 2 * 96_000);
    assert!(prog.samples[..24_000 * 2].iter().all(|s| *s == 0.0));
    assert!(prog.samples[24_000 * 2..72_000 * 2]
        .iter()
        .all(|s| *s == 0.25));
    assert!(prog.samples[72_000 * 2..].iter().all(|s| *s == 0.0));
    let cam = store
        .audio(&dir.path().join("iso-cam1.mp4"))
        .expect("camera audio");
    assert_eq!((cam.rate, cam.channels), (48_000, 1));
    assert_eq!(cam.samples.len(), 96_000, "mono, held to the full 2 s");
    assert!(
        store.audio(&dir.path().join("iso-cam2.mp4")).is_none(),
        "no audio, no track"
    );
}

/// A writer that cannot carry audio, like Media Foundation's when no audio stream was declared.
struct NoAudioFactory(MemoryFactory);
struct NoAudioSink(Box<dyn studio_video::record::FrameSink>);
impl studio_video::record::FrameSink for NoAudioSink {
    fn write(&mut self, f: &Frame) -> Result<(), studio_video::record::RecordError> {
        self.0.write(f)
    }
    fn finish(self: Box<Self>) -> Result<u64, studio_video::record::RecordError> {
        self.0.finish()
    }
}
impl studio_video::record::SinkFactory for NoAudioFactory {
    fn create(
        &mut self,
        p: &std::path::Path,
        w: u32,
        h: u32,
        fps: Fps,
    ) -> Result<Box<dyn studio_video::record::FrameSink>, studio_video::record::RecordError> {
        Ok(Box::new(NoAudioSink(self.0.create(p, w, h, fps)?)))
    }
}

#[test]
fn audio_that_a_writer_cannot_take_is_reported_not_silently_lost() {
    use studio_core::audio_track::AudioBlock;
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu, W, H));
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.start_recording(
        0,
        dir.path(),
        Box::new(NoAudioFactory(MemoryFactory(MemoryStore::default()))),
    )
    .unwrap();
    let mut audio = eng.audio_sinks().unwrap();
    audio
        .program
        .write(&AudioBlock {
            at_us: 0,
            rate: 48_000,
            channels: 2,
            samples: vec![0.1; 960],
        })
        .unwrap();
    for n in 0..5 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
    }
    let m = eng.stop_recording(secs(1)).unwrap();
    assert!(
        m.problems
            .iter()
            .any(|p| p.contains("program") && p.contains("audio")),
        "{:?}",
        m.problems
    );
}

/// Opening a file takes a long time, as it does when an encoder starts up.
/// A file setup that takes `.1` of the test's own (virtual) time, not of the wall clock: the
/// test says how long the setup took by moving the clock, so it holds on a machine of any speed.
struct SlowFactory<F>(
    F,
    std::time::Duration,
    std::sync::Arc<std::sync::atomic::AtomicU64>,
);
impl<F: studio_video::record::SinkFactory> studio_video::record::SinkFactory for SlowFactory<F> {
    fn create(
        &mut self,
        p: &std::path::Path,
        w: u32,
        h: u32,
        fps: Fps,
    ) -> Result<Box<dyn studio_video::record::FrameSink>, studio_video::record::RecordError> {
        self.2.fetch_add(
            self.1.as_micros() as u64,
            std::sync::atomic::Ordering::SeqCst,
        );
        self.0.create(p, w, h, fps)
    }
}

#[test]
fn slow_setup_happens_before_the_clock_starts_so_a_two_second_recording_is_two_seconds() {
    use studio_core::audio_track::AudioBlock;
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu, W, H));
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    // A virtual clock: it moves only when the test moves it (a tick every 40 ms, and the setup's
    // 1.5 s), so a slow runner cannot make the engine miss its slots and report skipped pictures.
    let now = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let clock = || now.load(std::sync::atomic::Ordering::SeqCst);
    let advance = |us: u64| {
        now.fetch_add(us, std::sync::atomic::Ordering::SeqCst);
    };
    // The show is running before Record is pressed.
    for _ in 0..5 {
        eng.tick(clock()).unwrap();
        advance(40_000);
    }
    // Record: the slow setup (1.5 s per file) happens first, then the origin is taken once.
    let press = clock();
    let prepared = eng
        .prepare_recording(
            dir.path(),
            Box::new(SlowFactory(
                MemoryFactory(store.clone()),
                std::time::Duration::from_millis(1500),
                now.clone(),
            )),
            None,
        )
        .unwrap();
    let origin = clock();
    eng.begin_recording(prepared, origin).unwrap();
    assert_eq!(eng.recording_origin(), Some(origin));
    let mut audio = eng.audio_sinks().unwrap();
    // Audio and pictures share the origin: the first block starts at zero.
    let mut sent = 0u64;
    let mut last_tick = origin;
    let mut first_tick = None;
    let mut ticks = 0usize;
    while clock() - origin < 2_000_000 {
        last_tick = clock();
        eng.tick(last_tick).unwrap();
        ticks += 1;
        first_tick.get_or_insert(last_tick);
        // Audio for the time elapsed so far, in 10 ms blocks.
        while sent * 10_000 + 10_000 <= last_tick - origin {
            audio
                .program
                .write(&AudioBlock {
                    at_us: sent * 10_000,
                    rate: 48_000,
                    channels: 2,
                    samples: vec![0.1; 960],
                })
                .unwrap();
            sent += 1;
        }
        // Tick on the frame schedule.
        let next = origin + (((last_tick - origin) / 40_000) + 1) * 40_000;
        advance(next.saturating_sub(clock()));
    }
    let end = clock();
    let m = eng.stop_recording(end).unwrap();
    assert!(m.problems.is_empty(), "{:?}", m.problems);
    assert!(
        m.length_us.abs_diff(end - origin) < 5_000,
        "the manifest length is the real recorded length: {} vs {}",
        m.length_us,
        end - origin
    );
    // The setup (1.5 s per file, so well over 1.5 s in all) is not in the recording: the wall
    // time since the press is the setup plus the length, and the length is only the latter.
    let since_press = end - press;
    assert!(
        m.length_us + 1_500_000 <= since_press,
        "the length {} still contains the setup (press to end {since_press})",
        m.length_us
    );
    assert!(
        m.length_us >= 1_900_000,
        "it ran at least the 2 s asked for: {}",
        m.length_us
    );
    let prog = store.frames(&dir.path().join("program.mp4"));
    // One picture per tick, plus the closing hold: no back-fill of the setup time.
    assert!(
        (ticks..=ticks + 2).contains(&prog.len()),
        "{} pictures for {ticks} ticks",
        prog.len()
    );
    assert_eq!(
        prog[0].pts,
        first_tick.unwrap() - origin,
        "the first picture is the first tick, not a back-filled start"
    );
    assert!(
        prog.last().unwrap().pts.abs_diff(last_tick - origin) < 5_000
            || prog.last().unwrap().pts >= last_tick - origin,
        "the last picture is the last tick or the hold to the stop"
    );
    let a = store.audio(&dir.path().join("program.mp4")).unwrap();
    let audio_s = a.samples.len() as f64 / 2.0 / 48_000.0;
    assert!(
        (audio_s - m.length_us as f64 / 1e6).abs() < 0.05,
        "the sound is the recorded length: {audio_s} s against {} us",
        m.length_us
    );
}

#[test]
fn a_stall_of_more_than_a_second_is_reported_with_its_length_and_time() {
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu, W, H));
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    for n in 0..10u64 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
    }
    // Nothing for 1.5 s, then ticks again; and a short 0.5 s gap that is not worth a note.
    let resume = Fps::F25.time_of(9) + 1_500_000;
    for n in 0..5u64 {
        eng.tick(resume + Fps::F25.time_of(n)).unwrap();
    }
    eng.tick(resume + 4 * 40_000 + 500_000).unwrap();
    let m = eng.stop_recording(resume + 2_000_000).unwrap();
    assert_eq!(m.problems.len(), 1, "{:?}", m.problems);
    assert!(
        m.problems[0].contains("stalled for 1.5 s at 0.4 s"),
        "{:?}",
        m.problems
    );
}
