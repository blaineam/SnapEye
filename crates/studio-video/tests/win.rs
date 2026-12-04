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
    for (s, src) in [("wide", "cam1"), ("speaker", "cam2")] {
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
                    "speaker",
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

fn goertzel(x: &[f32], channels: usize, rate: f32, hz: f32) -> f32 {
    let w = 2.0 * std::f32::consts::PI * hz / rate;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for f in x.chunks(channels) {
        let s = f[0] + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let n = (x.len() / channels) as f32;
    (s1 * s1 + s2 * s2 - c * s1 * s2).sqrt() / n
}

#[test]
fn a_recording_with_a_tone_has_an_aac_track_of_the_right_length_pitch_and_sync() {
    use studio_core::audio_track::AudioBlock;
    use studio_video::record::AudioFormat;
    let Some(gpu) = gpu_for_tests() else { return };
    let fmt = AudioFormat {
        rate: 48_000,
        channels: 2,
    };
    // A runner without the AAC encoder cannot make the file: say so and let the compile stand.
    {
        let probe = tempfile::tempdir().unwrap();
        let mut sinks = Mp4Sinks { hardware: false };
        if let Err(e) = sinks.create_av(&probe.path().join("p.mp4"), 64, 64, Fps::F25, Some(fmt)) {
            eprintln!("SKIPPED: no AAC encoder on this machine ({e})");
            return;
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut eng = Engine::new(
        Studio::new(project()),
        studio_video::program::Program::new(gpu, W, H),
    );
    eng.add_source(
        "cam1",
        Box::new(studio_video::sources::ColorSource::new(
            W,
            H,
            [255, 0, 0, 255],
        )),
    );
    eng.add_source(
        "cam2",
        Box::new(studio_video::sources::ColorSource::new(
            W,
            H,
            [0, 0, 255, 255],
        )),
    );
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.start_recording_with_audio(
        0,
        dir.path(),
        Box::new(Mp4Sinks { hardware: false }),
        Some(fmt),
    )
    .unwrap();
    let mut audio = eng.audio_sinks().expect("recording");
    let rate = 48_000u32;
    let mut phase = 0usize;
    for i in 0..100u64 {
        let at = 1_000_000 + i * 10_000;
        if at >= 2_000_000 {
            break;
        }
        let mut samples = Vec::with_capacity(960);
        for _ in 0..480 {
            let v = 0.5 * (2.0 * std::f32::consts::PI * 440.0 * phase as f32 / rate as f32).sin();
            samples.extend([v, v]);
            phase += 1;
        }
        audio
            .program
            .write(&AudioBlock {
                at_us: at,
                rate,
                channels: 2,
                samples,
            })
            .unwrap();
    }
    for n in 0..50u64 {
        let now = Fps::F25.time_of(n);
        if now == secs(1) {
            eng.studio
                .switch(
                    now,
                    "speaker",
                    Some(studio_core::transition::Transition::Cut),
                    Origin::Manual,
                )
                .unwrap();
        }
        eng.tick(now).unwrap();
    }
    let m = eng.stop_recording(secs(2)).unwrap();
    assert!(m.problems.is_empty(), "{:?}", m.problems);

    let prog = dir.path().join("program.mp4");
    let (r, ch, pcm) = snapeye_platform::studio_win::read_audio_f32(&prog)
        .unwrap()
        .expect("the program file has an audio track");
    assert_eq!((r, ch), (48_000, 2));
    let secs_of_audio = pcm.len() as f32 / 2.0 / rate as f32;
    assert!(
        (secs_of_audio - 2.0).abs() < 0.2,
        "about 2 s of audio: {secs_of_audio}"
    );
    let half = (pcm.len() / 2) & !1;
    let on = goertzel(&pcm[half + 4000..], 2, rate as f32, 440.0);
    let off = goertzel(&pcm[half + 4000..], 2, rate as f32, 1000.0);
    assert!(on > 0.1 && on > 20.0 * off, "440 Hz {on} vs 1000 Hz {off}");
    let onset = pcm
        .chunks(2)
        .position(|f| f[0].abs() > 0.1)
        .expect("a tone") as f32
        / rate as f32;
    let mut iso = Mp4Iso::open(&prog).unwrap();
    let flip = (0..50u64)
        .find(|n| {
            iso.frame_at(Fps::F25.time_of(*n))
                .is_some_and(|f| f.pixel(W / 2, H / 2)[2] > 128)
        })
        .map(|n| Fps::F25.time_of(n) as f32 / 1e6)
        .expect("the picture turns blue");
    assert!(
        (onset - flip).abs() < 0.04,
        "tone at {onset} s, picture at {flip} s"
    );
}
