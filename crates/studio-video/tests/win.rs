//! Windows only: real Media Foundation files, cameras and windows (the hosted runner has the
//! software H.264 encoder and decoder, and a desktop).
#![cfg(windows)]

use std::collections::HashMap;

use snapeye_platform::studio_win::OutputPlacement;
use studio_core::edit::{EditList, Origin};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{secs, Fps};
use studio_core::transition::Transition;
use studio_video::engine::Engine;
use studio_video::outputs::OutputSurface;
use studio_video::program::Program;
use studio_video::record::{SinkFactory, EDIT_LIST_NAME};
use studio_video::rerender::{self, IsoReader};
use studio_video::sources::{CameraProvider, ShowClock, TestPattern, VideoSource};
use studio_video::win::{Mp4Iso, Mp4Sinks, WinCameras, WinOutput};
use studio_video::{gpu_for_tests, Frame};

const W: u32 = 320;
const H: u32 = 180;

fn psnr(a: &Frame, b: &Frame) -> f64 {
    let mut se = 0f64;
    for (x, y) in a.rgba.iter().zip(&b.rgba) {
        let d = f64::from(*x) - f64::from(*y);
        se += d * d;
    }
    let mse = se / a.rgba.len() as f64;
    if mse == 0.0 {
        99.0
    } else {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    }
}

#[test]
fn an_mp4_written_and_read_back_has_every_frame_in_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.mp4");
    let mut sinks = Mp4Sinks { hardware: false };
    let mut sink = sinks.create(&path, W, H, Fps::F25).unwrap();
    let tp = TestPattern::new(W, H, Fps::F25);
    for n in 0..50 {
        sink.write(&tp.frame_number(n)).unwrap();
    }
    assert_eq!(sink.finish().unwrap(), 50);
    let mut iso = Mp4Iso::open(&path).unwrap();
    let mut seen = 0;
    for n in 0..50u64 {
        let t = Fps::F25.time_of(n);
        let f = iso.frame_at(t).expect("a picture");
        assert_eq!((f.width, f.height), (W, H));
        assert!(
            f.pts.abs_diff(t) < 40_000,
            "frame {n} stamped {} for {t}",
            f.pts
        );
        if TestPattern::read_counter(&f) == n {
            seen += 1;
        }
    }
    assert!(
        seen >= 45,
        "the frame counter survives H.264 in {seen} of 50 frames"
    );
    assert!(iso.frame_at(0).is_some(), "can seek back to the start");
}

#[test]
fn the_test_camera_delivers_pictures_on_the_show_clock() {
    let clock = ShowClock::start();
    let mut cam = WinCameras.open("test", &clock).unwrap();
    let mut got = Vec::new();
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        if let Some(f) = cam.poll(clock.now()) {
            got.push(f);
        }
        if got.len() >= 10 {
            break;
        }
    }
    assert!(got.len() >= 10, "got {} pictures", got.len());
    assert!(got.windows(2).all(|w| w[0].pts < w[1].pts));
    let last = got.last().unwrap();
    assert!(
        last.pts <= clock.now() + 50_000,
        "stamps are on the show clock"
    );
}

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
    for (s, src) in [("wide", "cam1"), ("pastor", "cam2")] {
        p.scenes.push(Scene {
            id: s.into(),
            name: s.into(),
            layers: vec![Layer::full(src)],
        });
    }
    p
}

#[test]
fn a_real_recording_re_renders_to_the_live_picture() {
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let proj = project();
    let mut eng = Engine::new(Studio::new(proj.clone()), Program::new(gpu.clone(), W, H));
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.add_source("cam2", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.start_recording(0, dir.path(), Box::new(Mp4Sinks { hardware: false }))
        .unwrap();
    let mut live = Vec::new();
    for n in 0..100u64 {
        let now = Fps::F25.time_of(n);
        if n == 50 {
            eng.studio
                .switch(
                    now,
                    "pastor",
                    Some(Transition::Fade {
                        duration_us: 800_000,
                    }),
                    Origin::Manual,
                )
                .unwrap();
        }
        live.push(eng.tick(now).unwrap().live);
    }
    let m = eng.stop_recording(secs(4)).unwrap();
    assert_eq!(m.sources.len(), 2);
    for f in m.sources.iter().map(|s| &s.file).chain(m.program.as_ref()) {
        let len = std::fs::metadata(dir.path().join(f)).unwrap().len();
        assert!(len > 1000, "{f} is {len} bytes");
    }
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join(EDIT_LIST_NAME)).unwrap())
            .unwrap();
    let mut readers: HashMap<String, Box<dyn IsoReader>> = HashMap::new();
    for s in &m.sources {
        readers.insert(
            s.source.clone(),
            Box::new(Mp4Iso::open(&dir.path().join(&s.file)).unwrap()),
        );
    }
    let mut program = Program::new(gpu, W, H);
    let out_path = dir.path().join("final.mp4");
    let mut sinks = Mp4Sinks { hardware: false };
    let mut sink = sinks.create(&out_path, W, H, m.fps).unwrap();
    let sum = rerender::render(
        &proj,
        &edit,
        &mut readers,
        &mut program,
        m.fps,
        m.length_us,
        sink.as_mut(),
    )
    .unwrap();
    assert_eq!(sum.frames, 100);
    assert_eq!(sink.finish().unwrap(), 100);
    // Read the final file back and compare with the live program, allowing for two lossy passes.
    let mut fin = Mp4Iso::open(&out_path).unwrap();
    let mut worst = 99.0f64;
    for (n, l) in live.iter().enumerate() {
        let f = fin.frame_at(Fps::F25.time_of(n as u64)).unwrap();
        worst = worst.min(psnr(&f, l));
    }
    assert!(
        worst > 18.0,
        "worst PSNR {worst:.1} dB between the re-render and the live program"
    );
}

#[test]
fn an_output_window_shows_the_pictures_it_is_given() {
    let mut out = WinOutput::open(
        "SnapEye test output",
        OutputPlacement {
            x: 10,
            y: 10,
            width: 320,
            height: 180,
            borderless: true,
        },
    )
    .unwrap();
    for n in 0..5 {
        out.present(&TestPattern::new(64, 36, Fps::F25).frame_number(n));
    }
    assert_eq!(out.presented(), 5);
}

#[test]
fn the_screen_is_a_source_through_the_windows_capture_backend() {
    use snapeye_core::CaptureTarget;
    use studio_video::capture_source::CaptureSource;
    let mut s = CaptureSource::new(
        snapeye_platform::default_backend(),
        CaptureTarget::Screen { monitor: Some(0) },
        Fps::F30,
        "Screen 1",
    );
    let f = s
        .poll(0)
        .unwrap_or_else(|| panic!("no screen picture: {:?}", s.last_error));
    assert!(
        f.width >= 640 && f.height >= 480,
        "{}x{}",
        f.width,
        f.height
    );
    assert!(f.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
}
