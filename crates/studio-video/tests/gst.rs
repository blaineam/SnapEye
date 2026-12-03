//! MP4 files through GStreamer (macOS, Linux): the encoder choice (pure), then real files: a
//! round trip, gaps on the frame grid, and a recording that re-renders to the live picture.
//! Without GStreamer the real tests skip; CI sets `STUDIO_REQUIRE_GST=1` so they cannot.

use std::collections::HashMap;
use std::path::Path;

use studio_core::edit::{EditList, Origin};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{secs, Fps};
use studio_core::transition::Transition;
use studio_video::engine::Engine;
use studio_video::gstmedia::{
    auto_kbps, encoder_candidates, encoder_fragment, read_pipeline, write_pipeline, GstIso,
    GstSinks,
};
use studio_video::program::Program;
use studio_video::record::{SinkFactory, EDIT_LIST_NAME};
use studio_video::rerender::{self, IsoReader};
use studio_video::sources::TestPattern;
use studio_video::{gpu_for_tests, Frame};

const W: u32 = 320;
const H: u32 = 180;

fn sinks() -> Option<GstSinks> {
    let s = GstSinks::new(false);
    if s.is_none() {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "GStreamer with an H.264 encoder is required here"
        );
    }
    s
}

#[test]
fn encoders_are_chosen_best_first_from_what_is_installed() {
    let all = |_: &str| true;
    let l = encoder_candidates(&all, true, true);
    let names: Vec<_> = l.iter().map(|e| e.element).collect();
    assert_eq!(
        names,
        [
            "vtenc_h264_hw",
            "vah264enc",
            "nvh264enc",
            "vtenc_h264",
            "x264enc",
            "openh264enc"
        ]
    );
    let sw = encoder_candidates(&all, false, false);
    assert_eq!(
        sw.iter().map(|e| e.element).collect::<Vec<_>>(),
        ["x264enc", "openh264enc"],
        "no hardware asked for: software only"
    );
    let only_x264 = |n: &str| n == "x264enc";
    assert_eq!(encoder_candidates(&only_x264, true, false).len(), 1);
    assert!(encoder_candidates(&|_: &str| false, true, true).is_empty());
}

#[test]
fn encoder_settings_never_use_b_frames_and_scale_with_the_picture() {
    let l = encoder_candidates(&|_: &str| true, true, true);
    for e in &l {
        let f = encoder_fragment(e, 4000, 25);
        assert!(!f.contains("bframes=2"), "{f}");
    }
    assert!(encoder_fragment(&l[0], 4000, 25).contains("allow-frame-reordering=false"));
    assert!(auto_kbps(1920, 1080, 30) > auto_kbps(640, 360, 30));
    assert_eq!(auto_kbps(16, 16, 1), 1_000);
}

#[test]
fn the_pipelines_carry_the_size_and_a_path_with_spaces_as_one_argument() {
    let e = &encoder_candidates(&|n: &str| n == "x264enc", false, false)[0];
    let args = write_pipeline(Path::new("/tmp/my dir/a.mp4"), 640, 360, 30, e);
    assert!(args.iter().any(|a| a == "width=640"));
    assert!(args.iter().any(|a| a == "framerate=30/1"));
    assert_eq!(args.last().unwrap(), "location=\"/tmp/my dir/a.mp4\"");
    let r = read_pipeline(Path::new("/tmp/my dir/a.mp4"));
    assert!(r.contains(&"location=\"/tmp/my dir/a.mp4\"".to_string()));
    assert!(r.contains(&"fdsink".to_string()));
}

#[test]
fn an_mp4_written_and_read_back_has_every_frame_in_time() {
    let Some(mut s) = sinks() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.mp4");
    let mut sink = s.create(&path, W, H, Fps::F25).unwrap();
    let tp = TestPattern::new(W, H, Fps::F25);
    for n in 0..50 {
        sink.write(&tp.frame_number(n)).unwrap();
    }
    assert_eq!(sink.finish().unwrap(), 50);
    assert!(std::fs::metadata(&path).unwrap().len() > 1000);
    let mut iso = GstIso::open(&path, W, H, Fps::F25).unwrap();
    let mut seen = 0;
    for n in 0..50u64 {
        let t = Fps::F25.time_of(n);
        let f = iso.frame_at(t).expect("a picture");
        assert_eq!((f.width, f.height), (W, H));
        assert_eq!(f.pts, t, "frames sit on the grid");
        if TestPattern::read_counter(&f) == n {
            seen += 1;
        }
    }
    assert!(
        seen >= 45,
        "the frame counter survives H.264 in {seen} of 50"
    );
    assert!(iso.frame_at(0).is_some(), "can seek back to the start");
}

#[test]
fn a_late_picture_is_preceded_by_copies_and_an_early_one_is_dropped() {
    let Some(mut s) = sinks() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gap.mp4");
    let mut sink = s.create(&path, 64, 64, Fps::F25).unwrap();
    let red = |t| Frame::solid(64, 64, [255, 0, 0, 255], t);
    let blue = |t| Frame::solid(64, 64, [0, 0, 255, 255], t);
    sink.write(&red(0)).unwrap();
    sink.write(&red(1_000)).unwrap(); // same slot: dropped
    sink.write(&blue(Fps::F25.time_of(10))).unwrap(); // nine slots late
    assert_eq!(
        sink.finish().unwrap(),
        11,
        "slots 0 to 10, one picture each"
    );
    let mut iso = GstIso::open(&path, 64, 64, Fps::F25).unwrap();
    let a = iso.frame_at(Fps::F25.time_of(5)).unwrap();
    let b = iso.frame_at(Fps::F25.time_of(10)).unwrap();
    assert!(
        a.pixel(32, 32)[0] > 200 && a.pixel(32, 32)[2] < 60,
        "still red"
    );
    assert!(b.pixel(32, 32)[2] > 200 && b.pixel(32, 32)[0] < 60, "blue");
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

fn psnr(a: &Frame, b: &Frame) -> f64 {
    let se: f64 = a
        .rgba
        .iter()
        .zip(&b.rgba)
        .map(|(x, y)| {
            let d = f64::from(*x) - f64::from(*y);
            d * d
        })
        .sum();
    let mse = se / a.rgba.len() as f64;
    if mse == 0.0 {
        99.0
    } else {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    }
}

#[test]
fn a_real_recording_re_renders_to_the_live_picture() {
    let Some(sinks_a) = sinks() else { return };
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let proj = project();
    let mut eng = Engine::new(Studio::new(proj.clone()), Program::new(gpu.clone(), W, H));
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.add_source("cam2", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.start_recording(0, dir.path(), Box::new(sinks_a))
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
    assert_eq!(m.sources.len(), 2, "problems: {:?}", m.problems);
    assert!(m.problems.is_empty(), "{:?}", m.problems);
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
            Box::new(GstIso::open(&dir.path().join(&s.file), s.width, s.height, m.fps).unwrap()),
        );
    }
    let mut program = Program::new(gpu, W, H);
    let out_path = dir.path().join("final.mp4");
    let mut s2 = sinks().unwrap();
    let mut sink = s2.create(&out_path, W, H, m.fps).unwrap();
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
    sink.finish().unwrap();
    let mut fin = GstIso::open(&out_path, W, H, m.fps).unwrap();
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

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// 64x36, 8 frames, left half opaque red and right half transparent (made with ffmpeg:
/// `geq` alpha, VP9 yuva420p / ProRes 4444 yuva444p10le).
#[test]
fn stingers_come_from_videos_with_alpha() {
    use studio_video::stinger::Stinger;
    if !studio_video::gstmedia::available() {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "GStreamer is required here"
        );
        return;
    }
    for name in ["alpha.webm", "alpha.mov"] {
        let s = match Stinger::from_video(&fixture(name), Fps::F25) {
            Ok(s) => s,
            Err(e) => {
                // A GStreamer without the VP9 or ProRes decoder cannot play that file; CI sets
                // the requirement so a missing decoder there is a failure.
                assert!(
                    std::env::var("STUDIO_REQUIRE_GST").is_err(),
                    "{name} did not decode: {e}"
                );
                continue;
            }
        };
        // The VP9 alpha decoder sometimes drops the very last picture at end of stream.
        assert!((7..=8).contains(&s.len()), "{name}: {} frames", s.len());
        let f = s.frame_at(0).unwrap();
        assert_eq!((f.width, f.height), (64, 36));
        let (left, right) = (f.pixel(10, 10), f.pixel(50, 10));
        assert_eq!(left[3], 255, "{name}: the left half is opaque: {left:?}");
        assert!(left[0] > 200 && left[1] < 60, "{name}: and red: {left:?}");
        assert!(
            right[3] < 10,
            "{name}: the right half is transparent: {right:?}"
        );
    }
}

#[test]
fn a_missing_video_is_an_error_not_a_panic() {
    use studio_video::stinger::Stinger;
    assert!(Stinger::from_video(Path::new("/no/such/file.webm"), Fps::F25).is_err());
}

// ---- the delay buffer's H.264 segments ----

use studio_video::delay::{DelayBuffer, SegmentCodec};
use studio_video::gstmedia::{choose_delay_codec, delay_codec, DelayCodecChoice, H264SegmentCodec};

#[test]
fn the_delay_codec_choice_prefers_hardware_then_software_then_lossless() {
    let hw = encoder_candidates(&|n: &str| n == "vtenc_h264_hw", true, true)[0].clone();
    let sw = encoder_candidates(&|n: &str| n == "x264enc", false, false)[0].clone();
    let hd30 = 1920 * 1080 * 30;
    assert_eq!(
        choose_delay_codec(&[hw.clone(), sw.clone()], false, hd30),
        DelayCodecChoice::HardwareH264(hw)
    );
    assert_eq!(
        choose_delay_codec(std::slice::from_ref(&sw), true, hd30),
        DelayCodecChoice::SoftwareH264(sw.clone())
    );
    assert_eq!(
        choose_delay_codec(std::slice::from_ref(&sw), false, hd30),
        DelayCodecChoice::DeltaRle,
        "software H.264 only when allowed"
    );
    assert_eq!(
        choose_delay_codec(&[sw], true, hd30 * 4),
        DelayCodecChoice::DeltaRle,
        "4K60 is too much for software x264"
    );
    assert_eq!(choose_delay_codec(&[], true, 1), DelayCodecChoice::DeltaRle);
}

fn moving_frames(n: u64, w: u32, h: u32) -> Vec<Frame> {
    let tp = TestPattern::new(w, h, Fps::F25);
    (0..n).map(|i| tp.frame_number(i)).collect()
}

#[test]
fn an_h264_segment_round_trips_with_stamps_and_a_big_saving() {
    let Some(s) = sinks() else { return };
    let mut codec = H264SegmentCodec::new(s.encoder().clone(), 25);
    let frames = moving_frames(25, 640, 360);
    let data = codec.encode(&frames).unwrap();
    let raw = 25 * 640 * 360 * 4;
    assert!(data.len() * 10 < raw, "{} bytes for {raw} raw", data.len());
    let back = codec.decode(&data).unwrap();
    assert_eq!(back.len(), 25);
    for (a, b) in frames.iter().zip(&back) {
        assert_eq!(a.pts, b.pts);
        assert_eq!((b.width, b.height), (640, 360));
    }
    let counters = back
        .iter()
        .zip(0u64..)
        .filter(|(f, n)| TestPattern::read_counter(f) == *n)
        .count();
    assert!(
        counters >= 22,
        "the frame counter survives in {counters} of 25"
    );
}

#[test]
fn the_delay_buffer_holds_h264_segments_and_plays_them_back_late() {
    let Some(s) = sinks() else { return };
    let codec = Box::new(H264SegmentCodec::new(s.encoder().clone(), 25));
    let mut buf = DelayBuffer::new(1_000_000, 64 << 20, 25, codec);
    for f in moving_frames(100, 320, 180) {
        buf.push(f).unwrap();
    }
    assert_eq!(buf.codec_name(), s.encoder().label);
    let out = buf.pop(Fps::F25.time_of(60)).unwrap().expect("a picture");
    assert!(
        out.pts <= Fps::F25.time_of(60) - 1_000_000 + 40_000,
        "held back by the delay: {}",
        out.pts
    );
    assert!(
        buf.bytes_used() < 100 * 320 * 180 * 4 / 4,
        "compressed: {}",
        buf.bytes_used()
    );
}

#[test]
fn the_real_selection_picks_something_that_works() {
    if !studio_video::gstmedia::available() {
        return;
    }
    let (choice, mut codec) = delay_codec(true, 640, 360, 25);
    let frames = moving_frames(10, 640, 360);
    let data = codec.encode(&frames).unwrap();
    let back = codec.decode(&data).unwrap();
    assert_eq!(back.len(), 10, "{choice:?} works");
}

#[test]
fn the_engine_picks_the_codec_and_delays_the_program() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu, W, H));
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.add_source("cam2", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    let choice = eng.enable_delay(1_000_000, 256 << 20, true);
    if studio_video::gstmedia::available() {
        assert_ne!(
            choice,
            DelayCodecChoice::DeltaRle,
            "an encoder is installed"
        );
    }
    let mut delayed = None;
    for n in 0..75u64 {
        let out = eng.tick(Fps::F25.time_of(n)).unwrap();
        if n == 60 {
            delayed = out.delayed;
        }
    }
    let d = delayed.expect("a delayed picture once the delay has passed");
    assert!(
        d.pts <= Fps::F25.time_of(60) - 1_000_000 + 80_000,
        "{}",
        d.pts
    );
}
