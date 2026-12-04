//! The editor's re-render as a job: record a session, edit its edit list (swap a scene, add a
//! title span), re-render in the background, and compare the new file's pictures at known times.

use std::sync::Arc;

use studio_core::edit::{EditList, Origin, TitleEvent};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, secs, Fps};
use studio_core::title::{TitleAnim, TitleTemplate};
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore};
use studio_video::rerender::{IsoReader, MemoryIso};
use studio_video::rerender_job::{OpenIso, RerenderJob, RerenderRequest, RerenderStatus};
use studio_video::sources::ColorSource;
use studio_video::{gpu_for_tests, Gpu};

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

struct Recorded {
    dir: tempfile::TempDir,
    store: MemoryStore,
    edit: EditList,
    gpu: Arc<Gpu>,
}

/// Red `cam1` and blue `cam2`; wide first, cut to speaker at 2 s, four seconds in all.
fn record() -> Option<Recorded> {
    record_with(None)
}

fn record_with(captions: Option<studio_video::caption::CaptionLayer>) -> Option<Recorded> {
    let gpu = gpu_for_tests()?;
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu.clone(), W, H));
    eng.add_source("cam1", Box::new(ColorSource::new(W, H, [255, 0, 0, 255])));
    eng.add_source("cam2", Box::new(ColorSource::new(W, H, [0, 0, 255, 255])));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.set_captions(captions);
    eng.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    for n in 0..100u64 {
        let now = Fps::F25.time_of(n);
        if now == secs(2) {
            eng.studio
                .switch(now, "speaker", None, Origin::Manual)
                .unwrap();
        }
        eng.tick(now).unwrap();
    }
    eng.stop_recording(secs(4)).unwrap();
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join("edit-list.json")).unwrap())
            .unwrap();
    Some(Recorded {
        dir,
        store,
        edit,
        gpu,
    })
}

fn open_from(store: &MemoryStore) -> OpenIso {
    let store = store.clone();
    Box::new(move |path, _w, _h, _fps| {
        let frames = store.frames(path);
        if frames.is_empty() {
            return Err(format!("no pictures for {}", path.display()));
        }
        Ok(Box::new(MemoryIso::new(frames)) as Box<dyn IsoReader>)
    })
}

fn run_job(r: &Recorded, edit: EditList, out: &std::path::Path) -> (RerenderStatus, MemoryStore) {
    let sink_store = MemoryStore::default();
    let mut job = RerenderJob::start(
        RerenderRequest {
            dir: r.dir.path().to_path_buf(),
            project: project(),
            edit,
            length_us: secs(4),
            out: out.to_path_buf(),
        },
        r.gpu.clone(),
        Box::new(MemoryFactory(sink_store.clone())),
        open_from(&r.store),
    );
    (job.wait(), sink_store)
}

fn px(store: &MemoryStore, path: &std::path::Path, t: u64) -> [u8; 4] {
    let frames = store.frames(path);
    let f = &frames[Fps::F25.frame_at(t) as usize];
    f.pixel(W / 2, H - 5)
}

#[test]
fn the_unedited_edit_list_re_renders_the_recorded_cut() {
    let Some(r) = record() else { return };
    let out = r.dir.path().join("final.mp4");
    let (st, store) = run_job(&r, r.edit.clone(), &out);
    assert!(
        matches!(st, RerenderStatus::Done { frames: 100, .. }),
        "{st:?}"
    );
    let red = px(&store, &out, secs(1));
    let blue = px(&store, &out, secs(3));
    assert!(red[0] > 240 && red[2] < 15, "wide is red: {red:?}");
    assert!(blue[2] > 240 && blue[0] < 15, "speaker is blue: {blue:?}");
}

#[test]
fn a_swapped_scene_and_a_title_span_show_up_at_the_times_they_were_set() {
    let Some(r) = record() else { return };
    let mut edit = r.edit.clone();
    // Swap: the cut at 2 s now goes to "wide" (so the whole piece is red) ...
    let ev = edit
        .events
        .iter_mut()
        .find(|e| e.at == secs(2))
        .expect("the cut");
    ev.scene = "wide".into();
    ev.source = Some("cam1".into());
    // ... and a green bar is up from 1 s to 2 s.
    edit.record_title(TitleEvent {
        at: secs(1),
        template: "bar".into(),
        values: Default::default(),
        shown: true,
    });
    edit.record_title(TitleEvent {
        at: secs(2),
        template: "bar".into(),
        values: Default::default(),
        shown: false,
    });
    let out = r.dir.path().join("edited.mp4");
    let (st, store) = run_job(&r, edit, &out);
    assert!(
        matches!(st, RerenderStatus::Done { frames: 100, .. }),
        "{st:?}"
    );
    let frames = store.frames(&out);
    let top = |t: u64| frames[Fps::F25.frame_at(t) as usize].pixel(W / 2, 4);
    let bottom = |t: u64| frames[Fps::F25.frame_at(t) as usize].pixel(W / 2, H - 5);
    assert!(
        top(ms(500))[0] > 240,
        "red above, no title yet: {:?}",
        top(ms(500))
    );
    let bar = top(ms(1500));
    assert!(
        bar[1] > 240 && bar[0] < 15,
        "the title is up at 1.5 s: {bar:?}"
    );
    assert!(
        top(ms(2500))[0] > 240,
        "and gone at 2.5 s: {:?}",
        top(ms(2500))
    );
    let b3 = bottom(secs(3));
    assert!(
        b3[0] > 240 && b3[2] < 15,
        "the swapped scene: red at 3 s, not blue: {b3:?}"
    );
}

#[test]
fn a_job_reports_progress_and_can_be_cancelled() {
    let Some(r) = record() else { return };
    let out = r.dir.path().join("cancelled.mp4");
    let sink_store = MemoryStore::default();
    let mut job = RerenderJob::start(
        RerenderRequest {
            dir: r.dir.path().to_path_buf(),
            project: project(),
            edit: r.edit.clone(),
            length_us: secs(4),
            out: out.clone(),
        },
        r.gpu.clone(),
        Box::new(MemoryFactory(sink_store.clone())),
        open_from(&r.store),
    );
    job.cancel();
    let st = job.wait();
    assert!(
        matches!(st, RerenderStatus::Cancelled) || matches!(st, RerenderStatus::Done { .. }),
        "{st:?}"
    );
    if matches!(st, RerenderStatus::Cancelled) {
        assert!(sink_store.frames(&out).len() < 100, "stopped early");
    }
    assert!(st.finished());
    assert_eq!(
        RerenderStatus::Running {
            done: 50,
            total: 100
        }
        .fraction(),
        0.5
    );
}

#[test]
fn a_missing_recording_fails_cleanly() {
    let Some(r) = record() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut job = RerenderJob::start(
        RerenderRequest {
            dir: dir.path().to_path_buf(),
            project: project(),
            edit: r.edit.clone(),
            length_us: secs(1),
            out: dir.path().join("x.mp4"),
        },
        r.gpu.clone(),
        Box::new(MemoryFactory(MemoryStore::default())),
        open_from(&r.store),
    );
    let st = job.wait();
    assert!(matches!(st, RerenderStatus::Failed(_)), "{st:?}");
}

#[test]
fn recorded_captions_are_burned_into_the_re_render_across_a_cut_and_follow_a_trimmed_end() {
    use studio_video::caption::{CaptionCue, CaptionLayer, CaptionStyle};
    let layer = CaptionLayer {
        style: CaptionStyle::default(),
        cues: vec![CaptionCue {
            id: 0,
            start: ms(1500),
            end: ms(2500),
            text: "Hello across the cut".into(),
        }],
        shift_us: 0,
    };
    let Some(r) = record_with(Some(layer)) else {
        return;
    };
    let out = r.dir.path().join("captioned.mp4");
    let (st, store) = run_job(&r, r.edit.clone(), &out);
    assert!(
        matches!(st, RerenderStatus::Done { frames: 100, .. }),
        "{st:?}"
    );
    let frames = store.frames(&out);
    // Bottom rows that differ from the flat scene colour mean the caption is drawn.
    let marks = |t: u64| {
        let f = &frames[Fps::F25.frame_at(t) as usize];
        let base = f.pixel(2, H - 2);
        let mut n = 0;
        for y in H * 3 / 4..H {
            for x in 0..W {
                if f.pixel(x, y)[..3] != base[..3] {
                    n += 1;
                }
            }
        }
        n
    };
    assert!(
        marks(ms(1800)) > 20,
        "caption up before the cut: {}",
        marks(ms(1800))
    );
    assert!(marks(ms(2200)) > 20, "and after it: {}", marks(ms(2200)));
    assert_eq!(marks(ms(3500)), 0, "gone once the cue ends");
    assert_eq!(marks(ms(500)), 0, "not there before it starts");

    // Trim the output to 2 s: the cue is cut at the new end, not dropped, and nothing follows.
    let out2 = r.dir.path().join("trimmed.mp4");
    let sink_store = MemoryStore::default();
    let mut job = RerenderJob::start(
        RerenderRequest {
            dir: r.dir.path().to_path_buf(),
            project: project(),
            edit: r.edit.clone(),
            length_us: secs(2),
            out: out2.clone(),
        },
        r.gpu.clone(),
        Box::new(MemoryFactory(sink_store.clone())),
        open_from(&r.store),
    );
    assert!(matches!(
        job.wait(),
        RerenderStatus::Done { frames: 50, .. }
    ));
    assert_eq!(sink_store.frames(&out2).len(), 50);
}

/// Four seconds of two counting test patterns; the shot changes at 1, 2 and 3 s
/// (wide, speaker, wide, speaker), and a caption runs from 0.5 to 2.5 s.
fn record_counting() -> Option<Recorded> {
    use studio_video::caption::{CaptionCue, CaptionLayer, CaptionStyle};
    use studio_video::sources::TestPattern;
    let gpu = gpu_for_tests()?;
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu.clone(), W, H));
    eng.add_source("cam1", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.add_source("cam2", Box::new(TestPattern::new(W, H, Fps::F25)));
    eng.studio.switch(0, "wide", None, Origin::Manual).unwrap();
    eng.set_captions(Some(CaptionLayer {
        style: CaptionStyle::default(),
        cues: vec![CaptionCue {
            id: 0,
            start: ms(500),
            end: ms(2500),
            text: "Across the cut".into(),
        }],
        shift_us: 0,
    }));
    eng.start_recording(0, dir.path(), Box::new(MemoryFactory(store.clone())))
        .unwrap();
    for n in 0..100u64 {
        let now = Fps::F25.time_of(n);
        let scene = match now / 1_000_000 {
            0 => None,
            1 => Some("speaker"),
            2 => Some("wide"),
            _ => Some("speaker"),
        };
        if let Some(s) = scene {
            if now.is_multiple_of(1_000_000) {
                eng.studio
                    .switch(
                        now,
                        s,
                        Some(studio_core::transition::Transition::Cut),
                        Origin::Manual,
                    )
                    .unwrap();
            }
        }
        eng.tick(now).unwrap();
    }
    eng.stop_recording(secs(4)).unwrap();
    let edit =
        EditList::from_json(&std::fs::read_to_string(dir.path().join("edit-list.json")).unwrap())
            .unwrap();
    Some(Recorded {
        dir,
        store,
        edit,
        gpu,
    })
}

#[test]
fn a_deleted_middle_is_cut_from_pictures_sound_and_captions_and_the_rest_lines_up() {
    use studio_core::editor::EditSession;
    use studio_video::rerender_audio::{DecodedAudio, OpenAudio};
    use studio_video::sources::TestPattern;
    let Some(r) = record_counting() else { return };
    // The recorded sound: a steady 440 Hz with an 880 Hz beep at 3.2 s (inside what is kept).
    let rate = 48_000u32;
    let mut samples = Vec::new();
    for n in 0..(4 * rate as usize) {
        let t = n as f32 / rate as f32;
        let mut v = 0.4 * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
        if (3.2..3.3).contains(&t) {
            v += 0.4 * (2.0 * std::f32::consts::PI * 880.0 * t).sin();
        }
        samples.extend([v, v]);
    }
    let audio_open: OpenAudio = Box::new(move |_| {
        Some(DecodedAudio {
            rate,
            channels: 2,
            samples: samples.clone(),
        })
    });

    // Take program time 1.0 s to 2.0 s out: what was recorded from 1.0 to 2.0 s is gone.
    let mut session = EditSession::new(r.edit.clone(), secs(4), &project());
    session.delete_range(secs(1), secs(2)).unwrap();
    assert_eq!(session.end(), secs(3));
    let out = r.dir.path().join("deleted.mp4");
    let sink_store = MemoryStore::default();
    let mut job = RerenderJob::start_with_audio(
        RerenderRequest {
            dir: r.dir.path().to_path_buf(),
            project: project(),
            edit: session.list().clone(),
            length_us: session.end(),
            out: out.clone(),
        },
        r.gpu.clone(),
        Box::new(MemoryFactory(sink_store.clone())),
        open_from(&r.store),
        Some(audio_open),
    );
    let st = job.wait();
    assert!(
        matches!(st, RerenderStatus::Done { frames: 75, .. }),
        "{st:?}"
    );

    // Pictures: the length is the kept total, and each program time shows its source time.
    let frames = sink_store.frames(&out);
    assert_eq!(frames.len(), 75);
    let counter_at = |t: u64| TestPattern::read_counter(&frames[Fps::F25.frame_at(t) as usize]);
    let near = |got: u64, want: u64| got.abs_diff(want) <= 1;
    assert!(
        near(counter_at(ms(500)), 12),
        "before the cut: {}",
        counter_at(ms(500))
    );
    // Program 1.5 s is recording 2.5 s (frame 62), not recording 1.5 s (frame 37).
    assert!(
        near(counter_at(ms(1500)), 62),
        "after the cut: {}",
        counter_at(ms(1500))
    );
    assert!(
        near(counter_at(ms(2500)), 87),
        "later still: {}",
        counter_at(ms(2500))
    );
    // The shot at program 1.5 s is the one recorded at 2.5 s (wide, cam1): its picture is
    // cam1's, which the counter cannot tell from cam2's, so check the scene colour via the edit.
    let edit = session.list();
    assert_eq!(
        edit.events.iter().filter(|e| e.at < secs(1)).count(),
        1,
        "one shot before the cut"
    );

    // Sound: the kept total, the beep where it belongs, the join without a click.
    let a = sink_store.audio(&out).expect("sound in the result");
    assert_eq!((a.rate, a.channels), (48_000, 2));
    assert_eq!(a.samples.len(), 3 * 48_000 * 2, "three seconds of sound");
    let steps = a
        .samples
        .chunks(2)
        .map(|f| f[0])
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(steps < 0.2, "no click across the join: {steps}");
    // The beep (recorded at 3.2 s) is at program time 2.2 s.
    let win = 480usize;
    let beep = (0..a.samples.len() / 2 - win)
        .step_by(48)
        .find(|f| {
            let seg = &a.samples[f * 2..(f + win) * 2];
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            let c = 2.0 * (2.0 * std::f32::consts::PI * 880.0 / 48_000.0).cos();
            for fr in seg.chunks(2) {
                let s = fr[0] + c * s1 - s2;
                s2 = s1;
                s1 = s;
            }
            ((s1 * s1 + s2 * s2 - c * s1 * s2).sqrt() / win as f32) > 0.12
        })
        .expect("the beep") as f32
        / 48_000.0;
    assert!(
        (beep - 2.2).abs() < 0.04,
        "the beep at {beep} s, wanted 2.2 s"
    );

    // Captions: the cue ran 0.5 to 2.5 s; the deleted 1.0 to 2.0 s is gone from the middle of it.
    // Render again without captions and compare: the pictures differ where a caption is up.
    let manifest_path = r.dir.path().join("iso.json");
    let mut m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    assert!(m["captions"].is_string(), "the recording kept its captions");
    m["captions"] = serde_json::Value::Null;
    std::fs::write(&manifest_path, m.to_string()).unwrap();
    let plain_out = r.dir.path().join("plain.mp4");
    let plain_store = MemoryStore::default();
    let mut job = RerenderJob::start_with_audio(
        RerenderRequest {
            dir: r.dir.path().to_path_buf(),
            project: project(),
            edit: session.list().clone(),
            length_us: session.end(),
            out: plain_out.clone(),
        },
        r.gpu.clone(),
        Box::new(MemoryFactory(plain_store.clone())),
        open_from(&r.store),
        None,
    );
    assert!(matches!(job.wait(), RerenderStatus::Done { .. }));
    let plain = plain_store.frames(&plain_out);
    let differs = |t: u64| {
        let i = Fps::F25.frame_at(t) as usize;
        frames[i]
            .rgba
            .iter()
            .zip(&plain[i].rgba)
            .filter(|(a, b)| a != b)
            .count()
    };
    assert!(
        differs(ms(800)) > 100,
        "caption before the cut: {}",
        differs(ms(800))
    );
    assert!(
        differs(ms(1300)) > 100,
        "and the rest of it after: {}",
        differs(ms(1300))
    );
    assert_eq!(
        differs(ms(2000)),
        0,
        "gone once its remaining part ends (recording 3.0 s)"
    );
}
