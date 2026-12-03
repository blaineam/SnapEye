//! Matte accuracy of the chroma keyer on synthetic green-screen frames whose true alpha is known:
//! thin hair-like lines, soft edges, a semi-transparent veil, and green spill on skin. The
//! frames are made by compositing a foreground over a lit green screen with the true alpha, so
//! the keyer's alpha (read back by drawing over black and over white) can be scored numerically.

use std::collections::HashMap;

use studio_core::scene::{Layer, Scene};
use studio_video::{gpu_for_tests, ChromaKey, Compositor, Frame, GpuImage, SceneFx};

const W: u32 = 192;
const H: u32 = 108;

struct Truth {
    frame: Frame,
    alpha: Vec<f32>,
    /// Region label per pixel: 0 screen, 1 hair, 2 soft disc edge, 3 veil, 4 skin with spill.
    region: Vec<u8>,
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] * t + b[0] * (1.0 - t),
        a[1] * t + b[1] * (1.0 - t),
        a[2] * t + b[2] * (1.0 - t),
    ]
}

fn synthetic() -> Truth {
    let (mut rgba, mut alpha, mut region) = (Vec::new(), Vec::new(), Vec::new());
    for y in 0..H {
        for x in 0..W {
            // A lit screen: brighter towards the top left.
            let lit = 1.0 - 0.25 * ((x + y) as f32 / (W + H) as f32);
            let screen = [20.0 * lit, 210.0 * lit, 40.0 * lit];
            let (mut a, mut fg, mut reg) = (0.0f32, [0.0f32; 3], 0u8);
            // Skin with green spill on the left third: a rectangle, fully opaque.
            if (10..60).contains(&x) && (10..98).contains(&y) {
                let spill = ((x - 10) as f32 / 50.0) * 0.25;
                // Skin with green light added towards the right edge (the spill).
                fg = [
                    224.0 - 40.0 * spill * 4.0,
                    172.0 + 20.0 * spill * 4.0,
                    140.0 - 50.0 * spill * 4.0,
                ];
                a = 1.0;
                reg = 4;
            }
            // A disc with a four pixel soft edge.
            let (dx, dy) = (x as f32 - 105.0, y as f32 - 54.0);
            let r = (dx * dx + dy * dy).sqrt();
            if r < 30.0 {
                a = ((30.0 - r) / 4.0).clamp(0.0, 1.0);
                fg = [150.0, 60.0, 90.0];
                reg = 2;
            }
            // Hair: one pixel wide dark lines, fully opaque.
            if x >= 150 && (x - 150) % 8 == 0 && x < 190 && (8..60).contains(&y) {
                a = 1.0;
                fg = [50.0, 35.0, 25.0];
                reg = 1;
            }
            // A semi-transparent veil (glass): half opaque light blue.
            if (150..190).contains(&x) && (70..100).contains(&y) {
                a = 0.5;
                fg = [200.0, 210.0, 255.0];
                reg = 3;
            }
            let px = mix(fg, screen, a);
            rgba.extend_from_slice(&[
                px[0].round() as u8,
                px[1].round() as u8,
                px[2].round() as u8,
                255,
            ]);
            alpha.push(a);
            region.push(reg);
        }
    }
    Truth {
        frame: Frame::new(W, H, rgba, 0),
        alpha,
        region,
    }
}

fn key_over(c: &Compositor, f: &Frame, key: ChromaKey, bg: [u8; 4]) -> Frame {
    let mut imgs: HashMap<String, GpuImage> = HashMap::new();
    imgs.insert("bg".into(), c.upload(&Frame::solid(W, H, bg, 0)));
    imgs.insert("fg".into(), c.upload(f));
    let scene = Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("bg"), Layer::full("fg")],
    };
    let mut fx = SceneFx::default();
    fx.chroma.insert(1, key);
    let t = c.target();
    c.render_scene(&scene, &|id| imgs.get(id), &fx, &t);
    c.read(&t, 0)
}

/// The keyer's alpha, recovered by drawing over black and over white.
fn estimated_alpha(c: &Compositor, f: &Frame, key: ChromaKey) -> Vec<f32> {
    let black = key_over(c, f, key, [0, 0, 0, 255]);
    let white = key_over(c, f, key, [255, 255, 255, 255]);
    (0..(W * H) as usize)
        .map(|i| {
            let d: f32 = (0..3)
                .map(|k| f32::from(white.rgba[i * 4 + k]) - f32::from(black.rgba[i * 4 + k]))
                .sum::<f32>()
                / 3.0;
            (1.0 - d / 255.0).clamp(0.0, 1.0)
        })
        .collect()
}

struct Score {
    mean_abs: [f32; 5],
    overall: f32,
}

fn score(t: &Truth, est: &[f32]) -> Score {
    let (mut sum, mut n) = ([0f32; 5], [0f32; 5]);
    for i in 0..est.len() {
        let r = t.region[i] as usize;
        sum[r] += (est[i] - t.alpha[i]).abs();
        n[r] += 1.0;
    }
    let mean_abs = std::array::from_fn(|r| sum[r] / n[r].max(1.0));
    let overall = sum.iter().sum::<f32>() / n.iter().sum::<f32>();
    Score { mean_abs, overall }
}

/// The operator picks the screen colour from a patch of clean screen (the colour picker).
fn key() -> ChromaKey {
    let t = synthetic();
    let color = studio_video::pick_key_color(&t.frame, 70, 90, 30, 10);
    ChromaKey {
        color,
        similarity: 0.08,
        smoothness: 0.25,
        despill: 1.0,
        ..ChromaKey::GREEN
    }
}

#[test]
fn matte_error_on_known_alpha_stays_within_thresholds() {
    let Some(gpu) = gpu_for_tests() else { return };
    let c = Compositor::new(gpu, W, H);
    let t = synthetic();
    let est = estimated_alpha(&c, &t.frame, key());
    let s = score(&t, &est);
    eprintln!(
        "matte error: screen {:.4} hair {:.4} soft {:.4} veil {:.4} skin {:.4} overall {:.4}",
        s.mean_abs[0], s.mean_abs[1], s.mean_abs[2], s.mean_abs[3], s.mean_abs[4], s.overall
    );
    assert!(
        s.mean_abs[0] < 0.01,
        "the clean screen leaves nothing behind: {}",
        s.mean_abs[0]
    );
    assert!(
        s.mean_abs[1] < 0.02,
        "thin hair lines are kept: {}",
        s.mean_abs[1]
    );
    assert!(s.mean_abs[2] < 0.08, "soft edges: {}", s.mean_abs[2]);
    assert!(
        s.mean_abs[3] < 0.08,
        "the semi-transparent veil: {}",
        s.mean_abs[3]
    );
    assert!(
        s.mean_abs[4] < 0.02,
        "skin with spill stays opaque: {}",
        s.mean_abs[4]
    );
    assert!(s.overall < 0.02, "overall {}", s.overall);
}

#[test]
fn erode_trades_thin_structures_for_a_cleaner_edge() {
    let Some(gpu) = gpu_for_tests() else { return };
    let c = Compositor::new(gpu, W, H);
    let t = synthetic();
    let plain = score(&t, &estimated_alpha(&c, &t.frame, key()));
    let eroded = score(
        &t,
        &estimated_alpha(&c, &t.frame, ChromaKey { erode: 1, ..key() }),
    );
    assert!(
        eroded.mean_abs[1] > plain.mean_abs[1] + 0.2,
        "erode eats one-pixel hair: {} vs {}",
        eroded.mean_abs[1],
        plain.mean_abs[1]
    );
    assert!(eroded.mean_abs[4] < 0.1, "but big solid areas are fine");
}

#[test]
fn despill_removes_green_from_the_kept_skin() {
    let Some(gpu) = gpu_for_tests() else { return };
    let c = Compositor::new(gpu, W, H);
    let t = synthetic();
    let green_excess = |f: &Frame| {
        let (mut s, mut n) = (0f32, 0f32);
        for i in 0..(W * H) as usize {
            if t.region[i] == 4 {
                let p = &f.rgba[i * 4..i * 4 + 4];
                s += (f32::from(p[1]) - f32::from(p[0]).max(f32::from(p[2]))).max(0.0);
                n += 1.0;
            }
        }
        s / n
    };
    let without = key_over(
        &c,
        &t.frame,
        ChromaKey {
            despill: 0.0,
            ..key()
        },
        [0, 0, 0, 255],
    );
    let with = key_over(
        &c,
        &t.frame,
        ChromaKey {
            despill: 1.0,
            ..key()
        },
        [0, 0, 0, 255],
    );
    assert!(
        green_excess(&with) < green_excess(&without) * 0.5 + 0.001,
        "{} vs {}",
        green_excess(&with),
        green_excess(&without)
    );
}

#[test]
fn light_wrap_pulls_the_background_colour_into_the_edge_only() {
    let Some(gpu) = gpu_for_tests() else { return };
    let c = Compositor::new(gpu, W, H);
    // A plain skin-tone block on a clean screen, no spill, so only the edge can change.
    let mut rgba = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let inside = (60..130).contains(&x) && (20..90).contains(&y);
            rgba.extend_from_slice(if inside {
                &[224, 172, 140, 255]
            } else {
                &[20, 210, 40, 255]
            });
        }
    }
    let f = Frame::new(W, H, rgba, 0);
    let k = ChromaKey {
        color: [20, 210, 40],
        similarity: 0.08,
        smoothness: 0.2,
        ..ChromaKey::GREEN
    };
    let bg = [240u8, 60, 20, 255]; // a warm background
    let off = key_over(&c, &f, k, bg);
    let on = key_over(
        &c,
        &f,
        ChromaKey {
            light_wrap: 1.0,
            wrap_radius: 3,
            ..k
        },
        bg,
    );
    for y in 0..H {
        for x in 0..W {
            let in_core = (64..126).contains(&x) && (24..86).contains(&y);
            let near_edge = (60..130).contains(&x) && (20..90).contains(&y) && !in_core;
            if in_core {
                assert_eq!(off.pixel(x, y), on.pixel(x, y), "core {x},{y}");
            } else if !near_edge {
                assert_eq!(off.pixel(x, y), on.pixel(x, y), "outside {x},{y}");
            }
        }
    }
    // The edge ring is warmer (more red, less green) than without it.
    let (a, b) = (off.pixel(61, 50), on.pixel(61, 50));
    assert!(b[0] > a[0] && b[1] < a[1], "{a:?} -> {b:?}");
}
