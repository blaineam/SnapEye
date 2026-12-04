//! The program renderer: live Studio versus re-render from the edit list, titles, sources.

use std::collections::BTreeMap;

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{ms, secs, Fps};
use studio_core::transition::{Direction, Transition};
use studio_video::program::{Plan, Program};
use studio_video::sources::{
    encode_png, ColorSource, ImageSource, ScriptedSource, ShowClock, TestPattern, VideoSource,
};
use studio_video::{gpu_for_tests, Frame, SceneFx};

const W: u32 = 160;
const H: u32 = 90;

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    for id in ["cam1", "cam2", "slides"] {
        p.sources.push(Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
    }
    for (scene, src) in [("wide", "cam1"), ("speaker", "cam2")] {
        p.scenes.push(Scene {
            id: scene.into(),
            name: scene.into(),
            layers: vec![Layer::full(src)],
        });
    }
    p
}

fn program() -> Option<Program> {
    Some(Program::new(gpu_for_tests()?, W, H))
}

fn feed(prog: &mut Program, t: u64) {
    prog.set_source_frame("cam1", &Frame::solid(W, H, [200, 30, 30, 255], t));
    prog.set_source_frame("cam2", &Frame::solid(W, H, [30, 30, 200, 255], t));
}

#[test]
fn the_test_pattern_counter_survives_the_compositor() {
    let Some(mut prog) = program() else { return };
    let mut tp = TestPattern::new(W, H, Fps::F25);
    let mut p = project();
    p.sources.push(Source {
        id: "tp".into(),
        name: "tp".into(),
        kind: SourceKind::Color { rgba: [0; 4] },
    });
    p.scenes.push(Scene {
        id: "tpscene".into(),
        name: "tp".into(),
        layers: vec![Layer::full("tp")],
    });
    for t in [0u64, ms(40), ms(480), secs(10)] {
        let f = tp.poll(t).expect("a new frame");
        prog.set_source_frame("tp", &f);
        let plan = Plan {
            outgoing: None,
            incoming: Some("tpscene".into()),
            transition: None,
            titles: vec![],
        };
        let out = prog.render(&p, &plan, &SceneFx::default(), None, t);
        assert_eq!(
            TestPattern::read_counter(&out),
            Fps::F25.frame_at(t),
            "at {t}"
        );
    }
}

#[test]
fn a_source_is_polled_once_per_frame() {
    let mut tp = TestPattern::new(W, H, Fps::F25);
    assert!(tp.poll(0).is_some());
    assert!(tp.poll(ms(10)).is_none());
    assert!(tp.poll(ms(41)).is_some());
}

#[test]
fn live_and_re_render_come_out_identical() {
    let Some(mut prog) = program() else { return };
    let proj = project();
    let mut studio = Studio::new(proj.clone());
    studio.switch(0, "wide", None, Origin::Manual).unwrap();
    studio.start_recording(0).unwrap();
    let fade = Transition::Fade {
        duration_us: secs(1),
    };
    let slide = Transition::Slide {
        duration_us: ms(800),
        direction: Direction::Left,
    };
    // The show runs forward in time: switches happen when the clock reaches them.
    let switches = [(secs(2), "speaker", fade), (secs(5), "wide", slide)];
    let looks = [
        0,
        ms(500),
        secs(2),
        ms(2300),
        ms(2999),
        secs(3),
        secs(4),
        ms(5200),
        ms(5400),
        secs(6),
    ];
    let mut next = 0;
    let mut live: Vec<(u64, Frame)> = Vec::new();
    for t in looks {
        while next < switches.len() && switches[next].0 <= t {
            let (at, scene, tr) = &switches[next];
            studio
                .switch(*at, scene, Some(tr.clone()), Origin::Manual)
                .unwrap();
            next += 1;
        }
        feed(&mut prog, t);
        let plan = Plan::from_studio(&mut studio, t);
        live.push((t, prog.render(&proj, &plan, &SceneFx::default(), None, t)));
    }
    let (list, _len) = studio.stop_recording(secs(7)).unwrap();
    // Re-render from the edit list alone, as the editor would.
    let mut mid_transition = 0;
    for (t, frame) in &live {
        feed(&mut prog, *t);
        let plan = Plan::from_edit_list(&list, *t);
        if plan.transition.is_some() {
            mid_transition += 1;
        }
        let again = prog.render(&proj, &plan, &SceneFx::default(), None, *t);
        assert_eq!(&again, frame, "re-render differs at {t} µs");
    }
    assert!(mid_transition >= 4, "the test must cross transitions");
}

#[test]
fn a_lower_third_animates_in_and_out() {
    let Some(mut prog) = program() else { return };
    let proj = project();
    let mut studio = Studio::new(proj.clone());
    studio.switch(0, "wide", None, Origin::Manual).unwrap();
    feed(&mut prog, 0);
    let mut v = BTreeMap::new();
    v.insert("name".to_string(), "Guest Sam".to_string());
    v.insert("role".to_string(), "Teaching".to_string());
    let bare = {
        let plan = Plan::from_studio(&mut studio, 0);
        prog.render(&proj, &plan, &SceneFx::default(), None, 0)
    };
    studio.show_title(secs(1), "lower-third", v).unwrap();
    let shown = {
        let plan = Plan::from_studio(&mut studio, secs(2));
        assert_eq!(plan.titles.len(), 1);
        prog.render(&proj, &plan, &SceneFx::default(), None, secs(2))
    };
    // The title bar darkens part of the lower area and leaves the top alone.
    assert_eq!(shown.pixel(80, 5), bare.pixel(80, 5));
    assert_ne!(shown.pixel(12, H - 22), bare.pixel(12, H - 22));
    let mid = {
        let plan = Plan::from_studio(&mut studio, secs(1) + ms(100));
        prog.render(&proj, &plan, &SceneFx::default(), None, 0)
    };
    assert_ne!(mid, shown, "mid-animation differs from fully in");
    studio.hide_titles(secs(3));
    let gone = {
        let plan = Plan::from_studio(&mut studio, secs(4));
        assert!(plan.titles.is_empty());
        prog.render(&proj, &plan, &SceneFx::default(), None, 0)
    };
    assert_eq!(gone, bare);
}

#[test]
fn title_text_is_drawn_as_text() {
    use studio_video::titleraster::{text_lines, SimpleTitleRaster, TitleRasterizer};
    assert_eq!(
        text_lines(r#"<div class="lt"><b>A &amp; B</b><span>Host</span></div>"#),
        vec!["A & B".to_string(), "Host".to_string()]
    );
    let t = SimpleTitleRaster.rasterize(r#"<div class="lt"><b>Hello</b></div>"#, 1920, 1080);
    // White glyph pixels exist on the dark bar.
    assert!(t
        .frame
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[0] == 255 && p[3] == 255));
    assert!(t.rect.y > 0.5, "a lower third sits low");
}

#[test]
fn png_images_become_sources_and_round_trip() {
    let f = Frame::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128], 0);
    let png = encode_png(&f);
    let mut src = ImageSource::from_png(&png, "x.png").unwrap();
    assert_eq!(src.size(), Some((2, 1)));
    let got = src.poll(ms(5)).unwrap();
    assert_eq!(got.rgba, f.rgba);
    assert!(src.poll(ms(10)).is_none(), "a still is sent once");
    assert!(ImageSource::from_png(b"not a png", "bad").is_err());
}

#[test]
fn scripted_sources_release_frames_on_the_clock() {
    let frames = (0..5)
        .map(|i| Frame::solid(2, 2, [i as u8, 0, 0, 255], i * 1000))
        .collect();
    let mut s = ScriptedSource::new(frames);
    assert!(s.poll(0).is_some());
    assert!(s.poll(500).is_none());
    assert_eq!(s.poll(2500).unwrap().pts, 2000, "the newest due frame wins");
    let c = ShowClock::manual();
    c.set(42);
    assert_eq!(c.now(), 42);
    assert_eq!(ShowClock::from_device(1_500, 1_000, 10_000), 10_500);
    assert_eq!(ShowClock::from_device(900, 1_000, 10_000), 9_900);
    let mut col = ColorSource::new(2, 2, [1, 2, 3, 255]);
    assert_eq!(col.poll(7).unwrap().pixel(0, 0), [1, 2, 3, 255]);
}

#[test]
fn accented_and_greek_letters_have_their_own_glyphs() {
    use studio_video::titleraster::glyph;
    let q = glyph('?');
    for ch in ['é', 'ñ', 'ü', 'ç', 'Ω', 'あ'] {
        assert_ne!(glyph(ch), q, "{ch} falls back to ?");
    }
    assert_ne!(glyph('é'), glyph('e'));
    assert_eq!(
        glyph('\u{1F600}'),
        q,
        "unknown characters show a question mark"
    );
}
