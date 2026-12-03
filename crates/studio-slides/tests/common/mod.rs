#![allow(dead_code)]
use std::path::PathBuf;
use studio_slides::Frame;

pub fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// Compare with a checked-in PNG. `UPDATE_GOLDEN=1` rewrites it. Tolerates small float
/// differences between CPUs: mean error under 1.0 and under 0.3% of pixels off by more than 40.
pub fn assert_golden(name: &str, f: &Frame) {
    let path = golden_dir().join(format!("{name}.png"));
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, f.to_png()).unwrap();
        return;
    }
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|_| panic!("missing golden {path:?}; run with UPDATE_GOLDEN=1"));
    let g = Frame::from_png(&bytes).expect("golden decodes");
    assert_eq!(
        (g.width, g.height),
        (f.width, f.height),
        "{name}: size differs"
    );
    let (mut sum, mut bad) = (0u64, 0usize);
    for (a, b) in g.rgba.iter().zip(&f.rgba) {
        let d = (*a as i32 - *b as i32).unsigned_abs();
        sum += d as u64;
        if d > 40 {
            bad += 1;
        }
    }
    let n = g.rgba.len() as f64;
    let mean = sum as f64 / n;
    let frac = bad as f64 / n;
    if mean >= 1.0 || frac >= 0.003 {
        let out = std::env::temp_dir().join(format!("{name}.actual.png"));
        std::fs::write(&out, f.to_png()).ok();
        panic!("{name}: differs from golden (mean {mean:.3}, bad {frac:.4}); actual at {out:?}");
    }
}

pub fn ink_bounds(f: &Frame, bg: [u8; 4]) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    let mut any = false;
    for y in 0..f.height {
        for x in 0..f.width {
            if f.px(x, y) != bg {
                any = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    any.then_some((x0, y0, x1, y1))
}
