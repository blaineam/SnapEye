//! A title that belongs to a stage is drawn on that stage's program picture and on no other; one
//! shown on every stage is drawn on all of them. Rendered and compared pixel for pixel, with the
//! overlay painter on a blank frame (what the engine does for every output) and through the
//! engine's own output path.

use studio_core::bug::{Anchor, OutputKind};
use studio_core::edit::Origin;
use studio_core::overlay::Overlay;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::secs;
use studio_video::engine::Engine;
use studio_video::overlay::OverlayPainter;
use studio_video::program::Program;
use studio_video::sources::ScriptedSource;
use studio_video::{gpu_for_tests, Frame};

const W: u32 = 640;
const H: u32 = 360;
const GREY: [u8; 3] = [60, 60, 60];

fn blank() -> Frame {
    Frame::new(
        W,
        H,
        [GREY[0], GREY[1], GREY[2], 255].repeat((W * H) as usize),
        0,
    )
}

fn banner(id: &str, text: &str, anchor: Anchor, scene: Option<&str>) -> Overlay {
    let mut o = Overlay::from_preset("banner-top", id, id).unwrap();
    o.fields.insert("text".into(), text.into());
    o.anchor = anchor;
    o.anim_in = studio_core::overlay::Anim::new(studio_core::overlay::AnimKind::None, 0);
    o.size_pct = 30.0;
    o.scene = scene.map(String::from);
    o
}

fn project() -> Project {
    let mut p = Project::new("stages");
    p.canvas.width = W;
    p.canvas.height = H;
    for s in ["a", "b"] {
        p.sources.push(Source {
            id: format!("cam-{s}"),
            name: s.into(),
            kind: SourceKind::Camera { device: s.into() },
        });
        p.scenes.push(Scene {
            id: s.into(),
            name: s.into(),
            layers: vec![Layer::full(&format!("cam-{s}"))],
        });
    }
    p.overlays.push(banner(
        "a-title",
        "Stage A title",
        Anchor::TopLeft,
        Some("a"),
    ));
    p.overlays.push(banner(
        "b-title",
        "Stage B title",
        Anchor::TopRight,
        Some("b"),
    ));
    p.overlays
        .push(banner("every", "Everywhere", Anchor::BottomLeft, None));
    p
}

/// Pixels that are not the backdrop, inside a window of the picture.
fn marks(f: &Frame, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * f.width + x) * 4) as usize;
            if f.rgba[i..i + 3] != GREY {
                n += 1;
            }
        }
    }
    n
}

/// Where A's (top left), B's (top right) and the global title (bottom half) sit.
fn windows(f: &Frame) -> (usize, usize, usize) {
    (
        marks(f, 0, 0, W / 2, H / 2),
        marks(f, W / 2, 0, W, H / 2),
        marks(f, 0, H / 2, W, H),
    )
}

fn live() -> Studio {
    let mut s = Studio::new(project());
    for id in ["a-title", "b-title", "every"] {
        s.overlay_show(0, id).unwrap();
    }
    s
}

#[test]
fn the_program_picture_of_a_stage_carries_its_titles_and_the_global_ones_only() {
    let mut s = live();
    s.switch(0, "a", None, Origin::Manual).unwrap();
    let mut painter = OverlayPainter::new();
    let mut f = blank();
    painter.paint(&mut f, &s.overlay_layers(secs(1), OutputKind::Stream));
    let (a, b, g) = windows(&f);
    assert!(a > 500, "A's title is drawn on A: {a}");
    assert_eq!(b, 0, "B's title is not drawn on A");
    assert!(g > 500, "the global title is drawn on A: {g}");

    s.switch(secs(2), "b", None, Origin::Manual).unwrap();
    let mut f = blank();
    painter.paint(&mut f, &s.overlay_layers(secs(3), OutputKind::Stream));
    let (a, b, g) = windows(&f);
    assert_eq!(a, 0, "A's title is not drawn on B");
    assert!(b > 500, "B's title is drawn on B: {b}");
    assert!(g > 500, "the global title is drawn on B: {g}");
    // The same global title, the same pixels, on both stages.
    let mut on_a = blank();
    s.switch(secs(4), "a", None, Origin::Manual).unwrap();
    painter.paint(&mut on_a, &s.overlay_layers(secs(5), OutputKind::Stream));
    assert_eq!(marks(&on_a, 0, H / 2, W, H), marks(&f, 0, H / 2, W, H));
}

#[test]
fn the_engines_own_outputs_follow_the_same_rule() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut eng = Engine::new(Studio::new(project()), Program::new(gpu, W, H));
    for s in ["a", "b"] {
        eng.add_source(
            &format!("cam-{s}"),
            Box::new(ScriptedSource::new(vec![blank()])),
        );
    }
    for id in ["a-title", "b-title", "every"] {
        eng.studio.overlay_show(0, id).unwrap();
    }
    eng.studio.switch(0, "a", None, Origin::Manual).unwrap();
    for out in [
        OutputKind::Stream,
        OutputKind::Recording,
        OutputKind::Preview,
    ] {
        let f = eng.frame_for(out, &blank(), secs(1)).expect("dressed");
        let (a, b, g) = windows(&f);
        assert!(a > 500 && g > 500 && b == 0, "{out:?}: {a} {b} {g}");
    }
    eng.studio
        .switch(secs(2), "b", None, Origin::Manual)
        .unwrap();
    for out in [
        OutputKind::Stream,
        OutputKind::Recording,
        OutputKind::Preview,
    ] {
        let f = eng.frame_for(out, &blank(), secs(3)).expect("dressed");
        let (a, b, g) = windows(&f);
        assert!(b > 500 && g > 500 && a == 0, "{out:?}: {a} {b} {g}");
    }
}

#[test]
fn a_recording_is_re_rendered_with_each_stages_titles() {
    let mut s = live();
    s.switch(0, "a", None, Origin::Manual).unwrap();
    s.start_recording(0).unwrap();
    s.switch(secs(10), "b", None, Origin::Manual).unwrap();
    let (edit, _) = s.stop_recording(secs(20)).unwrap();
    let mut painter = OverlayPainter::new();
    for (t, want_a, want_b) in [(secs(5), true, false), (secs(15), false, true)] {
        let mut f = blank();
        painter.paint(
            &mut f,
            &edit.overlay_draws_at(t, studio_core::bug::SafeArea::Off),
        );
        let (a, b, g) = windows(&f);
        assert_eq!(a > 500, want_a, "A at {t}: {a}");
        assert_eq!(b > 500, want_b, "B at {t}: {b}");
        assert!(g > 500, "global at {t}");
    }
}
