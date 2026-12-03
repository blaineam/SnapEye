//! The built-in chroma keyer: matte, despill, erode, feather, garbage and holdout mattes.

use std::collections::HashMap;
use std::path::PathBuf;

use studio_core::scene::{Layer, Scene};
use studio_video::sources::{encode_png, ImageSource, VideoSource};
use studio_video::{
    gpu_for_tests, pick_key_color, ChromaKey, Compositor, Frame, GpuImage, SceneFx,
};

const W: u32 = 160;
const H: u32 = 90;
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

fn render(fg: &Frame, key: ChromaKey, bg: [u8; 4]) -> Option<Frame> {
    let gpu = gpu_for_tests()?;
    let c = Compositor::new(gpu, W, H);
    let mut imgs: HashMap<String, GpuImage> = HashMap::new();
    imgs.insert("bg".into(), c.upload(&Frame::solid(W, H, bg, 0)));
    imgs.insert("fg".into(), c.upload(fg));
    let scene = Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("bg"), Layer::full("fg")],
    };
    let mut fx = SceneFx::default();
    fx.chroma.insert(1, key);
    let t = c.target();
    c.render_scene(&scene, &|id| imgs.get(id), &fx, &t);
    Some(c.read(&t, 0))
}

fn split(left: [u8; 4], right: [u8; 4]) -> Frame {
    let mut rgba = Vec::new();
    for _ in 0..H {
        for x in 0..W {
            rgba.extend_from_slice(if x < W / 2 { &left } else { &right });
        }
    }
    Frame::new(W, H, rgba, 0)
}

fn near(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= tol)
}

#[track_caller]
fn expect(f: &Frame, x: u32, y: u32, want: [u8; 4], tol: u8) {
    let got = f.pixel(x, y);
    assert!(
        near(got, want, tol),
        "pixel {x},{y}: got {got:?}, want {want:?}"
    );
}

/// The model of the matte, written independently of the shader.
fn model_alpha(px: [u8; 3], key: &ChromaKey) -> f32 {
    let cbcr = |c: [f32; 3]| {
        let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        ((c[2] - y) / 1.8556, (c[0] - y) / 1.5748)
    };
    let f = |c: [u8; 3]| {
        [
            f32::from(c[0]) / 255.0,
            f32::from(c[1]) / 255.0,
            f32::from(c[2]) / 255.0,
        ]
    };
    let (a, b) = (cbcr(f(px)), cbcr(f(key.color)));
    let d = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let t = ((d - key.similarity) / key.smoothness.max(0.0001)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[test]
fn the_matte_follows_chroma_distance_for_a_range_of_colours() {
    let key = ChromaKey {
        similarity: 0.1,
        smoothness: 0.2,
        ..ChromaKey::GREEN
    };
    let colours: Vec<[u8; 3]> = vec![
        [0, 255, 0],
        [30, 230, 30],
        [60, 200, 60],
        [100, 180, 100],
        [150, 170, 150],
        [224, 172, 140],
        [255, 255, 255],
        [0, 0, 0],
        [20, 20, 200],
        [200, 40, 40],
    ];
    for c in colours {
        let Some(out) = render(
            &Frame::solid(W, H, [c[0], c[1], c[2], 255], 0),
            key,
            [0, 0, 0, 255],
        ) else {
            return;
        };
        let a = model_alpha(c, &key);
        let want = [
            (f32::from(c[0]) * a).round() as u8,
            (f32::from(c[1]) * a).round() as u8,
            (f32::from(c[2]) * a).round() as u8,
            255,
        ];
        expect(&out, 40, 40, want, 2);
    }
}

#[test]
fn blue_screens_key_blue() {
    let Some(out) = render(&split([0, 0, 255, 255], RED), ChromaKey::BLUE, GREEN) else {
        return;
    };
    expect(&out, 10, 40, GREEN, 1);
    expect(&out, 150, 40, RED, 1);
}

#[test]
fn despill_pulls_the_screen_colour_out_of_what_is_kept() {
    let spill = [210, 235, 200, 255];
    let full = ChromaKey {
        despill: 1.0,
        ..ChromaKey::GREEN
    };
    let Some(out) = render(&Frame::solid(W, H, spill, 0), full, BLUE) else {
        return;
    };
    expect(&out, 40, 40, [210, 210, 200, 255], 1);
    let half = ChromaKey {
        despill: 0.5,
        ..ChromaKey::GREEN
    };
    let out = render(&Frame::solid(W, H, spill, 0), half, BLUE).unwrap();
    expect(&out, 40, 40, [210, 223, 200, 255], 2);
    let none = render(&Frame::solid(W, H, spill, 0), ChromaKey::GREEN, BLUE).unwrap();
    expect(&none, 40, 40, spill, 1);
}

#[test]
fn erode_moves_the_edge_inward_by_that_many_pixels() {
    let key = ChromaKey {
        erode: 2,
        ..ChromaKey::GREEN
    };
    let Some(out) = render(&split(GREEN, RED), key, BLUE) else {
        return;
    };
    expect(&out, 79, 40, BLUE, 1);
    expect(&out, 80, 40, BLUE, 1);
    expect(&out, 81, 40, BLUE, 1);
    expect(&out, 82, 40, RED, 1);
    expect(&out, 120, 40, RED, 1);
}

#[test]
fn feather_softens_the_edge_inward_with_a_monotone_ramp() {
    let key = ChromaKey {
        feather: 2,
        ..ChromaKey::GREEN
    };
    let Some(out) = render(&split(GREEN, RED), key, BLUE) else {
        return;
    };
    // Box of 5 pixels: 3/5, 4/5, then whole.
    expect(&out, 80, 40, [153, 0, 102, 255], 3);
    expect(&out, 81, 40, [204, 0, 51, 255], 3);
    expect(&out, 82, 40, RED, 1);
    expect(&out, 79, 40, BLUE, 1);
}

#[test]
fn garbage_matte_removes_everything_outside_and_holdout_keeps_everything_inside() {
    let garbage = ChromaKey {
        garbage: [0.25, 0.25, 0.75, 0.75],
        ..ChromaKey::GREEN
    };
    let Some(out) = render(&Frame::solid(W, H, RED, 0), garbage, BLUE) else {
        return;
    };
    expect(&out, 80, 45, RED, 1);
    expect(&out, 10, 10, BLUE, 1);
    expect(&out, 150, 80, BLUE, 1);
    // A hole in the screen that is really part of the subject (a green shirt) stays.
    let holdout = ChromaKey {
        holdout: [0.0, 0.5, 1.0, 1.0],
        ..ChromaKey::GREEN
    };
    let out = render(&Frame::solid(W, H, GREEN, 0), holdout, BLUE).unwrap();
    expect(&out, 80, 20, BLUE, 1);
    expect(&out, 80, 70, GREEN, 1);
}

#[test]
fn the_colour_picker_averages_a_patch() {
    let f = split([10, 200, 30, 255], [250, 0, 0, 255]);
    assert_eq!(pick_key_color(&f, 0, 0, 20, 20), [10, 200, 30]);
    assert_eq!(pick_key_color(&f, 70, 0, 20, 10), [130, 100, 15]);
}

fn golden(name: &str, f: &Frame) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    if std::env::var("STUDIO_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, encode_png(f)).unwrap();
        return;
    }
    let bytes = std::fs::read(&path).unwrap_or_else(|_| panic!("missing golden {name}"));
    let want = ImageSource::from_png(&bytes, name)
        .unwrap()
        .poll(0)
        .unwrap();
    assert!(
        f.max_diff(&want) <= 3,
        "{name}: differs by {}",
        f.max_diff(&want)
    );
}

#[test]
fn golden_keyed_person_with_spill_over_a_background() {
    // A lit screen (green brighter at the top), a round "head" with a green rim of spill.
    let mut rgba = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let (dx, dy) = (x as f32 - 80.0, y as f32 - 45.0);
            let r = (dx * dx + dy * dy).sqrt();
            let px = if r < 28.0 {
                let spill = ((r - 22.0) / 6.0).clamp(0.0, 1.0);
                [
                    (224.0 - 60.0 * spill) as u8,
                    (172.0 + 50.0 * spill) as u8,
                    (140.0 - 60.0 * spill) as u8,
                    255,
                ]
            } else {
                [0, (200 + y * 55 / H) as u8, 20, 255]
            };
            rgba.extend_from_slice(&px);
        }
    }
    let key = ChromaKey {
        similarity: 0.2,
        smoothness: 0.1,
        despill: 0.8,
        erode: 1,
        feather: 1,
        ..ChromaKey::GREEN
    };
    let Some(out) = render(&Frame::new(W, H, rgba, 0), key, [30, 40, 120, 255]) else {
        return;
    };
    golden("chroma_person.png", &out);
}
