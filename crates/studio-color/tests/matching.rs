#![allow(clippy::needless_range_loop)]
//! Matching on synthetic multi-camera feeds with KNOWN errors. The reference camera and the
//! target camera shoot the same scene; the error to remove is exactly the target's `CameraModel`.

use studio_color::cdl::Grade;
use studio_color::chart;
use studio_color::matcher::{analyse, solve_params};
use studio_color::space::{delta_e_2000, delta_e_rgb8, linear_to_lab};
use studio_color::synth::{chart_picture, CameraModel, Scene};
use studio_color::{MatchConfig, MatchSession, MatchState, Picture};

const W: u32 = 192;
const H: u32 = 108;

fn reference_cam() -> CameraModel {
    CameraModel::PERFECT
}

/// Mean and 95th percentile CIEDE2000 between two same-size pictures.
fn de_stats(a: &[u8], b: &[u8]) -> (f32, f32) {
    let mut v: Vec<f32> = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .map(|(p, q)| delta_e_rgb8([p[0], p[1], p[2]], [q[0], q[1], q[2]]))
        .collect();
    v.sort_by(|x, y| x.total_cmp(y));
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    (mean, v[v.len() * 95 / 100])
}

fn errors() -> Vec<(&'static str, CameraModel)> {
    let p = CameraModel::PERFECT;
    vec![
        (
            "warm white balance",
            CameraModel {
                wb: [1.25, 1.0, 0.8],
                ..p
            },
        ),
        (
            "cool white balance",
            CameraModel {
                wb: [0.82, 1.0, 1.2],
                ..p
            },
        ),
        (
            "green tint",
            CameraModel {
                wb: [0.92, 1.12, 0.95],
                ..p
            },
        ),
        ("over exposed", CameraModel { stops: 0.4, ..p }),
        ("under exposed", CameraModel { stops: -0.8, ..p }),
        ("gamma high", CameraModel { gamma: 1.2, ..p }),
        ("gamma low", CameraModel { gamma: 0.85, ..p }),
        (
            "washed saturation",
            CameraModel {
                saturation: 0.65,
                ..p
            },
        ),
        (
            "punchy saturation",
            CameraModel {
                saturation: 1.35,
                ..p
            },
        ),
        (
            "everything at once",
            CameraModel {
                wb: [1.15, 1.0, 0.88],
                stops: 0.4,
                gamma: 1.1,
                black: 0.0,
                saturation: 0.8,
            },
        ),
    ]
}

fn apply(grade: &Grade, rgba: &[u8]) -> Vec<u8> {
    let mut v = rgba.to_vec();
    grade.apply_buffer(&mut v);
    v
}

#[test]
fn solving_directly_removes_each_known_error() {
    let scene = Scene::studio(W, H);
    let rf = scene.shoot(&reference_cam());
    for (name, cam) in errors() {
        let tg = scene.shoot(&cam);
        let (before, _) = de_stats(&tg, &rf);
        let p = solve_params(Picture::new(W, H, &rf), Picture::new(W, H, &tg), 1);
        let (after, p95) = de_stats(&apply(&p.grade(), &tg), &rf);
        eprintln!("{name}: dE00 mean {before:.2} -> {after:.2} (p95 {p95:.2})");
        assert!(after < 2.5, "{name}: mean {after}");
        assert!(p95 < 6.0, "{name}: p95 {p95}");
        assert!(
            after < before * 0.6 || before < 2.0,
            "{name}: must improve a lot ({before} -> {after})"
        );
    }
}

fn run_session(rf: &[u8], tg: &[u8], seconds: f32, hz: f32) -> (MatchSession, Vec<[f32; 7]>) {
    let mut s = MatchSession::new(MatchConfig::default());
    let dt = 1.0 / hz;
    let mut trace = Vec::new();
    let mut t = 0.0;
    while t < seconds {
        s.update(Picture::new(W, H, rf), Picture::new(W, H, tg), dt);
        let p = s.params();
        trace.push([
            p.slope[0],
            p.slope[1],
            p.slope[2],
            p.wb[0],
            p.wb[2],
            p.power[1],
            p.saturation,
        ]);
        t += dt;
    }
    (s, trace)
}

#[test]
fn a_session_converges_on_every_error_and_ends_close_to_the_reference() {
    let scene = Scene::studio(W, H);
    let rf = scene.shoot(&reference_cam());
    for (name, cam) in errors() {
        let tg = scene.shoot(&cam);
        let (before, _) = de_stats(&tg, &rf);
        let (s, _) = run_session(&rf, &tg, 40.0, 5.0);
        let (after, p95) = de_stats(&apply(&s.grade(), &tg), &rf);
        eprintln!("session {name}: {before:.2} -> {after:.2} (p95 {p95:.2})");
        assert!(after < 3.0, "{name}: mean dE {after}");
        assert!(p95 < 7.0, "{name}: p95 dE {p95}");
        assert_eq!(s.state(), MatchState::Tracking);
    }
}

#[test]
fn the_match_is_stable_and_never_moves_faster_than_the_stated_bound() {
    let scene = Scene::studio(W, H);
    let rf = scene.shoot(&reference_cam());
    let cam = CameraModel {
        wb: [1.2, 1.0, 0.85],
        stops: 0.5,
        gamma: 1.1,
        saturation: 0.8,
        ..CameraModel::PERFECT
    };
    // Frames with a little deterministic noise so the measurement is never exactly the same twice.
    let mut seed = 12345u32;
    let mut noisy = |src: &[u8]| -> Vec<u8> {
        src.iter()
            .enumerate()
            .map(|(i, &v)| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                if i % 4 == 3 {
                    v
                } else {
                    (i32::from(v) + ((seed >> 24) as i32 % 5) - 2).clamp(0, 255) as u8
                }
            })
            .collect()
    };
    let mut s = MatchSession::new(MatchConfig::default());
    let hz = 10.0;
    let dt = 1.0 / hz;
    let mut prev = s.params();
    let mut series = Vec::new();
    for _ in 0..(60.0 * hz) as usize {
        let (r, t) = (noisy(&rf), noisy(&scene.shoot(&cam)));
        s.update(Picture::new(W, H, &r), Picture::new(W, H, &t), dt);
        let p = s.params();
        let bound = s.max_log_change_per_second() * dt + 1e-4;
        for k in 0..3 {
            for (a, b, what) in [
                (prev.slope[k], p.slope[k], "slope"),
                (prev.wb[k], p.wb[k], "wb"),
                (prev.power[k], p.power[k], "power"),
            ] {
                assert!(
                    (b.ln() - a.ln()).abs() <= bound,
                    "{what}[{k}] moved {} in one step (bound {bound})",
                    (b.ln() - a.ln()).abs()
                );
            }
            assert!(
                (p.offset[k] - prev.offset[k]).abs() <= 0.02 * dt + 1e-4,
                "offset step"
            );
        }
        series.push(p);
        prev = p;
    }
    // After 30 s the parameters sit still: dead band stops noise from making the picture breathe.
    let tail = &series[(30.0 * hz) as usize..];
    for k in 0..3 {
        let (lo, hi) = tail.iter().fold((f32::MAX, f32::MIN), |(l, h), p| {
            (l.min(p.slope[k]), h.max(p.slope[k]))
        });
        assert!(hi / lo < 1.03, "slope[{k}] wanders {lo}..{hi}");
    }
    // And reverses direction on at most 5% of the 300 settled steps (measurement noise inside the dead band).
    let flips = tail
        .windows(3)
        .filter(|w| (w[1].slope[1] - w[0].slope[1]) * (w[2].slope[1] - w[1].slope[1]) < -1e-9)
        .count();
    assert!(flips <= 15, "oscillation: {flips} direction changes");
}

#[test]
fn lock_holds_the_grade_exactly_and_unlock_resumes() {
    let scene = Scene::studio(W, H);
    let rf = scene.shoot(&reference_cam());
    let tg = scene.shoot(&CameraModel {
        wb: [1.2, 1.0, 0.85],
        ..CameraModel::PERFECT
    });
    let (mut s, _) = run_session(&rf, &tg, 30.0, 5.0);
    s.lock();
    let locked = s.params();
    assert_eq!(s.state(), MatchState::Locked);
    // The target drifts (someone bumps the camera's exposure): nothing may change while locked.
    let drifted = scene.shoot(&CameraModel {
        wb: [1.2, 1.0, 0.85],
        stops: 0.9,
        ..CameraModel::PERFECT
    });
    for _ in 0..100 {
        s.update(Picture::new(W, H, &rf), Picture::new(W, H, &drifted), 0.2);
    }
    assert_eq!(s.params(), locked);
    s.unlock();
    assert_eq!(s.state(), MatchState::Tracking);
    // After unlocking, the (steady) drifted picture is followed.
    let before = s.params();
    for _ in 0..200 {
        s.update(Picture::new(W, H, &rf), Picture::new(W, H, &drifted), 0.2);
    }
    assert_ne!(s.params(), before);
    s.reset();
    assert_eq!(s.state(), MatchState::Idle);
    assert!(s.grade().is_identity());
}

#[test]
fn analysis_reports_what_the_cameras_own_controls_would_have_to_do() {
    let scene = Scene::studio(W, H);
    let rf = scene.shoot(&reference_cam());
    let tg = scene.shoot(&CameraModel {
        wb: [1.25, 1.0, 0.8],
        stops: 0.6,
        ..CameraModel::PERFECT
    });
    let a = analyse(Picture::new(W, H, &rf), Picture::new(W, H, &tg), 1);
    assert!(
        (a.wb_ratio[0] - 0.8).abs() < 0.08 && (a.wb_ratio[2] - 1.25).abs() < 0.08,
        "{a:?}"
    );
    assert!(
        (a.exposure_stops + 0.6).abs() < 0.2,
        "reference is darker by 0.6 stops: {a:?}"
    );
}

// ---- chart ----

const CW: u32 = 480;
const CH: u32 = 320;

fn upright() -> [[f64; 2]; 4] {
    [[60.0, 40.0], [420.0, 40.0], [420.0, 280.0], [60.0, 280.0]]
}

/// What a camera really delivers for each patch (the truth the locator must read).
fn truth(cam: &CameraModel) -> [[f32; 3]; chart::PATCHES] {
    let mut t = [[0.0; 3]; chart::PATCHES];
    for i in 0..chart::PATCHES {
        let p = chart::CLASSIC_SRGB[i];
        let o = cam.shoot([
            studio_color::space::decode8(p[0]),
            studio_color::space::decode8(p[1]),
            studio_color::space::decode8(p[2]),
        ]);
        t[i] = o.map(f32::from);
    }
    t
}

fn read_ok(cam: &CameraModel, corners: [[f64; 2]; 4]) -> chart::ChartReading {
    let img = chart_picture(CW, CH, cam, corners);
    let r = chart::locate(Picture::new(CW, CH, &img)).expect("the chart is found");
    let t = truth(cam);
    for i in 0..chart::PATCHES {
        for k in 0..3 {
            assert!(
                (r.patches[i][k] - t[i][k]).abs() <= 3.0,
                "patch {} ({}) ch {k}: read {:?} truth {:?}",
                i,
                chart::NAMES[i],
                r.patches[i],
                t[i]
            );
        }
    }
    r
}

#[test]
fn the_locator_reads_an_upright_rotated_and_skewed_chart() {
    let cam = CameraModel::PERFECT;
    read_ok(&cam, upright());
    // Rotated about 20 degrees.
    let (c, s) = (0.94f64, 0.342f64);
    let rot = |p: [f64; 2]| {
        let (x, y) = (p[0] - 240.0, p[1] - 160.0);
        [240.0 + c * x - s * y, 160.0 + s * x + c * y]
    };
    let u = upright();
    let r = read_ok(&cam, [rot(u[0]), rot(u[1]), rot(u[2]), rot(u[3])]);
    assert!(r.grid_residual_px < 3.0);
    // Perspective: the far (top) edge is shorter, as if the chart leans back.
    let r = read_ok(
        &cam,
        [[110.0, 50.0], [380.0, 60.0], [440.0, 290.0], [40.0, 280.0]],
    );
    assert!(r.grid_residual_px < 4.0, "{}", r.grid_residual_px);
    // Upside down (corners given 180 degrees round): the neutral ramp tells white from black.
    let r = read_ok(&cam, [u[2], u[3], u[0], u[1]]);
    assert!(
        r.patches[18][0] > 200.0 && r.patches[23][0] < 70.0,
        "white is still patch 19: {:?}",
        r.patches[18]
    );
}

#[test]
fn the_locator_finds_nothing_in_a_picture_without_a_chart() {
    let scene = Scene::studio(CW, CH);
    let img = scene.shoot(&CameraModel::PERFECT);
    assert!(chart::locate(Picture::new(CW, CH, &img)).is_none());
    let flat = vec![128u8; (CW * CH * 4) as usize];
    assert!(chart::locate(Picture::new(CW, CH, &flat)).is_none());
}

#[test]
fn a_chart_solve_brings_every_error_close_to_the_reference_camera() {
    let reference = read_ok(&reference_cam(), upright());
    for (name, cam) in errors() {
        // The camera under test shoots the chart from a slightly different angle.
        let r = read_ok(
            &cam,
            [[70.0, 50.0], [410.0, 44.0], [424.0, 276.0], [56.0, 284.0]],
        );
        let sol = chart::solve(&r.patches, &reference.patches);
        eprintln!(
            "chart {name}: chart dE {:.2} -> {:.2} (max {:.2})",
            sol.mean_de_before, sol.mean_de_after, sol.max_de_after
        );
        assert!(sol.mean_de_after < 3.0, "{name}: {}", sol.mean_de_after);
        assert!(sol.mean_de_after <= sol.mean_de_before + 1e-3);
        // And on a real scene the same camera now looks like the reference.
        let scene = Scene::studio(W, H);
        let (rf, tg) = (scene.shoot(&reference_cam()), scene.shoot(&cam));
        let (before, _) = de_stats(&tg, &rf);
        let (after, p95) = de_stats(&apply(&sol.grade, &tg), &rf);
        eprintln!("  scene dE {before:.2} -> {after:.2} (p95 {p95:.2})");
        assert!(after < 4.0, "{name}: scene mean {after}");
        assert!(after < before || before < 2.0, "{name}");
    }
}

#[test]
fn solving_to_the_published_values_reaches_the_chart_itself() {
    let cam = CameraModel {
        wb: [1.2, 1.0, 0.85],
        stops: 0.3,
        ..CameraModel::PERFECT
    };
    let r = read_ok(&cam, upright());
    let sol = chart::solve(&r.patches, &chart::classic_as_target());
    assert!(sol.mean_de_after < 2.0, "{}", sol.mean_de_after);
    // Identity solve: a chart against itself needs (almost) nothing.
    let s = chart::solve(&r.patches, &r.patches);
    assert!(s.mean_de_after < 0.5, "{}", s.mean_de_after);
}

#[test]
fn homographies_map_points_and_invert() {
    use studio_color::chart::Homography;
    let src = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let dst = [[10.0, 20.0], [110.0, 30.0], [90.0, 140.0], [5.0, 120.0]];
    let h = Homography::from_points(src, dst).unwrap();
    for i in 0..4 {
        let o = h.apply(src[i]);
        assert!((o[0] - dst[i][0]).abs() < 1e-6 && (o[1] - dst[i][1]).abs() < 1e-6);
    }
    let inv = h.inverse().unwrap();
    let back = inv.apply(h.apply([0.3, 0.7]));
    assert!((back[0] - 0.3).abs() < 1e-6 && (back[1] - 0.7).abs() < 1e-6);
    assert!(Homography::from_points(src, [[0.0, 0.0]; 4]).is_none());
}

#[test]
fn delta_e_of_identical_colours_is_zero_and_grows_with_distance() {
    let a = linear_to_lab([0.2, 0.3, 0.4]);
    assert_eq!(delta_e_2000(a, a), 0.0);
    assert!(
        delta_e_rgb8([100, 100, 100], [110, 100, 100])
            < delta_e_rgb8([100, 100, 100], [140, 100, 100])
    );
}

#[test]
fn a_cut_or_camera_move_is_not_mistaken_for_drift() {
    let scene = Scene::studio(W, H);
    let rf = scene.shoot(&reference_cam());
    let steady = scene.shoot(&CameraModel {
        wb: [1.2, 1.0, 0.85],
        ..CameraModel::PERFECT
    });
    let (mut s, _) = run_session(&rf, &steady, 20.0, 5.0);
    let before = s.params();
    // The camera is suddenly 1.6 stops brighter (a light was switched on): skipped once.
    let jump = scene.shoot(&CameraModel {
        wb: [1.2, 1.0, 0.85],
        stops: -1.6,
        ..CameraModel::PERFECT
    });
    s.update(Picture::new(W, H, &rf), Picture::new(W, H, &jump), 0.2);
    assert_eq!(s.params(), before);
}
