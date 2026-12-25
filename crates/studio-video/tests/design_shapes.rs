//! Shape layers drawn (box, rounded box, circle, oval, line), and that every entrance and exit
//! animation draws something different part way from fully in.

use studio_core::bug::{Anchor, OutputKind};
use studio_core::design::*;
use studio_core::overlay::Overlay;
use studio_core::project::Project;
use studio_core::studio::Studio;
use studio_video::overlay::OverlayPainter;
use studio_video::Frame;

const W: u32 = 1280;
const H: u32 = 720;
const BASE: [u8; 3] = [90, 90, 90];

fn canvas() -> Frame {
    Frame::new(
        W,
        H,
        [BASE[0], BASE[1], BASE[2], 255].repeat((W * H) as usize),
        0,
    )
}

fn shape(id: &str, kind: ShapeKind, r: (f32, f32, f32, f32), color: &str) -> Layer {
    Layer {
        id: id.into(),
        rect: LayerRect {
            x: r.0,
            y: r.1,
            w: r.2,
            h: r.3,
        },
        opacity: 1.0,
        step: 0,
        kind: LayerKind::Shape(ShapeLayer {
            shape: kind,
            fill: Fill::Solid {
                color: color.into(),
            },
            radius: 0.0,
            border: None,
        }),
    }
}

/// A title 100% as wide as the canvas at its top left, so box fractions are canvas fractions.
fn studio(design: Design) -> Studio {
    let mut o = Overlay::from_design_preset("lower-third-bar", "d", "d").unwrap();
    o.design = Some(design);
    o.anchor = Anchor::TopLeft;
    o.margin_pct = 0.0;
    o.size_pct = 100.0;
    let mut p = Project::new("t");
    p.overlays.push(o);
    Studio::new(p)
}

fn held(design: Design) -> Frame {
    let tin = design.total(Dir::In);
    let mut s = studio(design);
    s.overlay_show(0, "d").unwrap();
    let mut f = canvas();
    OverlayPainter::new().paint(
        &mut f,
        &s.overlay_layers(tin + 1_000_000, OutputKind::Stream),
    );
    f
}

fn px(f: &Frame, x: f32, y: f32) -> [u8; 3] {
    let (x, y) = ((x * W as f32) as usize, (y * H as f32) as usize);
    let i = (y * W as usize + x) * 4;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

fn drawn(f: &Frame, x: f32, y: f32) -> bool {
    px(f, x, y) != BASE
}

fn design(layers: Vec<Layer>) -> Design {
    Design {
        fields: vec![],
        layers,
        // The box is as tall as the canvas (16:9 canvas: 9/16 of its width) so fractions of the box are fractions of the canvas.
        aspect: 9.0 / 16.0,
        anim_in: DesignAnim::new(AnimKind::Cut, 0),
        anim_out: DesignAnim::new(AnimKind::Cut, 0),
    }
}

#[test]
fn a_circle_is_round_in_a_box_that_is_not_square_and_an_oval_fills_it() {
    let f = held(design(vec![
        shape("c", ShapeKind::Circle, (0.1, 0.1, 0.6, 0.3), "#38bdf8"),
        shape("o", ShapeKind::Ellipse, (0.1, 0.6, 0.6, 0.3), "#14b8a6"),
    ]));
    // The circle: the box is 0.6 of the width by 0.3 of the height (768 by 216 px), so the circle is
    // 216 px across in the middle of it, at x 0.4 of the canvas.
    assert!(drawn(&f, 0.4, 0.25), "the circle's middle");
    assert!(drawn(&f, 0.4 + 0.08, 0.25), "inside its right edge");
    assert!(
        !drawn(&f, 0.4 + 0.2, 0.25),
        "the box is wider than the circle"
    );
    assert!(!drawn(&f, 0.4 - 0.2, 0.25), "and on the left too");
    // Its corner (a square circle's bounding corner) is empty: it is round.
    assert!(
        !drawn(&f, 0.4 - 0.083, 0.1 + 0.003),
        "the circle has no corners"
    );
    // The oval fills its box's width and is empty at the box corners.
    assert!(drawn(&f, 0.1 + 0.05, 0.75), "the oval's left end");
    assert!(drawn(&f, 0.7 - 0.05, 0.75), "the oval's right end");
    assert!(
        !drawn(&f, 0.1 + 0.003, 0.6 + 0.003),
        "the oval has no corners"
    );
}

#[test]
fn a_line_has_round_ends_and_a_box_has_corners() {
    let f = held(design(vec![
        shape("l", ShapeKind::Line, (0.1, 0.2, 0.6, 0.06), "#14b8a6"),
        shape("b", ShapeKind::Rect, (0.1, 0.5, 0.6, 0.2), "#8b5cf6"),
    ]));
    assert!(drawn(&f, 0.4, 0.23), "the line");
    assert!(drawn(&f, 0.11, 0.23), "near its end, on the line");
    assert!(
        !drawn(&f, 0.1 + 0.001, 0.2 + 0.002),
        "the end is round: no corner pixel"
    );
    assert!(drawn(&f, 0.1 + 0.003, 0.5 + 0.003), "a box has its corners");
}

#[test]
fn every_animation_draws_its_own_picture_part_way_in_and_out() {
    let layers = || {
        vec![
            shape("b", ShapeKind::Rect, (0.2, 0.3, 0.5, 0.3), "#8b5cf6"),
            shape("c", ShapeKind::Circle, (0.75, 0.3, 0.2, 0.3), "#38bdf8"),
        ]
    };
    let draw = |d: &Design, hide: bool, at: u64| {
        let mut s = studio(d.clone());
        s.overlay_show(0, "d").unwrap();
        let tin = d.total(Dir::In);
        let mut painter = OverlayPainter::new();
        let mut f = canvas();
        if hide {
            s.overlay_hide(tin + 2_000_000, Some("d")).unwrap();
            painter.paint(
                &mut f,
                &s.overlay_layers(tin + 2_000_000 + at, OutputKind::Stream),
            );
        } else {
            painter.paint(&mut f, &s.overlay_layers(at, OutputKind::Stream));
        }
        f
    };
    let mut seen: Vec<(String, Vec<u8>)> = Vec::new();
    for (k, name) in ANIM_KINDS {
        if k == AnimKind::Cut {
            continue;
        }
        let mut d = design(layers());
        d.anim_in = DesignAnim::new(k, 600).with(Easing::Linear, 0);
        d.anim_out = DesignAnim::new(k, 600).with(Easing::Linear, 0);
        let full = draw(&d, false, 700_000);
        let part_in = draw(&d, false, 250_000);
        let part_out = draw(&d, true, 250_000);
        assert_ne!(
            part_in.rgba, full.rgba,
            "{name}: part way in differs from fully in"
        );
        assert_ne!(
            part_out.rgba, full.rgba,
            "{name}: part way out differs from fully in"
        );
        assert!(drawn(&full, 0.3, 0.4), "{name}: ends fully drawn");
        // No two animations look the same part way in.
        if let Some((other, _)) = seen.iter().find(|(_, p)| p == &part_in.rgba) {
            panic!("{name} looks like {other} part way in");
        }
        seen.push((name.to_string(), part_in.rgba.to_vec()));
    }
}
