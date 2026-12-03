use snapeye_core::{
    Capabilities, CaptureBackend, CaptureTarget, Error, Frame as BackendFrame, PixelFormat, Result,
};
use studio_core::time::{ms, Fps};
use studio_video::capture_source::{from_backend, CaptureSource};
use studio_video::outputs::{MemoryOutput, OutputRole, OutputSet};
use studio_video::sources::VideoSource;
use studio_video::Frame;

struct Fake {
    calls: u32,
    fail: bool,
}

impl CaptureBackend for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn capture_still(&mut self, _t: &CaptureTarget) -> Result<BackendFrame> {
        self.calls += 1;
        if self.fail {
            return Err(Error::Backend("window closed".into()));
        }
        // 2x1 BGRA with 4 bytes of row padding.
        Ok(BackendFrame {
            width: 2,
            height: 1,
            format: PixelFormat::Bgra8,
            stride: 12,
            data: vec![10, 20, 30, 0, 40, 50, 60, 0, 9, 9, 9, 9],
            pts_us: 0,
        })
    }
}

#[test]
fn backend_frames_become_tight_rgba_with_opaque_alpha() {
    let b = Fake {
        calls: 0,
        fail: false,
    }
    .capture_still(&CaptureTarget::Screen { monitor: None })
    .unwrap();
    let f = from_backend(&b, 77);
    assert_eq!(f.rgba, vec![30, 20, 10, 255, 60, 50, 40, 255]);
    assert_eq!(f.pts, 77);
}

#[test]
fn a_capture_source_asks_the_backend_once_per_frame_slot() {
    let mut s = CaptureSource::new(
        Box::new(Fake {
            calls: 0,
            fail: false,
        }),
        CaptureTarget::Screen { monitor: None },
        Fps::F25,
        "Screen 1",
    );
    assert!(s.poll(0).is_some());
    assert!(s.poll(ms(10)).is_none(), "same slot");
    assert!(s.poll(ms(41)).is_some());
    assert_eq!(s.size(), Some((2, 1)));
    assert_eq!(s.describe(), "Screen 1");
}

#[test]
fn a_failing_capture_keeps_the_last_picture_and_reports_why() {
    let mut s = CaptureSource::new(
        Box::new(Fake {
            calls: 0,
            fail: true,
        }),
        CaptureTarget::Window { id: 1 },
        Fps::F30,
        "Slides",
    );
    assert!(s.poll(0).is_none());
    assert!(s.last_error.as_deref().unwrap().contains("window closed"));
}

#[test]
fn outputs_receive_pictures_by_role() {
    let (prog, sanct, sanct2) = (
        MemoryOutput::default(),
        MemoryOutput::default(),
        MemoryOutput::default(),
    );
    let mut set = OutputSet::default();
    set.add(OutputRole::Program, Box::new(prog.clone()));
    set.add(OutputRole::Sanctuary, Box::new(sanct.clone()));
    set.add(OutputRole::Sanctuary, Box::new(sanct2.clone()));
    assert_eq!(set.count(OutputRole::Sanctuary), 2);
    let slides = Frame::solid(2, 2, [255, 255, 255, 255], 0);
    let cams = Frame::solid(2, 2, [1, 2, 3, 255], 0);
    // The sanctuary shows the slides while the program shows the cameras.
    set.present(OutputRole::Sanctuary, &slides);
    set.present(OutputRole::Program, &cams);
    assert_eq!(prog.frames.lock().unwrap().len(), 1);
    assert_eq!(prog.frames.lock().unwrap()[0], cams);
    assert_eq!(sanct.frames.lock().unwrap()[0], slides);
    assert_eq!(sanct2.frames.lock().unwrap()[0], slides);
    set.close(OutputRole::Sanctuary);
    set.present(OutputRole::Sanctuary, &slides);
    assert_eq!(
        sanct.frames.lock().unwrap().len(),
        1,
        "closed outputs get nothing more"
    );
}

#[test]
fn a_pushed_source_delivers_the_newest_picture_once_and_feeds_the_engine_and_the_iso() {
    use studio_core::edit::Origin;
    use studio_core::project::Project;
    use studio_core::scene::{Layer, Scene, Source, SourceKind};
    use studio_core::studio::Studio;
    use studio_core::time::Fps;
    use studio_video::engine::Engine;
    use studio_video::program::Program;
    use studio_video::record::{MemoryFactory, MemoryStore};
    use studio_video::sources::{PushSource, VideoSource};
    use studio_video::{gpu_for_tests, Frame};

    // The bare source: newest wins, each picture once, any size.
    let (mut src, h) = PushSource::new("Phone");
    assert!(src.poll(0).is_none() && src.size().is_none());
    h.set_frame(Frame::solid(8, 8, [1, 1, 1, 255], 1));
    h.set_frame(Frame::solid(16, 9, [2, 2, 2, 255], 2));
    let f = src.poll(10).expect("the newest");
    assert_eq!((f.width, f.pts), (16, 2));
    assert!(src.poll(11).is_none(), "delivered once");
    assert_eq!(src.size(), Some((16, 9)));
    assert_eq!(src.describe(), "Phone");
    assert_eq!(h.clone().count(), 2);

    // Through the engine and into the recording.
    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = Project::new("t");
    p.canvas.width = 64;
    p.canvas.height = 36;
    p.fps = Fps::F25;
    p.sources.push(Source {
        id: "phone".into(),
        name: "phone".into(),
        kind: SourceKind::Camera {
            device: "phone".into(),
        },
    });
    p.scenes.push(Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("phone")],
    });
    let mut eng = Engine::new(Studio::new(p), Program::new(gpu, 64, 36));
    let handle = eng.add_push_source("phone", "Phone");
    eng.studio.switch(0, "s", None, Origin::Manual).unwrap();
    assert!(!eng.set_source_frame("nobody", Frame::solid(2, 2, [0; 4], 0)));
    let store = MemoryStore::default();
    let dir = tempfile::tempdir().unwrap();
    assert!(eng.set_source_frame("phone", Frame::solid(32, 18, [255, 0, 0, 255], 0)));
    eng.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    let mut live = Vec::new();
    for n in 0..10u64 {
        let now = Fps::F25.time_of(n);
        if n == 5 {
            // A different size, from a clone of the handle on another thread.
            let h2 = handle.clone();
            std::thread::spawn(move || h2.set_frame(Frame::solid(80, 45, [0, 0, 255, 255], now)))
                .join()
                .unwrap();
        }
        live.push(eng.tick(now).unwrap().live);
    }
    eng.stop_recording(1_000_000).unwrap();
    assert!(live[2].pixel(32, 18)[0] > 240, "red at first");
    assert!(live[8].pixel(32, 18)[2] > 240, "blue after the push");
    let iso = store.frames(&dir.path().join("iso-phone.mp4"));
    assert!(iso.len() >= 2, "the ISO got both pictures: {}", iso.len());
    assert_eq!((iso[0].width, iso[0].height), (32, 18));
}
