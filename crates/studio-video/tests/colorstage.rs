//! The per-source colour stage on a software adapter: the GPU equals the CPU reference in
//! `studio-color`, nothing is touched when there is no grade, the stage runs before keying, and
//! the live path equals the re-render path (both go through `Program`).

use studio_color::cdl::{Cdl, Grade};
use studio_color::lut::Lut3d;
use studio_color::space::Mat3;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_video::colorstage::ColorStage;
use studio_video::program::{Plan, Program};
use studio_video::{gpu_for_tests, ChromaKey, Compositor, Frame, SceneFx};

const W: u32 = 128;
const H: u32 = 72;

/// A busy picture: every red/green/blue combination across the frame, varying alpha.
fn test_frame() -> Frame {
    let mut rgba = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let r = (x * 255 / (W - 1)) as u8;
            let g = (y * 255 / (H - 1)) as u8;
            let b = ((x * 7 + y * 13) % 256) as u8;
            rgba.extend_from_slice(&[r, g, b, 200 + (x % 56) as u8]);
        }
    }
    Frame::new(W, H, rgba, 0)
}

fn reference(g: &Grade, f: &Frame) -> Frame {
    let mut v = f.rgba.to_vec();
    g.apply_buffer(&mut v);
    Frame::new(f.width, f.height, v, f.pts)
}

fn grades() -> Vec<(&'static str, Grade)> {
    let wb = Grade {
        matrix: Mat3::diag([0.82, 1.0, 1.25]),
        ..Grade::identity()
    };
    let cdl = Grade {
        cdl: Cdl {
            slope: [1.1, 0.95, 1.05],
            offset: [0.02, -0.01, 0.0],
            power: [0.9, 1.1, 1.0],
            saturation: 0.7,
        },
        ..Grade::identity()
    };
    let lut = Grade {
        lut: Some(Lut3d::from_fn(17, |p| {
            [p[0].powf(0.8), p[1], (p[2] * 0.9 + 0.05).min(1.0)]
        })),
        ..Grade::identity()
    };
    let all = Grade {
        matrix: Mat3([[0.9, 0.1, 0.0], [0.05, 0.9, 0.05], [0.0, 0.1, 0.9]]),
        cdl: cdl.cdl,
        lut: Some(
            Grade {
                cdl: cdl.cdl,
                ..Grade::identity()
            }
            .bake_lut(33),
        ),
    };
    vec![
        ("white balance", wb),
        ("cdl", cdl),
        ("lut", lut),
        ("everything", all),
    ]
}

#[test]
fn the_gpu_stage_matches_the_cpu_reference() {
    let Some(gpu) = gpu_for_tests() else { return };
    let comp = Compositor::new(gpu.clone(), W, H);
    let stage = ColorStage::new(gpu);
    let f = test_frame();
    let src = comp.upload(&f);
    let dst = comp.new_image(W, H);
    for (name, g) in grades() {
        stage.apply(&src, &stage.prepare(&g), &dst);
        let got = comp.read(&dst, 0);
        let want = reference(&g, &f);
        let max = got.max_diff(&want);
        let bad = got.fraction_over(&want, 2);
        eprintln!("{name}: max diff {max}, fraction over 2: {bad:.5}");
        // Software rasterisers differ from the CPU in pow()/exp2 rounding by a level or two.
        assert!(max <= 4, "{name}: max channel difference {max}");
        assert!(
            bad < 0.01,
            "{name}: {bad} of channels differ by more than 2"
        );
        // Alpha passes through untouched.
        for (a, b) in got.rgba.chunks(4).zip(f.rgba.chunks(4)) {
            assert_eq!(a[3], b[3], "{name}: alpha");
        }
    }
}

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = W;
    p.canvas.height = H;
    for id in ["cam", "bg"] {
        p.sources.push(Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
    }
    p.scenes.push(Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("cam")],
    });
    p.scenes.push(Scene {
        id: "keyed".into(),
        name: "keyed".into(),
        layers: vec![Layer::full("bg"), Layer::full("cam")],
    });
    p
}

fn plan(scene: &str) -> Plan {
    Plan {
        outgoing: None,
        incoming: Some(scene.into()),
        transition: None,
        titles: vec![],
    }
}

#[test]
fn no_grade_means_the_picture_is_untouched_and_identity_clears_a_grade() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut prog = Program::new(gpu, W, H);
    let p = project();
    let f = test_frame();
    prog.set_source_frame("cam", &f);
    let base = prog.render(&p, &plan("s"), &SceneFx::default(), None, 0);
    prog.set_source_grade("cam", Some(&grades()[0].1));
    let graded = prog.render(&p, &plan("s"), &SceneFx::default(), None, 0);
    assert!(graded.max_diff(&base) > 10, "the grade changes the picture");
    prog.set_source_grade("cam", Some(&Grade::identity()));
    let back = prog.render(&p, &plan("s"), &SceneFx::default(), None, 0);
    assert_eq!(back, base, "an identity grade clears the stage");
    prog.set_source_grade("cam", None);
    assert_eq!(
        prog.render(&p, &plan("s"), &SceneFx::default(), None, 0),
        base
    );
}

#[test]
fn program_output_equals_the_reference_grade_of_the_source() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut prog = Program::new(gpu, W, H);
    let p = project();
    let f = Frame::new(
        W,
        H,
        test_frame()
            .rgba
            .chunks(4)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        0,
    );
    for (name, g) in grades() {
        prog.set_source_grade("cam", Some(&g));
        prog.set_source_frame("cam", &f);
        let out = prog.render(&p, &plan("s"), &SceneFx::default(), None, 0);
        let want = reference(&g, &f);
        assert!(out.max_diff(&want) <= 4, "{name}: {}", out.max_diff(&want));
    }
}

#[test]
fn the_grade_is_applied_before_keying() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut prog = Program::new(gpu, W, H);
    let p = project();
    let mut fx = SceneFx::default();
    fx.chroma.insert(1, ChromaKey::GREEN);
    prog.set_source_frame("bg", &Frame::solid(W, H, [10, 20, 200, 255], 0));
    // Magenta is nothing like the green key colour: it stays.
    prog.set_source_frame("cam", &Frame::solid(W, H, [255, 0, 255, 255], 0));
    let kept = prog.render(&p, &plan("keyed"), &fx, None, 0);
    assert!(kept.pixel(5, 5)[0] > 240, "{:?}", kept.pixel(5, 5));
    // A matrix that turns that magenta into pure green: after the grade it IS the key colour,
    // so the key removes it and the background shows. (Keying first would have kept it.)
    let to_green = Grade {
        matrix: Mat3([[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]]),
        ..Grade::identity()
    };
    prog.set_source_grade("cam", Some(&to_green));
    let keyed = prog.render(&p, &plan("keyed"), &fx, None, 0);
    let px = keyed.pixel(5, 5);
    assert!(
        px[2] > 180 && px[0] < 40,
        "background shows through: {px:?}"
    );
}

#[test]
fn live_and_rerender_paths_are_identical() {
    // The live show and the re-render both draw with a Program whose sources carry the same
    // grades; whichever order the grade and the frames arrive in, the pictures are equal.
    let Some(gpu) = gpu_for_tests() else { return };
    let p = project();
    let f = test_frame();
    let g = &grades()[3].1;
    let mut live = Program::new(gpu.clone(), W, H);
    live.set_source_grade("cam", Some(g));
    live.set_source_frame("cam", &f);
    let mut rerender = Program::new(gpu, W, H);
    rerender.set_source_frame("cam", &f);
    rerender.set_source_grade("cam", Some(g));
    // Frames keep arriving after that in the live path (the per-frame write path).
    live.set_source_frame("cam", &f);
    let a = live.render(&p, &plan("s"), &SceneFx::default(), None, 0);
    let b = rerender.render(&p, &plan("s"), &SceneFx::default(), None, 0);
    assert_eq!(a, b);
}
