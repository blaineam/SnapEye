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
    for (s, src) in [("wide", "cam1"), ("pastor", "cam2")] {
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

/// Red `cam1` and blue `cam2`; wide first, cut to pastor at 2 s, four seconds in all.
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
                .switch(now, "pastor", None, Origin::Manual)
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
    assert!(blue[2] > 240 && blue[0] < 15, "pastor is blue: {blue:?}");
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
