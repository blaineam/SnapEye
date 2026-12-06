//! The whole editor path on real files, on every OS (Media Foundation on Windows, GStreamer on
//! macOS and Linux): record a short Studio session to disk, edit it (swap a scene, add a title),
//! re-render through `RerenderJob` into a real MP4, decode that MP4 and check pictures at known
//! times. Colours go through H.264, so the checks are on which colour dominates, not exact values.

use studio_core::edit::{EditList, Origin, TitleEvent};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, secs, Fps};
use studio_core::title::{TitleAnim, TitleTemplate};
use studio_video::engine::Engine;
use studio_video::rerender_job::{platform_open, RerenderJob, RerenderRequest, RerenderStatus};
use studio_video::sources::ColorSource;
use studio_video::{default_sinks, gpu_for_tests, open_iso};

const W: u32 = 320;
const H: u32 = 180;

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
    p.titles.push(TitleTemplate {
        id: "bar".into(),
        name: "bar".into(),
        html: r#"<div style="position:absolute;left:0;top:0;width:100%;height:30%;background:#00ff00"></div>"#.into(),
        fields: vec![],
        anim: TitleAnim::Fade,
        anim_us: 0,
    });
    p
}

/// A hang in a pipeline must fail the run within minutes, not hold it for hours: past `secs` the
/// process exits (which also stops any `gst-launch` child still recorded).
fn deadline(secs: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(secs));
        eprintln!("real_rerender: a test ran past {secs} s; exiting");
        std::process::exit(101);
    });
}

#[test]
fn a_recorded_session_is_edited_and_re_rendered_to_a_real_mp4_that_decodes_right() {
    deadline(300);
    let Some(gpu) = gpu_for_tests() else { return };
    let Some(sinks) = default_sinks(false) else {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "an H.264 encoder is required here"
        );
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // Record 4 s: red "wide", cut to blue "speaker" at 2 s.
    let mut eng = Engine::new(
        Studio::new(project()),
        studio_video::program::Program::new(gpu.clone(), W, H),
    );
    eng.add_source("cam1", Box::new(ColorSource::new(W, H, [255, 0, 0, 255])));
    eng.add_source("cam2", Box::new(ColorSource::new(W, H, [0, 0, 255, 255])));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.start_recording(0, dir.path(), sinks).unwrap();
    for n in 0..100u64 {
        let now = Fps::F25.time_of(n);
        if now == secs(2) {
            eng.studio
                .switch(now, "speaker", None, Origin::Manual)
                .unwrap();
        }
        eng.tick(now).unwrap();
    }
    let m = eng.stop_recording(secs(4)).unwrap();
    assert!(m.problems.is_empty(), "{:?}", m.problems);
    assert!(m.program.is_some() && m.sources.len() == 2);

    // Edit: the cut at 2 s goes to "wide" instead, and a green bar is up from 1 s to 2 s.
    let mut edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join("edit-list.json")).unwrap())
            .unwrap();
    let ev = edit
        .events
        .iter_mut()
        .find(|e| e.at == secs(2))
        .expect("the cut");
    ev.scene = "wide".into();
    ev.source = Some("cam1".into());
    for (at, shown) in [(secs(1), true), (secs(2), false)] {
        edit.record_title(TitleEvent {
            at,
            template: "bar".into(),
            values: Default::default(),
            shown,
        });
    }
    let out = dir.path().join("edited.mp4");
    let mut job = RerenderJob::start(
        RerenderRequest {
            dir: dir.path().to_path_buf(),
            project: project(),
            edit,
            length_us: secs(4),
            out: out.clone(),
        },
        gpu,
        default_sinks(false).unwrap(),
        platform_open(),
    );
    let st = job.wait();
    let RerenderStatus::Done { frames, .. } = st else {
        panic!("{st:?}");
    };
    assert!(frames >= 99, "{frames} pictures");
    assert!(std::fs::metadata(&out).unwrap().len() > 1000);

    // Decode the new file and look at known times.
    let mut iso = open_iso(&out, W, H, Fps::F25).expect("the result opens");
    let mut at = |t: u64| iso.frame_at(t).expect("a picture");
    let red = |p: [u8; 4]| p[0] > 180 && p[1] < 80 && p[2] < 80;
    let green = |p: [u8; 4]| p[1] > 180 && p[0] < 80 && p[2] < 80;
    let f = at(ms(500));
    assert!(
        red(f.pixel(W / 2, 4)) && red(f.pixel(W / 2, H - 6)),
        "red, no title: {:?}",
        f.pixel(W / 2, 4)
    );
    let f = at(ms(1500));
    assert!(
        green(f.pixel(W / 2, 4)),
        "the title bar is up: {:?}",
        f.pixel(W / 2, 4)
    );
    assert!(
        red(f.pixel(W / 2, H - 6)),
        "over red: {:?}",
        f.pixel(W / 2, H - 6)
    );
    let f = at(ms(3000));
    assert!(
        red(f.pixel(W / 2, 4)) && red(f.pixel(W / 2, H - 6)),
        "the swapped scene stays red, title gone: {:?}",
        f.pixel(W / 2, 4)
    );
}

fn project3() -> Project {
    let mut p = project();
    p.sources.push(Source {
        id: "cam3".into(),
        name: "cam3".into(),
        kind: SourceKind::Camera {
            device: "cam3".into(),
        },
    });
    p.scenes.push(Scene {
        id: "third".into(),
        name: "third".into(),
        layers: vec![Layer::full("cam3")],
    });
    p
}

/// The sound of a file, 48 kHz stereo: Media Foundation on Windows, GStreamer elsewhere.
fn decode_sound(path: &std::path::Path) -> Option<Vec<f32>> {
    #[cfg(windows)]
    {
        snapeye_platform::studio_win::read_audio_f32(path)
            .ok()?
            .map(|(_, _, s)| s)
    }
    #[cfg(not(windows))]
    {
        studio_video::gstmedia::decode_audio(path, 48_000, 2)
    }
}

#[test]
fn a_real_recording_with_a_deleted_middle_re_renders_to_the_kept_length_with_picture_and_sound_lined_up(
) {
    use studio_core::audio_track::AudioBlock;
    use studio_core::editor::EditSession;
    use studio_video::record::AudioFormat;
    deadline(300);
    let Some(gpu) = gpu_for_tests() else { return };
    let Some(sinks) = default_sinks(false) else {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "an H.264 encoder is required here"
        );
        return;
    };
    let fmt = AudioFormat {
        rate: 48_000,
        channels: 2,
    };
    let began = std::time::Instant::now();
    let lap = |what: &str| eprintln!("[real_rerender delete] {what}: {:?}", began.elapsed());
    let dir = tempfile::tempdir().unwrap();
    let mut eng = Engine::new(
        Studio::new(project3()),
        studio_video::program::Program::new(gpu.clone(), W, H),
    );
    eng.add_source("cam1", Box::new(ColorSource::new(W, H, [255, 0, 0, 255])));
    eng.add_source("cam2", Box::new(ColorSource::new(W, H, [0, 0, 255, 255])));
    eng.add_source("cam3", Box::new(ColorSource::new(W, H, [0, 255, 0, 255])));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.start_recording_with_audio(0, dir.path(), sinks, Some(fmt))
        .unwrap();
    let mut audio = eng.audio_sinks().expect("recording");
    // Four seconds: 440 Hz throughout, an 880 Hz beep at 3.2 s (inside what will be kept).
    for i in 0..400u64 {
        let mut samples = Vec::with_capacity(960);
        for k in 0..480usize {
            let t = (i as usize * 480 + k) as f32 / 48_000.0;
            let mut v = 0.4 * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
            if (3.2..3.3).contains(&t) {
                v += 0.4 * (2.0 * std::f32::consts::PI * 880.0 * t).sin();
            }
            samples.extend([v, v]);
        }
        audio
            .program
            .write(&AudioBlock {
                at_us: i * 10_000,
                rate: 48_000,
                channels: 2,
                samples,
            })
            .unwrap();
    }
    for n in 0..100u64 {
        let now = Fps::F25.time_of(n);
        let scene = match now {
            1_000_000 => Some("speaker"),
            2_000_000 => Some("third"),
            3_000_000 => Some("wide"),
            _ => None,
        };
        if let Some(s) = scene {
            eng.studio
                .switch(
                    now,
                    s,
                    Some(studio_core::transition::Transition::Cut),
                    Origin::Manual,
                )
                .unwrap();
        }
        eng.tick(now).unwrap();
    }
    lap("ticks recorded");
    let m = eng.stop_recording(secs(4)).unwrap();
    lap("recording stopped");
    assert!(m.problems.is_empty(), "{:?}", m.problems);
    if decode_sound(&dir.path().join("program.mp4")).is_none() {
        eprintln!("SKIPPED: the recording has no decodable sound on this machine");
        return;
    }
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join("edit-list.json")).unwrap())
            .unwrap();

    // Delete program 1.0-2.0 s (the blue shot): 3 s remain: red, green, red.
    let mut session = EditSession::new(edit, secs(4), &project3());
    session.delete_range(secs(1), secs(2)).unwrap();
    let out = dir.path().join("deleted.mp4");
    let mut job = RerenderJob::start(
        RerenderRequest {
            dir: dir.path().to_path_buf(),
            project: project3(),
            edit: session.list().clone(),
            length_us: session.end(),
            out: out.clone(),
        },
        gpu,
        default_sinks(false).unwrap(),
        platform_open(),
    );
    let st = job.wait();
    lap("re-render finished");
    let RerenderStatus::Done { .. } = st else {
        panic!("{st:?}");
    };

    // Pictures: about 3 s, and the colours of the kept shots at program times.
    let mut iso = open_iso(&out, W, H, Fps::F25).expect("the result opens");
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
        (video_s - 3.0).abs() < 0.12,
        "three seconds of picture: {video_s}"
    );
    let red = |p: [u8; 4]| p[0] > 180 && p[1] < 80 && p[2] < 80;
    let green = |p: [u8; 4]| p[1] > 180 && p[0] < 80 && p[2] < 80;
    let blue = |p: [u8; 4]| p[2] > 180 && p[0] < 80 && p[1] < 80;
    let mut px = |t: u64| iso.frame_at(t).expect("a picture").pixel(W / 2, H / 2);
    assert!(red(px(ms(500))), "before the cut: red");
    assert!(
        green(px(ms(1500))),
        "after it: the green shot recorded at 2.5 s, not the blue one"
    );
    assert!(!blue(px(ms(1500))));
    assert!(red(px(ms(2500))), "then red again");

    lap("pictures checked");
    // Sound: the kept length, with the beep recorded at 3.2 s now at 2.2 s.
    let pcm = decode_sound(&out).expect("the result has sound");
    lap("result sound decoded");
    let audio_s = pcm.len() as f32 / 2.0 / 48_000.0;
    assert!(
        (audio_s - 3.0).abs() < 0.12,
        "three seconds of sound: {audio_s}"
    );
    assert!(
        (audio_s - video_s).abs() < 0.08,
        "sound {audio_s} s against picture {video_s} s"
    );
    let win = 480usize;
    let beep = (0..pcm.len() / 2 - win)
        .step_by(48)
        .find(|f| {
            let seg = &pcm[f * 2..(f + win) * 2];
            let c = 2.0 * (2.0 * std::f32::consts::PI * 880.0 / 48_000.0).cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for fr in seg.chunks(2) {
                let s = fr[0] + c * s1 - s2;
                s2 = s1;
                s1 = s;
            }
            (s1 * s1 + s2 * s2 - c * s1 * s2).sqrt() / win as f32 > 0.12
        })
        .expect("the beep") as f32
        / 48_000.0;
    assert!(
        (beep - 2.2).abs() < 0.06,
        "the beep at {beep} s, wanted 2.2 s"
    );
    // The join is at 1.0 s of the result: nothing in the 40 ms around it jumps the way a click
    // does (the steady 440 Hz moves about 0.03 per sample; the encoder adds a little noise).
    let join = 48_000usize;
    let steps = pcm[2 * (join - 960)..2 * (join + 960)]
        .chunks(2)
        .map(|f| f[0])
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(steps < 0.15, "no click across the join: {steps}");
}
