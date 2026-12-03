//! Pictures for comparing two cameras: side by side, a movable split, and an amplified difference.
//! Pure functions over [`Picture`]s of the same size; the Studio window just draws the result.

use crate::{space::delta_e_rgb8, Picture};

fn same(a: &Picture<'_>, b: &Picture<'_>) {
    assert_eq!(
        (a.width, a.height),
        (b.width, b.height),
        "same-size pictures"
    );
}

/// `a` on the left, `b` on the right, a one-pixel divider between them.
pub fn side_by_side(a: Picture<'_>, b: Picture<'_>) -> (u32, u32, Vec<u8>) {
    same(&a, &b);
    let (w, h) = (a.width as usize * 2 + 1, a.height as usize);
    let mut o = vec![255u8; w * h * 4];
    for y in 0..h {
        let aw = a.width as usize;
        o[y * w * 4..(y * w + aw) * 4].copy_from_slice(&a.rgba[y * aw * 4..(y + 1) * aw * 4]);
        o[(y * w + aw + 1) * 4..(y + 1) * w * 4]
            .copy_from_slice(&b.rgba[y * aw * 4..(y + 1) * aw * 4]);
    }
    (w as u32, h as u32, o)
}

/// `a` left of column `at` (0..=width), `b` right of it, with a divider line at `at`.
pub fn split(a: Picture<'_>, b: Picture<'_>, at: u32) -> Vec<u8> {
    same(&a, &b);
    let at = at.min(a.width) as usize;
    let mut o = a.rgba.to_vec();
    let w = a.width as usize;
    for y in 0..a.height as usize {
        let (from, to) = ((y * w + at) * 4, (y + 1) * w * 4);
        o[from..to].copy_from_slice(&b.rgba[from..to]);
        if at < w {
            o[(y * w + at) * 4..(y * w + at) * 4 + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    o
}

/// Per-pixel CIEDE2000 difference as a grey picture: `gain` grey levels per unit of delta E, so a
/// difference of 1 (just visible) at gain 40 is mid-dark and 6 or more is white.
pub fn difference(a: Picture<'_>, b: Picture<'_>, gain: f32) -> Vec<u8> {
    same(&a, &b);
    let mut o = vec![255u8; a.rgba.len()];
    for y in 0..a.height {
        for x in 0..a.width {
            let d = delta_e_rgb8(a.px(x, y), b.px(x, y));
            let g = (d * gain).clamp(0.0, 255.0) as u8;
            let i = (y as usize * a.width as usize + x as usize) * 4;
            o[i..i + 3].copy_from_slice(&[g, g, g]);
        }
    }
    o
}

/// Mean and 95th-percentile CIEDE2000 between two pictures: the numbers shown beside the compare view.
pub fn difference_stats(a: Picture<'_>, b: Picture<'_>) -> (f32, f32) {
    same(&a, &b);
    let mut v: Vec<f32> = (0..a.height)
        .flat_map(|y| (0..a.width).map(move |x| (x, y)))
        .map(|(x, y)| delta_e_rgb8(a.px(x, y), b.px(x, y)))
        .collect();
    if v.is_empty() {
        return (0.0, 0.0);
    }
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    v.sort_by(|p, q| p.total_cmp(q));
    (mean, v[((v.len() - 1) as f32 * 0.95) as usize])
}
