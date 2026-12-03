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

#[test]
fn a_recorded_session_is_edited_and_re_rendered_to_a_real_mp4_that_decodes_right() {
    let Some(gpu) = gpu_for_tests() else { return };
    let Some(sinks) = default_sinks(false) else {
        assert!(
            std::env::var("STUDIO_REQUIRE_GST").is_err(),
            "an H.264 encoder is required here"
        );
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // Record 4 s: red "wide", cut to blue "pastor" at 2 s.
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
                .switch(now, "pastor", None, Origin::Manual)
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
