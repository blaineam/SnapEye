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
