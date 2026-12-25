//! The compositor on a software adapter (or whatever GPU the machine has): flat-colour pictures
//! make every expected pixel computable from studio-core's own transition and key maths, so these
//! tests compare the GPU with the model, not with a screenshot of itself.

use std::collections::HashMap;
use std::sync::Arc;

use studio_core::luma::LumaKey;
use studio_core::scene::{Layer, Rect, Scene, Transform};
use studio_core::time::ms;
use studio_core::transition::{wipe_coverage, Direction, Transition};
use studio_video::{gpu_for_tests, ChromaKey, Compositor, Frame, Gpu, GpuImage, SceneFx};

const W: u32 = 160;
const H: u32 = 90;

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
    fn add(&mut self, id: &str, f: &Frame) {
        let img = self.c.upload(f);
        self.imgs.insert(id.into(), img);
    }
    fn solid(&mut self, id: &str, px: [u8; 4]) {
        self.add(id, &Frame::solid(W, H, px, 0));
    }
    fn scene(&self, scene: &Scene, fx: &SceneFx) -> Frame {
        let t = self.c.target();
        let missing = self.c.render_scene(scene, &|id| self.imgs.get(id), fx, &t);
        assert!(missing.is_empty(), "missing {missing:?}");
        self.c.read(&t, 0)
    }
    fn render(&self, scene: &Scene) -> Frame {
        self.scene(scene, &SceneFx::default())
    }
}

fn scene(layers: Vec<Layer>) -> Scene {
    Scene {
        id: "s".into(),
        name: "S".into(),
        layers,
    }
}

fn near(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= tol)
}

#[track_caller]
fn expect_px(f: &Frame, x: u32, y: u32, want: [u8; 4], tol: u8) {
    let got = f.pixel(x, y);
    assert!(
        near(got, want, tol),
        "pixel {x},{y}: got {got:?}, want {want:?}"
    );
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const WHITE: [u8; 4] = [255; 4];
const BLACK: [u8; 4] = [0, 0, 0, 255];

#[test]
fn a_full_layer_is_copied_exactly() {
    let Some(mut r) = rig() else { return };
    // A gradient so any shift, flip or resample shows.
    let mut rgba = Vec::new();
    for y in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(&[
                (x * 255 / (W - 1)) as u8,
                (y * 255 / (H - 1)) as u8,
                77,
                255,
            ]);
        }
    }
    let f = Frame::new(W, H, rgba, 0);
    r.add("cam", &f);
    let out = r.render(&scene(vec![Layer::full("cam")]));
    assert!(out.max_diff(&f) <= 1, "diff {}", out.max_diff(&f));
}

#[test]
fn rendering_is_deterministic() {
    let Some(mut r) = rig() else { return };
    r.solid("a", RED);
    let mut l = Layer::full("a");
    l.transform.rotation_deg = 17.0;
    l.transform.rect = Rect {
        x: 0.2,
        y: 0.1,
        w: 0.5,
        h: 0.5,
    };
    let s = scene(vec![l]);
    assert_eq!(r.render(&s), r.render(&s));
}

#[test]
fn layers_stack_bottom_first_and_hidden_ones_are_skipped() {
    let Some(mut r) = rig() else { return };
    r.solid("a", RED);
    r.solid("b", BLUE);
    let mut top = Layer::full("b");
    top.transform.rect = Rect {
        x: 0.5,
        y: 0.0,
        w: 0.5,
        h: 1.0,
    };
    let out = r.render(&scene(vec![Layer::full("a"), top.clone()]));
    expect_px(&out, 10, 45, RED, 1);
    expect_px(&out, 150, 45, BLUE, 1);
    top.visible = false;
    let out = r.render(&scene(vec![Layer::full("a"), top]));
    expect_px(&out, 150, 45, RED, 1);
}

#[test]
fn picture_in_picture_sits_in_its_corner() {
    let Some(mut r) = rig() else { return };
    r.solid("main", RED);
    r.solid("pip", BLUE);
    let mut pip = Layer::full("pip");
    pip.transform.rect = Rect::pip(
        studio_core::scene::Corner::BottomRight,
        0.25,
        16.0 / 9.0,
        0.05,
    );
    let out = r.render(&scene(vec![Layer::full("main"), pip]));
    expect_px(&out, 140, 75, BLUE, 1);
    expect_px(&out, 20, 20, RED, 1);
    expect_px(&out, 100, 75, RED, 1);
}

#[test]
fn crop_takes_the_named_fraction_from_each_side() {
    let Some(mut r) = rig() else { return };
    // Left half red, right half blue; crop 50% from the left leaves only blue, full-frame.
    let mut rgba = Vec::new();
    for _y in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(if x < W / 2 { &RED } else { &BLUE });
        }
    }
    r.add("two", &Frame::new(W, H, rgba, 0));
    let mut l = Layer::full("two");
    l.transform.crop.left = 0.5;
    let out = r.render(&scene(vec![l]));
    expect_px(&out, 5, 45, BLUE, 1);
    expect_px(&out, 150, 45, BLUE, 1);
}

#[test]
fn mirror_flips_left_and_right() {
    let Some(mut r) = rig() else { return };
    let mut rgba = Vec::new();
    for _y in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(if x < W / 2 { &RED } else { &BLUE });
        }
    }
    r.add("two", &Frame::new(W, H, rgba, 0));
    let mut l = Layer::full("two");
    l.transform = Transform {
        mirror: true,
        ..l.transform
    };
    let out = r.render(&scene(vec![l]));
    expect_px(&out, 5, 45, BLUE, 1);
    expect_px(&out, 150, 45, RED, 1);
}

#[test]
fn rotation_turns_a_square_clockwise() {
    let Some(mut r) = rig() else { return };
    // A 40x40 pixel box at the canvas centre, left half red and right half blue, turned 90
    // degrees clockwise: the red half ends up on top.
    let mut rgba = Vec::new();
    for _y in 0..40 {
        for x in 0..40 {
            rgba.extend_from_slice(if x < 20 { &RED } else { &BLUE });
        }
    }
    r.add("sq", &Frame::new(40, 40, rgba, 0));
    r.solid("bg", WHITE);
    let mut l = Layer::full("sq");
    l.transform.rect = Rect {
        x: (W as f32 / 2.0 - 20.0) / W as f32,
        y: (H as f32 / 2.0 - 20.0) / H as f32,
        w: 40.0 / W as f32,
        h: 40.0 / H as f32,
    };
    l.transform.rotation_deg = 90.0;
    let out = r.render(&scene(vec![Layer::full("bg"), l]));
    expect_px(&out, 80, 35, RED, 2);
    expect_px(&out, 80, 55, BLUE, 2);
    expect_px(&out, 40, 45, WHITE, 1);
}

#[test]
fn opacity_blends_with_what_is_below() {
    let Some(mut r) = rig() else { return };
    r.solid("a", RED);
    r.solid("b", BLUE);
    let mut l = Layer::full("b");
    l.opacity = 0.5;
    let out = r.render(&scene(vec![Layer::full("a"), l]));
    expect_px(&out, 80, 45, [128, 0, 128, 255], 2);
}

#[test]
fn a_missing_source_is_reported_and_skipped() {
    let Some(mut r) = rig() else { return };
    r.solid("a", RED);
    let t = r.c.target();
    let missing = r.c.render_scene(
        &scene(vec![Layer::full("a"), Layer::full("ghost")]),
        &|id| r.imgs.get(id),
        &SceneFx::default(),
        &t,
    );
    assert_eq!(missing, vec!["ghost".to_string()]);
    expect_px(&r.c.read(&t, 0), 80, 45, RED, 1);
}

// ---- keys -------------------------------------------------------------------------------------

/// Slides: white text bar on black, over a blue camera.
fn slides() -> Frame {
    let mut rgba = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let bar = (30..60).contains(&y) && (20..140).contains(&x);
            rgba.extend_from_slice(if bar { &WHITE } else { &BLACK });
        }
    }
    Frame::new(W, H, rgba, 0)
}

#[test]
fn luma_key_makes_black_transparent_and_keeps_white() {
    let Some(mut r) = rig() else { return };
    r.solid("cam", BLUE);
    r.add("slides", &slides());
    let mut l = Layer::full("slides");
    l.luma_key = Some(LumaKey::default());
    let out = r.render(&scene(vec![Layer::full("cam"), l]));
    expect_px(&out, 80, 45, WHITE, 1); // text stays
    expect_px(&out, 5, 5, BLUE, 1); // black shows the camera
    expect_px(&out, 80, 80, BLUE, 1);
}

#[test]
fn luma_key_soft_edge_matches_the_model() {
    let Some(mut r) = rig() else { return };
    r.solid("cam", BLACK);
    let key = LumaKey {
        threshold: 0.2,
        softness: 0.4,
        invert: false,
    };
    for grey in [30u8, 70, 110, 150, 200] {
        r.solid("g", [grey, grey, grey, 255]);
        let mut l = Layer::full("g");
        l.luma_key = Some(key);
        let out = r.render(&scene(vec![Layer::full("cam"), l]));
        let a = key.alpha(grey as f32 / 255.0);
        let want = (grey as f32 * a).round() as u8;
        expect_px(&out, 10, 10, [want, want, want, 255], 2);
    }
}

#[test]
fn luma_key_invert_removes_white() {
    let Some(mut r) = rig() else { return };
    r.solid("cam", BLUE);
    r.add("slides", &slides());
    let mut l = Layer::full("slides");
    l.luma_key = Some(LumaKey {
        invert: true,
        ..LumaKey::default()
    });
    let out = r.render(&scene(vec![Layer::full("cam"), l]));
    expect_px(&out, 80, 45, BLUE, 1);
    expect_px(&out, 5, 5, BLACK, 1);
}

#[test]
fn chroma_key_removes_the_screen_colour_only() {
    let Some(mut r) = rig() else { return };
    r.solid("bg", RED);
    // A person (skin tone) in front of a green screen.
    let skin = [224, 172, 140, 255];
    let mut rgba = Vec::new();
    for _y in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(if x < W / 2 { &GREEN } else { &skin });
        }
    }
    r.add("fg", &Frame::new(W, H, rgba, 0));
    let mut fx = SceneFx::default();
    fx.chroma.insert(1, ChromaKey::GREEN);
    let out = r.scene(&scene(vec![Layer::full("bg"), Layer::full("fg")]), &fx);
    expect_px(&out, 10, 45, RED, 2);
    expect_px(&out, 150, 45, skin, 2);
}

// ---- transitions ------------------------------------------------------------------------------

fn transition_rig() -> Option<(Rig, GpuImage, GpuImage)> {
    let mut r = rig()?;
    r.solid("a", RED);
    r.solid("b", BLUE);
    let a = r.c.target();
    let b = r.c.target();
    r.c.render_scene(
        &scene(vec![Layer::full("a")]),
        &|id| r.imgs.get(id),
        &SceneFx::default(),
        &a,
    );
    r.c.render_scene(
        &scene(vec![Layer::full("b")]),
        &|id| r.imgs.get(id),
        &SceneFx::default(),
        &b,
    );
    Some((r, a, b))
}

fn at(
    r: &Rig,
    a: &GpuImage,
    b: &GpuImage,
    t: &Transition,
    elapsed: u64,
    st: Option<&GpuImage>,
) -> Frame {
    let tf = t.frame(elapsed);
    let out = r.c.target();
    r.c.render_transition(a, b, &tf, st, &out);
    r.c.read(&out, elapsed)
}

#[test]
fn fade_mixes_linearly_and_ends_on_the_incoming_scene() {
    let Some((r, a, b)) = transition_rig() else {
        return;
    };
    let t = Transition::Fade {
        duration_us: ms(1000),
    };
    expect_px(&at(&r, &a, &b, &t, 0, None), 80, 45, RED, 1);
    expect_px(
        &at(&r, &a, &b, &t, ms(250), None),
        80,
        45,
        [191, 0, 64, 255],
        2,
    );
    expect_px(
        &at(&r, &a, &b, &t, ms(500), None),
        80,
        45,
        [128, 0, 128, 255],
        2,
    );
    expect_px(&at(&r, &a, &b, &t, ms(1000), None), 80, 45, BLUE, 1);
}

#[test]
fn dip_goes_through_its_colour() {
    let Some((r, a, b)) = transition_rig() else {
        return;
    };
    let t = Transition::Dip {
        duration_us: ms(1000),
        color: [255, 255, 255],
    };
    expect_px(
        &at(&r, &a, &b, &t, ms(250), None),
        80,
        45,
        [255, 128, 128, 255],
        2,
    );
    expect_px(&at(&r, &a, &b, &t, ms(500), None), 80, 45, WHITE, 1);
    expect_px(
        &at(&r, &a, &b, &t, ms(750), None),
        80,
        45,
        [128, 128, 255, 255],
        2,
    );
    expect_px(&at(&r, &a, &b, &t, ms(1000), None), 80, 45, BLUE, 1);
}

#[test]
fn slide_pushes_the_old_picture_out_edge_to_edge() {
    let Some((r, a, b)) = transition_rig() else {
        return;
    };
    for dir in [
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ] {
        let t = Transition::Slide {
            duration_us: ms(1000),
            direction: dir,
        };
        let tf = t.frame(ms(500));
        let f = at(&r, &a, &b, &t, ms(500), None);
        // At the midpoint (smoothstep 0.5) the seam is in the middle; far from it each side is
        // one picture, and which side is which follows the direction.
        let (first, second) = match dir {
            Direction::Left => ((20, 45), (140, 45)),
            Direction::Right => ((140, 45), (20, 45)),
            Direction::Up => ((80, 10), (80, 80)),
            Direction::Down => ((80, 80), (80, 10)),
        };
        expect_px(&f, first.0, first.1, RED, 1);
        expect_px(&f, second.0, second.1, BLUE, 1);
        assert!(
            (tf.incoming.dx - tf.outgoing.dx).abs() + (tf.incoming.dy - tf.outgoing.dy).abs()
                > 0.99
        );
    }
}

#[test]
fn wipe_follows_the_models_coverage() {
    let Some((r, a, b)) = transition_rig() else {
        return;
    };
    for dir in [
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ] {
        let t = Transition::Wipe {
            duration_us: ms(1000),
            direction: dir,
            softness: 0.3,
        };
        for e in [ms(200), ms(500), ms(800)] {
            let tf = t.frame(e);
            let edge = tf.wipe.unwrap();
            let f = at(&r, &a, &b, &t, e, None);
            for (x, y) in [(10u32, 10u32), (80, 45), (150, 80), (40, 70), (120, 20)] {
                let cov = wipe_coverage(
                    &edge,
                    (x as f32 + 0.5) / W as f32,
                    (y as f32 + 0.5) / H as f32,
                );
                let want = [
                    (255.0 * (1.0 - cov)).round() as u8,
                    0,
                    (255.0 * cov).round() as u8,
                    255,
                ];
                expect_px(&f, x, y, want, 3);
            }
        }
    }
}

#[test]
fn stinger_covers_the_switch_with_its_own_alpha() {
    let Some((r, a, b)) = transition_rig() else {
        return;
    };
    // The stinger frame: left half opaque green, right half transparent.
    let mut rgba = Vec::new();
    for _y in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(if x < W / 2 { &GREEN } else { &[0, 0, 0, 0] });
        }
    }
    let st = r.c.upload(&Frame::new(W, H, rgba, 0));
    let t = Transition::Stinger {
        duration_us: ms(1000),
        cut_point_us: ms(400),
    };
    let before = at(&r, &a, &b, &t, ms(100), Some(&st));
    expect_px(&before, 10, 45, GREEN, 1);
    expect_px(&before, 150, 45, RED, 1);
    let after = at(&r, &a, &b, &t, ms(500), Some(&st));
    expect_px(&after, 10, 45, GREEN, 1);
    expect_px(&after, 150, 45, BLUE, 1);
    expect_px(&at(&r, &a, &b, &t, ms(1000), None), 80, 45, BLUE, 1);
}

#[test]
fn a_cut_shows_the_incoming_scene_at_once() {
    let Some((r, a, b)) = transition_rig() else {
        return;
    };
    expect_px(&at(&r, &a, &b, &Transition::Cut, 0, None), 80, 45, BLUE, 1);
}

#[test]
fn parallel_callers_share_one_device() {
    use studio_video::{Gpu, Prefer};
    if gpu_for_tests().is_none() {
        return;
    }
    let handles: Vec<_> = (0..6)
        .map(|_| std::thread::spawn(|| Gpu::shared(Prefer::Software).unwrap()))
        .collect();
    let gpus: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    for g in &gpus[1..] {
        assert!(std::sync::Arc::ptr_eq(&gpus[0], g), "one device, not six");
    }
    // The shared device renders and reads back from several threads at once.
    let threads: Vec<_> = (0..4)
        .map(|i| {
            let g = gpus[0].clone();
            std::thread::spawn(move || {
                let comp = studio_video::Compositor::new(g, 32, 18);
                let img = comp.upload(&studio_video::Frame::solid(32, 18, [i * 40, 9, 9, 255], 0));
                comp.read(&img, 0).pixel(3, 3)[0]
            })
        })
        .collect();
    for (i, t) in threads.into_iter().enumerate() {
        assert_eq!(t.join().unwrap(), i as u8 * 40);
    }
}

#[test]
fn a_tile_of_another_shape_is_cover_cropped_not_stretched() {
    let Some(mut r) = rig() else { return };
    // Red down the left eighth, blue elsewhere.
    let mut f = Frame::solid(W, H, [0, 0, 255, 255], 0);
    for y in 0..H as usize {
        for x in 0..W as usize / 8 {
            f.rgba[(y * W as usize + x) * 4..][..4].copy_from_slice(&RED);
        }
    }
    r.add("a", &f);
    let mut l = Layer::full("a");
    l.transform.rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 0.5,
        h: 1.0,
    };
    let s = scene(vec![l]);
    // Half the width: the middle half of the picture fills it, so the red band is trimmed.
    expect_px(&r.render(&s), 2, 45, [0, 0, 255, 255], 2);
    // Shown whole instead: the band is there, and the tile is letterboxed on black.
    let mut fx = SceneFx::default();
    fx.whole.insert("a".into());
    let out = r.scene(&s, &fx);
    expect_px(&out, 2, 45, RED, 2);
    expect_px(&out, 40, 5, [0, 0, 0, 255], 2);
}

/// A clip of any shape is shown whole and centred in a landscape program: never cut off, never stretched, never
/// off to one side (the owner's portrait video came out cut to a square at the top edge).
#[test]
fn a_clip_of_any_shape_is_shown_whole_and_centred() {
    let Some(mut r) = rig() else { return };
    // (width, height): portrait phone video, 3:4, square, 4:3, 16:9, a very tall one, a very wide one.
    for (cw, ch) in [
        (90u32, 160u32),
        (120, 160),
        (100, 100),
        (160, 120),
        (160, 90),
        (40, 160),
        (160, 40),
    ] {
        // Red left half, blue right half, so a swap or a shift is seen as well as a crop.
        let mut f = Frame::solid(cw, ch, BLUE, 0);
        for y in 0..ch as usize {
            for x in 0..cw as usize / 2 {
                f.rgba[(y * cw as usize + x) * 4..][..4].copy_from_slice(&RED);
            }
        }
        r.add("clip", &f);
        let s = scene(vec![Layer::full("clip")]);
        let mut fx = SceneFx::default();
        fx.whole.insert("clip".into());
        let out = r.scene(&s, &fx);
        // Where the picture is (not black) along the middle row and the middle column.
        let row = |y: u32| -> Vec<u32> {
            (0..W)
                .filter(|x| out.pixel(*x, y)[..3] != [0, 0, 0])
                .collect()
        };
        let col = |x: u32| -> Vec<u32> {
            (0..H)
                .filter(|y| out.pixel(x, *y)[..3] != [0, 0, 0])
                .collect()
        };
        let scale = (W as f32 / cw as f32).min(H as f32 / ch as f32);
        let (dw, dh) = (cw as f32 * scale, ch as f32 * scale);
        let xs = row(H / 2);
        let ys = col(W / 2);
        let (x0, x1) = (*xs.first().unwrap(), *xs.last().unwrap() + 1);
        let (y0, y1) = (*ys.first().unwrap(), *ys.last().unwrap() + 1);
        let tol = 2.0;
        assert!(
            ((x1 - x0) as f32 - dw).abs() <= tol,
            "{cw}x{ch}: width {} not {dw}",
            x1 - x0
        );
        assert!(
            ((y1 - y0) as f32 - dh).abs() <= tol,
            "{cw}x{ch}: height {} not {dh}",
            y1 - y0
        );
        assert!(
            (x0 as f32 - (W - x1) as f32).abs() <= tol,
            "{cw}x{ch}: off to one side ({x0} / {})",
            W - x1
        );
        assert!(
            (y0 as f32 - (H - y1) as f32).abs() <= tol,
            "{cw}x{ch}: not centred up and down ({y0} / {})",
            H - y1
        );
        // Red on the left half of what is drawn, blue on the right: upright and not mirrored.
        expect_px(&out, x0 + 1, H / 2, RED, 3);
        expect_px(&out, x1 - 2, H / 2, BLUE, 3);
    }
}

/// A video file is one of the sources shown whole by default (the program's, the thumbnails' and the Effects picture's rule).
#[test]
fn a_video_file_source_is_shown_whole_by_default() {
    use studio_core::scene::{Source, SourceKind};
    let mut p = studio_core::project::Project::new("t");
    p.sources.push(Source {
        id: "picked-1".into(),
        name: "Video".into(),
        kind: SourceKind::Media {
            path: "/x.mp4".into(),
            looped: false,
            start_at_us: 0,
            end_at_us: None,
            volume: 1.0,
            audio: true,
            on_end: Default::default(),
            play_on_take: true,
        },
    });
    p.sources.push(Source {
        id: "cam".into(),
        name: "Cam".into(),
        kind: SourceKind::Camera { device: "x".into() },
    });
    let whole: Vec<String> = studio_video::program::shown_whole(&p).collect();
    assert_eq!(whole, vec!["picked-1".to_string()]);
}
