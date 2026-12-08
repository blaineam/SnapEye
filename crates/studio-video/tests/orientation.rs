//! A source's own turn, mirror and crop (Project::orientations) on the GPU: a four-colour test
//! picture is turned by 90, 180, 270 and an arbitrary angle, with crop and mirror, and every pixel
//! is checked: the right corner has the right colour, nothing is stretched, and no edge shows the
//! background where the picture could have covered.

use std::collections::HashMap;
use std::sync::Arc;

use studio_core::scene::{Crop, Layer, Orientation, Rect, Scene};
use studio_video::{gpu_for_tests, Compositor, Frame, Gpu, GpuImage, SceneFx};

const W: u32 = 160;
const H: u32 = 90;
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const MAGENTA: [u8; 4] = [255, 0, 255, 255];
const BACK: [u8; 4] = [30, 30, 30, 255];

/// Red top left, green top right, blue bottom left, magenta bottom right.
fn quadrants(w: u32, h: u32) -> Frame {
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(&match (x < w / 2, y < h / 2) {
                (true, true) => RED,
                (false, true) => GREEN,
                (true, false) => BLUE,
                (false, false) => MAGENTA,
            });
        }
    }
    Frame::new(w, h, rgba, 0)
}

struct Rig {
    c: Compositor,
    imgs: HashMap<String, GpuImage>,
}

fn rig() -> Option<Rig> {
    let gpu: Arc<Gpu> = gpu_for_tests()?;
    Some(Rig {
        c: Compositor::new(gpu, W, H),
        imgs: HashMap::new(),
    })
}

impl Rig {
    fn render(&mut self, src: &Frame, rect: Rect, o: Orientation, whole: bool) -> Frame {
        let img = self.c.upload(src);
        self.imgs.insert("cam".into(), img);
        self.imgs
            .insert("back".into(), self.c.upload(&Frame::solid(W, H, BACK, 0)));
        let mut l = Layer::full("cam");
        l.transform.rect = rect;
        let scene = Scene {
            id: "s".into(),
            name: "S".into(),
            layers: vec![Layer::full("back"), l],
        };
        let mut fx = SceneFx::default();
        fx.fixes.insert("cam".into(), o);
        if whole {
            fx.whole.insert("cam".into());
        }
        let t = self.c.target();
        let missing = self
            .c
            .render_scene(&scene, &|id| self.imgs.get(id), &fx, &t);
        assert!(missing.is_empty());
        self.c.read(&t, 0)
    }
}

fn turn(deg: f32) -> Orientation {
    Orientation {
        turn_deg: deg,
        ..Default::default()
    }
}

#[track_caller]
fn px(f: &Frame, x: u32, y: u32, want: [u8; 4]) {
    let got = f.pixel(x, y);
    assert!(
        got.iter().zip(&want).all(|(a, b)| a.abs_diff(*b) <= 3),
        "pixel {x},{y}: got {got:?}, want {want:?}"
    );
}

/// Four points, one inside each quarter of the tile.
#[track_caller]
fn quarters(f: &Frame, tl: [u8; 4], tr: [u8; 4], bl: [u8; 4], br: [u8; 4]) {
    px(f, 40, 20, tl);
    px(f, 120, 20, tr);
    px(f, 40, 70, bl);
    px(f, 120, 70, br);
}

#[track_caller]
fn covered(f: &Frame) {
    for y in 0..H {
        for x in 0..W {
            assert_ne!(f.pixel(x, y), BACK, "background shows at {x},{y}");
        }
    }
}

const FULL: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 1.0,
    h: 1.0,
};

#[test]
fn no_turn_is_the_picture_as_it_is() {
    let Some(mut r) = rig() else { return };
    let f = r.render(&quadrants(W, H), FULL, turn(0.0), false);
    quarters(&f, RED, GREEN, BLUE, MAGENTA);
}

#[test]
fn a_quarter_turn_stands_the_picture_on_its_side_and_covers_the_tile() {
    let Some(mut r) = rig() else { return };
    let f = r.render(&quadrants(W, H), FULL, turn(90.0), false);
    // Clockwise: the left half of the picture goes to the top.
    quarters(&f, BLUE, RED, MAGENTA, GREEN);
    covered(&f);
}

#[test]
fn a_half_turn_and_three_quarters() {
    let Some(mut r) = rig() else { return };
    let f = r.render(&quadrants(W, H), FULL, turn(180.0), false);
    quarters(&f, MAGENTA, BLUE, GREEN, RED);
    covered(&f);
    let f = r.render(&quadrants(W, H), FULL, turn(270.0), false);
    quarters(&f, GREEN, MAGENTA, RED, BLUE);
    covered(&f);
}

#[test]
fn a_negative_or_large_angle_is_the_same_turn() {
    let Some(mut r) = rig() else { return };
    let a = r.render(&quadrants(W, H), FULL, turn(-90.0), false);
    let b = r.render(&quadrants(W, H), FULL, turn(270.0), false);
    assert!(a.max_diff(&b) <= 2);
}

#[test]
fn an_arbitrary_angle_follows_the_maths_and_leaves_no_edge() {
    let Some(mut r) = rig() else { return };
    for deg in [17.0_f32, 30.0, 45.0, 123.0, 200.0, 333.0] {
        let f = r.render(&quadrants(W, H), FULL, turn(deg), false);
        covered(&f);
        // Where the tile's pixel comes from in the picture: undo the turn about the centre, then
        // undo the even scale that makes the turned picture cover the tile.
        let (s, c) = deg.to_radians().sin_cos();
        let (dw, dh) = (W as f32, H as f32);
        let scale = ((dw * c.abs() + dh * s.abs()) / dw).max((dw * s.abs() + dh * c.abs()) / dh);
        let mut checked = 0;
        for y in (3..H).step_by(7) {
            for x in (3..W).step_by(7) {
                let (px_, py_) = (x as f32 + 0.5 - dw / 2.0, y as f32 + 0.5 - dh / 2.0);
                let (qx, qy) = (
                    (c * px_ + s * py_) / scale + dw / 2.0,
                    (-s * px_ + c * py_) / scale + dh / 2.0,
                );
                // Skip points near a boundary between colours.
                if (qx - dw / 2.0).abs() < 4.0 || (qy - dh / 2.0).abs() < 4.0 {
                    continue;
                }
                let want = match (qx < dw / 2.0, qy < dh / 2.0) {
                    (true, true) => RED,
                    (false, true) => GREEN,
                    (true, false) => BLUE,
                    (false, false) => MAGENTA,
                };
                px(&f, x, y, want);
                checked += 1;
            }
        }
        assert!(checked > 60, "{deg}: only {checked} points checked");
    }
}

#[test]
fn crop_on_a_turned_picture_trims_the_picture_before_it_is_turned() {
    let Some(mut r) = rig() else { return };
    // The right half of the picture: green over magenta.
    let right = Orientation {
        crop: Crop {
            left: 0.5,
            ..Default::default()
        },
        ..Default::default()
    };
    let f = r.render(&quadrants(W, H), FULL, right, false);
    px(&f, 80, 20, GREEN);
    px(&f, 80, 70, MAGENTA);
    covered(&f);
    // The same crop turned a quarter: the top of the cropped picture goes to the right.
    let o = Orientation {
        turn_deg: 90.0,
        ..right
    };
    let f = r.render(&quadrants(W, H), FULL, o, false);
    px(&f, 40, 20, MAGENTA);
    px(&f, 40, 70, MAGENTA);
    px(&f, 120, 20, GREEN);
    px(&f, 120, 70, GREEN);
    covered(&f);
}

#[test]
fn mirror_flips_the_picture_as_shown() {
    let Some(mut r) = rig() else { return };
    let o = Orientation {
        mirror: true,
        ..turn(90.0)
    };
    let f = r.render(&quadrants(W, H), FULL, o, false);
    quarters(&f, RED, BLUE, GREEN, MAGENTA);
    let f = r.render(
        &quadrants(W, H),
        FULL,
        Orientation {
            mirror: true,
            ..Default::default()
        },
        false,
    );
    quarters(&f, GREEN, RED, MAGENTA, BLUE);
}

#[test]
fn a_turned_picture_keeps_its_shape_in_a_tile_of_another_shape() {
    let Some(mut r) = rig() else { return };
    // A 4:3 picture in the right half of the canvas (80 x 90 px): the tile is filled, the rest of
    // the canvas is untouched.
    let tile = Rect {
        x: 0.5,
        y: 0.0,
        w: 0.5,
        h: 1.0,
    };
    for deg in [0.0, 90.0, 180.0, 270.0, 37.0] {
        let f = r.render(&quadrants(120, 90), tile, turn(deg), false);
        px(&f, 20, 45, BACK);
        for y in 2..H - 2 {
            for x in (W / 2 + 2)..W - 2 {
                assert_ne!(f.pixel(x, y), BACK, "{deg}: background shows at {x},{y}");
            }
        }
    }
    // A quarter turn of the 4:3 picture: its left half is the top, scaled evenly (no stretch):
    // the tile is 80 x 90, the turned picture 90 x 120 covers it at 0.89 and loses the sides.
    let f = r.render(&quadrants(120, 90), tile, turn(90.0), false);
    px(&f, 100, 20, BLUE);
    px(&f, 140, 20, RED);
    px(&f, 100, 70, MAGENTA);
    px(&f, 140, 70, GREEN);
}

#[test]
fn a_source_shown_whole_is_turned_and_kept_in_full() {
    let Some(mut r) = rig() else { return };
    let f = r.render(&quadrants(W, H), FULL, turn(90.0), true);
    // The turned picture is 90 x 160 shrunk to fit 160 x 90: 50 px wide in the middle.
    px(&f, 10, 45, BACK);
    px(&f, 150, 45, BACK);
    px(&f, 68, 20, BLUE);
    px(&f, 92, 20, RED);
    px(&f, 68, 70, MAGENTA);
    px(&f, 92, 70, GREEN);
}

#[test]
fn the_engine_applies_the_projects_orientation_on_air_and_in_previews() {
    use studio_core::edit::Origin;
    use studio_core::project::Project;
    use studio_core::scene::{Source, SourceKind};
    use studio_core::studio::Studio;
    use studio_video::engine::Engine;
    use studio_video::program::Program;
    use studio_video::sources::ScriptedSource;

    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    p.sources.push(Source {
        id: "cam".into(),
        name: "Cam".into(),
        kind: SourceKind::Camera { device: "0".into() },
    });
    p.scenes.push(Scene {
        id: "s".into(),
        name: "S".into(),
        layers: vec![Layer::full("cam")],
    });
    p.orientations.insert("cam".into(), turn(90.0));
    let mut e = Engine::new(Studio::new(p), Program::new(gpu, W, H));
    e.add_source("cam", Box::new(ScriptedSource::new(vec![quadrants(W, H)])));
    e.studio.switch(0, "s", None, Origin::Manual).unwrap();
    let live = e.tick(40_000).unwrap().live;
    quarters(&live, BLUE, RED, MAGENTA, GREEN);
}
