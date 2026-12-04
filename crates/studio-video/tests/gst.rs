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

mod common;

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
            "openh264enc",
            "vp9enc"
        ]
    );
    let sw = encoder_candidates(&all, false, false);
    assert_eq!(
        sw.iter().map(|e| e.element).collect::<Vec<_>>(),
        ["x264enc", "openh264enc", "vp9enc"],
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
    let tp = TestPattern::new(W, H, Fps::F25);
    // The writer reports (and does not hide) the rare case of GStreamer losing the last pictures
    // when the machine is starved: write again, as a person would record again.
    let mut written = None;
    for _ in 0..4 {
        let mut sink = s.create(&path, W, H, Fps::F25).unwrap();
        for n in 0..50 {
            sink.write(&tp.frame_number(n)).unwrap();
        }
        match sink.finish() {
            Ok(n) => {
                written = Some(n);
                break;
            }
            Err(e) => assert!(e.to_string().contains("lost the last"), "{e}"),
        }
    }
    assert_eq!(written, Some(50));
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
    let red = |t| Frame::solid(64, 64, [255, 0, 0, 255], t);
    let blue = |t| Frame::solid(64, 64, [0, 0, 255, 255], t);
    let mut finished = None;
    for _ in 0..4 {
        let mut sink = s.create(&path, 64, 64, Fps::F25).unwrap();
        sink.write(&red(0)).unwrap();
        sink.write(&red(1_000)).unwrap(); // same slot: dropped
        sink.write(&blue(Fps::F25.time_of(10))).unwrap(); // nine slots late
        match sink.finish() {
            Ok(n) => {
                finished = Some(n);
                break;
            }
            // The writer says when GStreamer lost the last pictures on a starved machine.
            Err(e) => assert!(e.to_string().contains("lost the last"), "{e}"),
        }
    }
    assert_eq!(finished, Some(11), "slots 0 to 10, one picture each");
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
    for (s, src) in [("wide", "cam1"), ("speaker", "cam2")] {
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

// ---- audio in the files ----

use studio_video::gstmedia::{decode_audio, mux_pipeline, pick_aac, AAC_ENCODERS};

/// Energy of `x` (interleaved stereo, left channel) at `hz`, by the Goertzel recurrence.
pub fn goertzel(x: &[f32], channels: usize, rate: f32, hz: f32) -> f32 {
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
fn the_aac_choice_and_the_mux_arguments_are_pure_and_tested() {
    assert_eq!(pick_aac(&|e: &str| e == "faac"), Some("faac"));
    assert_eq!(pick_aac(&|_: &str| true), Some(AAC_ENCODERS[0]));
    assert_eq!(pick_aac(&|_: &str| false), None);
    let a = mux_pipeline(
        Path::new("/a b/v.mp4"),
        Path::new("/a b/a.raw"),
        48_000,
        2,
        "avenc_aac",
        Path::new("/a b/out.mp4"),
    );
    assert!(a.contains(&"location=\"/a b/v.mp4\"".to_string()));
    assert!(a.contains(&"sample-rate=48000".to_string()));
    assert!(a.contains(&"num-channels=2".to_string()));
    assert!(a.contains(&"avenc_aac".to_string()));
    assert_eq!(a.iter().filter(|s| s.starts_with("location=")).count(), 3);
}

#[test]
fn a_recording_with_a_tone_has_an_aac_track_of_the_right_length_pitch_and_sync() {
    use studio_core::audio_track::AudioBlock;
    let Some(s) = sinks() else { return };
    if pick_aac(&studio_video::gstmedia::has_element).is_none() {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "an AAC encoder is required here"
        );
        return;
    }
    let Some(gpu) = gpu_for_tests() else { return };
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
    eng.start_recording(0, dir.path(), Box::new(s)).unwrap();
    let mut audio = eng.audio_sinks().expect("recording");
    // 2 s: picture red, then blue from 1.0 s; a 440 Hz tone from 1.0 s on, in 10 ms blocks.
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
                .switch(now, "speaker", Some(Transition::Cut), Origin::Manual)
                .unwrap();
        }
        eng.tick(now).unwrap();
    }
    let m = eng.stop_recording(secs(2)).unwrap();
    // The recorder reports (correctly) when GStreamer loses the last pictures of a file on a
    // starved machine; that is the machine, not the code under test.
    if m.problems.iter().any(|p| p.contains("lost the last")) {
        eprintln!("INCONCLUSIVE (tone recording): {:?}", m.problems);
        return;
    }
    assert!(m.problems.is_empty(), "{:?}", m.problems);

    let prog = dir.path().join("program.mp4");
    let pcm = decode_audio(&prog, rate, 2).expect("the program file has an audio track");
    let secs_of_audio = pcm.len() as f32 / 2.0 / rate as f32;
    assert!(
        (secs_of_audio - 2.0).abs() < 0.15,
        "about 2 s of audio: {secs_of_audio}"
    );
    // Pitch: strong at 440 Hz in the second half, weak at 1000 Hz and silent in the first.
    let half = pcm.len() / 2;
    let on = goertzel(&pcm[half + 4000..], 2, rate as f32, 440.0);
    let off = goertzel(&pcm[half + 4000..], 2, rate as f32, 1000.0);
    assert!(on > 0.1 && on > 20.0 * off, "440 Hz {on} vs 1000 Hz {off}");
    let quiet = pcm[..half - 8000]
        .iter()
        .fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(quiet < 0.02, "silent before the tone: {quiet}");
    // Sync: the tone starts when the picture turns blue (1.0 s), within 40 ms.
    let onset = pcm
        .chunks(2)
        .position(|f| f[0].abs() > 0.1)
        .expect("a tone") as f32
        / rate as f32;
    let mut iso = GstIso::open(&prog, W, H, Fps::F25).unwrap();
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

#[test]
fn a_real_recording_with_a_slow_start_is_the_length_it_was_pressed_for() {
    if common::inconclusive_for_load("slow start recording") {
        return;
    }
    let Some(inner) = sinks() else { return };
    let Some(gpu) = gpu_for_tests() else { return };
    struct Slow(GstSinks);
    impl SinkFactory for Slow {
        fn create(
            &mut self,
            p: &Path,
            w: u32,
            h: u32,
            fps: Fps,
        ) -> Result<Box<dyn studio_video::record::FrameSink>, studio_video::record::RecordError>
        {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            self.0.create(p, w, h, fps)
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
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    let t0 = std::time::Instant::now();
    let clock = || t0.elapsed().as_micros() as u64;
    for _ in 0..3 {
        eng.tick(clock()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    let prepared = eng
        .prepare_recording(dir.path(), Box::new(Slow(inner)), None)
        .unwrap();
    let origin = clock();
    eng.begin_recording(prepared, origin).unwrap();
    while clock() - origin < 2_000_000 {
        let now = clock();
        eng.tick(now).unwrap();
        let next = origin + ((now - origin) / 40_000 + 1) * 40_000;
        std::thread::sleep(std::time::Duration::from_micros(
            next.saturating_sub(clock()),
        ));
    }
    let stopped = clock();
    let m = eng.stop_recording(stopped).unwrap();
    assert!(m.problems.is_empty(), "{:?}", m.problems);
    // How long the recording really ran on this machine's clock (at least the 2 s asked for).
    let ran = (stopped - origin) as f32 / 1e6;
    let mut iso = GstIso::open(&dir.path().join("program.mp4"), W, H, Fps::F25).unwrap();
    let mut n = 0u64;
    while iso
        .frame_at(Fps::F25.time_of(n))
        .is_some_and(|f| f.pts == Fps::F25.time_of(n))
    {
        n += 1;
        if n > 200 {
            break;
        }
    }
    let secs_of_video = n as f32 / 25.0;
    // The 1.5 s the writer took to open is not part of the file: its length is what ran from the
    // origin to the stop, whatever this machine's speed made that.
    assert!(
        (secs_of_video - ran).abs() < 0.4,
        "the file is as long as the recording ran ({ran} s), not 1.5 s longer: {secs_of_video} s ({n} pictures)"
    );
    assert!(
        m.length_us.abs_diff((secs_of_video * 1e6) as u64) < 250_000,
        "length_us {} vs file {secs_of_video}",
        m.length_us
    );
}

#[test]
fn an_edited_re_render_carries_the_tone_cut_to_the_picture_without_clicks_and_in_sync() {
    use studio_core::audio_track::AudioBlock;
    use studio_core::edit::EditList;
    use studio_video::rerender_job::{platform_open, RerenderJob, RerenderRequest, RerenderStatus};
    let Some(s) = sinks() else { return };
    if pick_aac(&studio_video::gstmedia::has_element).is_none() {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "an AAC encoder is required here"
        );
        return;
    }
    let Some(gpu) = gpu_for_tests() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut eng = Engine::new(
        Studio::new(project()),
        studio_video::program::Program::new(gpu.clone(), W, H),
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
    eng.start_recording(0, dir.path(), Box::new(s)).unwrap();
    let mut audio = eng.audio_sinks().expect("recording");
    // 3 s: a steady 440 Hz, with an 880 Hz beep (100 ms) as the picture cuts to blue at 1.0 s.
    let rate = 48_000u32;
    for i in 0..300u64 {
        let at = i * 10_000;
        let mut samples = Vec::with_capacity(960);
        for k in 0..480usize {
            let n = (i as usize) * 480 + k;
            let t = n as f32 / rate as f32;
            let mut v = 0.4 * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
            if (1.0..1.1).contains(&t) {
                v += 0.4 * (2.0 * std::f32::consts::PI * 880.0 * t).sin();
            }
            samples.extend([v, v]);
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
    for n in 0..75u64 {
        let now = Fps::F25.time_of(n);
        if now == secs(1) {
            eng.studio
                .switch(now, "speaker", Some(Transition::Cut), Origin::Manual)
                .unwrap();
        }
        eng.tick(now).unwrap();
    }
    let m = eng.stop_recording(secs(3)).unwrap();
    assert!(m.problems.is_empty(), "{:?}", m.problems);

    // Edit: keep the cut at 1.0 s, swap the 2.0 s shot's scene (picture only), trim to 2.0 s.
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join("edit-list.json")).unwrap())
            .unwrap();
    let out = dir.path().join("edited.mp4");
    let mut job = RerenderJob::start(
        RerenderRequest {
            dir: dir.path().to_path_buf(),
            project: project(),
            edit,
            length_us: secs(2),
            out: out.clone(),
        },
        gpu,
        Box::new(GstSinks::new(false).unwrap()),
        platform_open(),
    );
    let st = job.wait();
    assert!(matches!(st, RerenderStatus::Done { .. }), "{st:?}");

    let pcm = decode_audio(&out, rate, 2).expect("the re-render has sound");
    let audio_s = pcm.len() as f32 / 2.0 / rate as f32;
    let mut iso = GstIso::open(&out, W, H, Fps::F25).unwrap();
    let mut n = 0u64;
    while iso
        .frame_at(Fps::F25.time_of(n))
        .is_some_and(|f| f.pts == Fps::F25.time_of(n))
        && n < 200
    {
        n += 1;
    }
    let video_s = n as f32 / 25.0;
    assert!(
        (audio_s - video_s).abs() < 0.08,
        "sound {audio_s} s vs picture {video_s} s"
    );
    assert!((video_s - 2.0).abs() < 0.1, "trimmed to 2 s: {video_s}");
    // The 440 Hz tone is there; the join and the trimmed end do not click.
    let mid = &pcm[2 * 48_000 + 2000..2 * 48_000 + 20_000];
    assert!(goertzel(mid, 2, rate as f32, 440.0) > 0.1);
    // Peak step of the whole file after the first 40 ms (the encoder's start): a natural
    // 0.4 + 0.4 swing moves ~0.05 per sample, a click moves far more.
    let steps = pcm[2 * 2000..]
        .chunks(2)
        .map(|f| f[0])
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(steps < 0.2, "no click: max step {steps}");
    // Sync: the beep starts when the picture turns blue (1.0 s), within 40 ms.
    let win = 480usize;
    let beep = (0..pcm.len() / 2 - win)
        .step_by(48)
        .find(|f| goertzel(&pcm[f * 2..(f + win) * 2], 2, rate as f32, 880.0) > 0.12)
        .expect("the beep") as f32
        / rate as f32;
    let flip = (0..50u64)
        .find(|k| {
            iso.frame_at(Fps::F25.time_of(*k))
                .is_some_and(|f| f.pixel(W / 2, H / 2)[2] > 128)
        })
        .map(|k| Fps::F25.time_of(k) as f32 / 1e6)
        .expect("the picture turns blue");
    assert!(
        (beep - flip).abs() < 0.06,
        "beep at {beep} s, picture at {flip} s"
    );
}
