//! Colour-chart matching: find a ColorChecker-style 24-patch chart in a picture (tolerating
//! rotation and perspective), read its patches, and solve a 3x3 matrix plus per-channel curves
//! that map one reading onto another (a reference camera's reading, or the chart's published
//! values).
//!
//! # Reference values
//!
//! [`CLASSIC_SRGB`] holds the sRGB (D65) renderings of the 24 patches of the "Classic" 24-patch
//! chart as they are widely published in the colour-science literature and by chart makers. They
//! are numeric facts about colours, written here from those public tables, not copied from any
//! software. They are approximations: real charts vary by batch and age, and a printed chart under
//! stage lighting is only an approximation of D65. Matching one camera to another with the same
//! chart does not depend on these values at all; only matching to absolute truth does.

use crate::cdl::{Cdl, Grade};
use crate::curve::{fit_sop, Sop};
use crate::space::{decode_rgb8, delta_e_2000, linear_to_lab, Mat3};
use crate::Picture;

pub const COLS: usize = 6;
pub const ROWS: usize = 4;
pub const PATCHES: usize = COLS * ROWS;

/// Patch names in reading order (left to right, top to bottom).
pub const NAMES: [&str; PATCHES] = [
    "dark skin",
    "light skin",
    "blue sky",
    "foliage",
    "blue flower",
    "bluish green",
    "orange",
    "purplish blue",
    "moderate red",
    "purple",
    "yellow green",
    "orange yellow",
    "blue",
    "green",
    "red",
    "yellow",
    "magenta",
    "cyan",
    "white",
    "neutral 8",
    "neutral 6.5",
    "neutral 5",
    "neutral 3.5",
    "black",
];

pub const CLASSIC_SRGB: [[u8; 3]; PATCHES] = [
    [115, 82, 68],
    [194, 150, 130],
    [98, 122, 157],
    [87, 108, 67],
    [133, 128, 177],
    [103, 189, 170],
    [214, 126, 44],
    [80, 91, 166],
    [193, 90, 99],
    [94, 60, 108],
    [157, 188, 64],
    [224, 163, 46],
    [56, 61, 150],
    [70, 148, 73],
    [175, 54, 60],
    [231, 199, 31],
    [187, 86, 149],
    [8, 133, 161],
    [243, 243, 242],
    [200, 200, 200],
    [160, 160, 160],
    [122, 122, 121],
    [85, 85, 85],
    [52, 52, 52],
];

/// Indices of the six neutral patches, white to black.
pub const NEUTRALS: [usize; 6] = [18, 19, 20, 21, 22, 23];

/// A projective map of the plane.
#[derive(Clone, Copy, Debug)]
pub struct Homography(pub [f64; 9]);

impl Homography {
    /// The map taking each `src[i]` to `dst[i]` (four points each).
    pub fn from_points(src: [[f64; 2]; 4], dst: [[f64; 2]; 4]) -> Option<Homography> {
        let mut a = [[0.0f64; 9]; 8];
        for i in 0..4 {
            let (x, y) = (src[i][0], src[i][1]);
            let (u, v) = (dst[i][0], dst[i][1]);
            a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
            a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
        }
        // Gaussian elimination with partial pivoting.
        for c in 0..8 {
            let p = (c..8).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))?;
            if a[p][c].abs() < 1e-12 {
                return None;
            }
            a.swap(c, p);
            for r in 0..8 {
                if r != c {
                    let f = a[r][c] / a[c][c];
                    for k in c..9 {
                        a[r][k] -= f * a[c][k];
                    }
                }
            }
        }
        let mut h = [0.0; 9];
        for i in 0..8 {
            h[i] = a[i][8] / a[i][i];
        }
        h[8] = 1.0;
        Some(Homography(h))
    }

    pub fn apply(&self, p: [f64; 2]) -> [f64; 2] {
        let h = &self.0;
        let w = h[6] * p[0] + h[7] * p[1] + h[8];
        [
            (h[0] * p[0] + h[1] * p[1] + h[2]) / w,
            (h[3] * p[0] + h[4] * p[1] + h[5]) / w,
        ]
    }

    pub fn inverse(&self) -> Option<Homography> {
        let h = &self.0;
        let det = h[0] * (h[4] * h[8] - h[5] * h[7]) - h[1] * (h[3] * h[8] - h[5] * h[6])
            + h[2] * (h[3] * h[7] - h[4] * h[6]);
        if det.abs() < 1e-18 {
            return None;
        }
        let i = [
            h[4] * h[8] - h[5] * h[7],
            h[2] * h[7] - h[1] * h[8],
            h[1] * h[5] - h[2] * h[4],
            h[5] * h[6] - h[3] * h[8],
            h[0] * h[8] - h[2] * h[6],
            h[2] * h[3] - h[0] * h[5],
            h[3] * h[7] - h[4] * h[6],
            h[1] * h[6] - h[0] * h[7],
            h[0] * h[4] - h[1] * h[3],
        ];
        Some(Homography(i.map(|v| v / det)).normalised())
    }

    fn normalised(self) -> Homography {
        let s = self.0[8];
        if s.abs() < 1e-18 {
            self
        } else {
            Homography(self.0.map(|v| v / s))
        }
    }
}

/// What the locator found.
#[derive(Clone, Debug)]
pub struct ChartReading {
    /// Mean encoded colour of each patch, 0..255 as floats, in reading order.
    pub patches: [[f32; 3]; PATCHES],
    /// Image positions of patch centres 0, 5, 23 and 18 (the four corner patches).
    pub corners: [[f32; 2]; 4],
    /// Mean CIEDE2000 between the reading and [`CLASSIC_SRGB`]: a plausibility score.
    pub mean_de_to_classic: f32,
    /// How far (in pixels) the patch centres sit from a perfect projective grid.
    pub grid_residual_px: f32,
}

struct Comp {
    area: usize,
    centroid: [f64; 2],
    mean: [f32; 3],
    bbox: [u32; 4],
}

/// Find and read a 24-patch chart. `None` if no plausible chart is in the picture.
pub fn locate(pic: Picture<'_>) -> Option<ChartReading> {
    let (w, h) = (pic.width as usize, pic.height as usize);
    if w < 24 || h < 16 {
        return None;
    }
    let at = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        [pic.rgba[i], pic.rgba[i + 1], pic.rgba[i + 2]]
    };
    // Flat mask: neighbours (right and down) within a few levels.
    let mut flat = vec![false; w * h];
    let diff = |a: [u8; 3], b: [u8; 3]| (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let c = at(x, y);
            flat[y * w + x] = diff(c, at(x + 1, y)) <= 5 && diff(c, at(x, y + 1)) <= 5;
        }
    }
    // Erode by one pixel so the blended edge is not part of a patch.
    let mut core = vec![false; w * h];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            core[i] = flat[i] && flat[i - 1] && flat[i + 1] && flat[i - w] && flat[i + w];
        }
    }
    let mut seen = vec![false; w * h];
    let mut comps: Vec<Comp> = Vec::new();
    let mut stack = Vec::new();
    for sy in 0..h {
        for sx in 0..w {
            let si = sy * w + sx;
            if !core[si] || seen[si] {
                continue;
            }
            let seed = at(sx, sy);
            seen[si] = true;
            stack.push((sx, sy));
            let (mut n, mut cx, mut cy) = (0usize, 0.0f64, 0.0f64);
            let mut sum = [0.0f64; 3];
            let mut bb = [sx as u32, sy as u32, sx as u32, sy as u32];
            while let Some((x, y)) = stack.pop() {
                n += 1;
                cx += x as f64;
                cy += y as f64;
                let c = at(x, y);
                for k in 0..3 {
                    sum[k] += f64::from(c[k]);
                }
                bb = [
                    bb[0].min(x as u32),
                    bb[1].min(y as u32),
                    bb[2].max(x as u32),
                    bb[3].max(y as u32),
                ];
                let nb = [
                    (x.wrapping_sub(1), y),
                    (x + 1, y),
                    (x, y.wrapping_sub(1)),
                    (x, y + 1),
                ];
                for (nx, ny) in nb {
                    if nx < w && ny < h {
                        let ni = ny * w + nx;
                        if core[ni] && !seen[ni] && diff(at(nx, ny), seed) <= 10 {
                            seen[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            let nn = n as f64;
            if n >= 20 {
                comps.push(Comp {
                    area: n,
                    centroid: [cx / nn, cy / nn],
                    mean: [
                        (sum[0] / nn) as f32,
                        (sum[1] / nn) as f32,
                        (sum[2] / nn) as f32,
                    ],
                    bbox: bb,
                });
            }
        }
    }
    // Squarish regions only.
    comps.retain(|c| {
        let bw = f64::from(c.bbox[2] - c.bbox[0] + 1);
        let bh = f64::from(c.bbox[3] - c.bbox[1] + 1);
        let fill = c.area as f64 / (bw * bh);
        let ar = bw / bh;
        fill >= 0.4 && (0.25..=4.0).contains(&ar)
    });
    if comps.len() < PATCHES {
        return None;
    }
    comps.sort_by_key(|c| c.area);
    // The 24 consecutive (by area) with the tightest area spread.
    let mut best = (f64::INFINITY, 0usize);
    for i in 0..=comps.len() - PATCHES {
        let ratio = comps[i + PATCHES - 1].area as f64 / comps[i].area as f64;
        if ratio < best.0 {
            best = (ratio, i);
        }
    }
    if best.0 > 6.0 {
        return None;
    }
    let sel: Vec<&Comp> = comps[best.1..best.1 + PATCHES].iter().collect();
    let cents: Vec<[f64; 2]> = sel.iter().map(|c| c.centroid).collect();
    let corners = quad_corners(&cents)?;
    // Corner patches in grid order (0,0), (5,0), (5,3), (0,3); try the four rotations.
    let grid_pts = [[0.0, 0.0], [5.0, 0.0], [5.0, 3.0], [0.0, 3.0]];
    let mut result: Option<(f32, ChartReading)> = None;
    for rot in 0..4 {
        let dst = [
            corners[rot % 4],
            corners[(rot + 1) % 4],
            corners[(rot + 2) % 4],
            corners[(rot + 3) % 4],
        ];
        let Some(hm) = Homography::from_points(grid_pts, dst) else {
            continue;
        };
        let mut patches = [[0.0f32; 3]; PATCHES];
        let mut used = [false; PATCHES];
        let mut resid = 0.0f64;
        let mut ok = true;
        for r in 0..ROWS {
            for c in 0..COLS {
                let p = hm.apply([c as f64, r as f64]);
                let (j, d) = cents
                    .iter()
                    .enumerate()
                    .map(|(j, q)| (j, (q[0] - p[0]).hypot(q[1] - p[1])))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .expect("24 centres");
                let tol = 0.6 * (sel[j].area as f64).sqrt();
                if used[j] || d > tol {
                    ok = false;
                    break;
                }
                used[j] = true;
                resid += d;
                patches[r * COLS + c] = sel[j].mean;
            }
            if !ok {
                break;
            }
        }
        if !ok {
            continue;
        }
        let de = mean_de_to_classic(&patches);
        let reading = ChartReading {
            patches,
            corners: [
                [dst[0][0] as f32, dst[0][1] as f32],
                [dst[1][0] as f32, dst[1][1] as f32],
                [dst[2][0] as f32, dst[2][1] as f32],
                [dst[3][0] as f32, dst[3][1] as f32],
            ],
            mean_de_to_classic: de,
            grid_residual_px: (resid / PATCHES as f64) as f32,
        };
        if result.as_ref().is_none_or(|(s, _)| de < *s) {
            result = Some((de, reading));
        }
    }
    result.map(|(_, r)| r)
}

fn mean_de_to_classic(p: &[[f32; 3]; PATCHES]) -> f32 {
    let mut sum = 0.0;
    for i in 0..PATCHES {
        let m = [
            p[i][0].round().clamp(0.0, 255.0) as u8,
            p[i][1].round().clamp(0.0, 255.0) as u8,
            p[i][2].round().clamp(0.0, 255.0) as u8,
        ];
        sum += crate::space::delta_e_rgb8(m, CLASSIC_SRGB[i]);
    }
    sum / PATCHES as f32
}

/// The four points (clockwise on screen, y down) of the largest quadrilateral on the hull.
fn quad_corners(pts: &[[f64; 2]]) -> Option<[[f64; 2]; 4]> {
    let hull = convex_hull(pts);
    if hull.len() < 4 {
        return None;
    }
    let n = hull.len();
    let area = |a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]| {
        0.5 * ((a[0] * b[1] - b[0] * a[1])
            + (b[0] * c[1] - c[0] * b[1])
            + (c[0] * d[1] - d[0] * c[1])
            + (d[0] * a[1] - a[0] * d[1]))
            .abs()
    };
    let mut best = (0.0, [0, 1, 2, 3]);
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                for l in k + 1..n {
                    let a = area(hull[i], hull[j], hull[k], hull[l]);
                    if a > best.0 {
                        best = (a, [i, j, k, l]);
                    }
                }
            }
        }
    }
    let mut q = best.1.map(|i| hull[i]);
    // Hull is in counter-clockwise (y up) order; with y down that reads clockwise on screen.
    // Start at the corner nearest the top-left so rotation 0 is an upright chart.
    let start = (0..4)
        .min_by(|&a, &b| (q[a][0] + q[a][1]).total_cmp(&(q[b][0] + q[b][1])))
        .unwrap_or(0);
    q.rotate_left(start);
    Some(q)
}

fn convex_hull(pts: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut p: Vec<[f64; 2]> = pts.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0.0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0.0 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// The result of a chart solve.
#[derive(Clone, Debug)]
pub struct ChartSolution {
    pub grade: Grade,
    pub mean_de_before: f32,
    pub mean_de_after: f32,
    pub max_de_after: f32,
}

fn lin(p: [f32; 3]) -> [f32; 3] {
    decode_rgb8([
        p[0].round().clamp(0.0, 255.0) as u8,
        p[1].round().clamp(0.0, 255.0) as u8,
        p[2].round().clamp(0.0, 255.0) as u8,
    ])
}

fn eval(grade: &Grade, measured: &[[f32; 3]; PATCHES], target: &[[f32; 3]; PATCHES]) -> (f32, f32) {
    let (mut sum, mut max) = (0.0f32, 0.0f32);
    for i in 0..PATCHES {
        let o = grade.apply_linear(measured[i]);
        let d = delta_e_2000(linear_to_lab(o), linear_to_lab(target[i]));
        sum += d;
        max = max.max(d);
    }
    (sum / PATCHES as f32, max)
}

/// Solve the grade that maps `measured` (encoded 0..255 readings of one camera) onto `target`
/// (another camera's reading, or [`CLASSIC_SRGB`] as floats). Considers a matrix alone and a
/// matrix followed by per-channel slope/offset/power fitted to the neutral ramp, and keeps the
/// one with the lower mean CIEDE2000 over all patches.
pub fn solve(measured: &[[f32; 3]; PATCHES], target: &[[f32; 3]; PATCHES]) -> ChartSolution {
    let m: Vec<[f32; 3]> = measured.iter().map(|p| lin(*p)).collect();
    let t: Vec<[f32; 3]> = target.iter().map(|p| lin(*p)).collect();
    let (mut ma, mut ta) = ([[0.0f32; 3]; PATCHES], [[0.0f32; 3]; PATCHES]);
    ma.copy_from_slice(&m);
    ta.copy_from_slice(&t);
    let before = eval(&Grade::identity(), &ma, &ta).0;

    let matrix = solve_matrix(&ma, &ta);
    let g_matrix = Grade {
        matrix,
        cdl: Cdl::IDENTITY,
        lut: None,
    };
    // Curves on the neutral ramp after the matrix.
    let mut cdl = Cdl::IDENTITY;
    for k in 0..3 {
        let xs: Vec<f32> = NEUTRALS
            .iter()
            .map(|&i| matrix.apply(ma[i])[k].max(0.0))
            .collect();
        let ys: Vec<f32> = NEUTRALS.iter().map(|&i| ta[i][k]).collect();
        let Sop {
            slope,
            offset,
            power,
        } = fit_sop(&xs, &ys);
        cdl.slope[k] = slope;
        cdl.offset[k] = offset;
        cdl.power[k] = power;
    }
    let g_curves = Grade {
        matrix,
        cdl,
        lut: None,
    };
    let (ea, eb) = (eval(&g_matrix, &ma, &ta), eval(&g_curves, &ma, &ta));
    let (grade, (mean, max)) = if eb.0 < ea.0 {
        (g_curves, eb)
    } else {
        (g_matrix, ea)
    };
    ChartSolution {
        grade,
        mean_de_before: before,
        mean_de_after: mean,
        max_de_after: max,
    }
}

/// Least-squares 3x3 matrix with a little ridge toward identity so a noisy chart cannot produce
/// an extreme matrix.
pub fn solve_matrix(m: &[[f32; 3]; PATCHES], t: &[[f32; 3]; PATCHES]) -> Mat3 {
    let lambda = 1e-3f64;
    let mut a = [[0.0f64; 3]; 3]; // sum m m^T + lambda I
    let mut b = [[0.0f64; 3]; 3]; // sum t m^T + lambda I
    for i in 0..PATCHES {
        for r in 0..3 {
            for c in 0..3 {
                a[r][c] += f64::from(m[i][r]) * f64::from(m[i][c]);
                b[r][c] += f64::from(t[i][r]) * f64::from(m[i][c]);
            }
        }
    }
    for r in 0..3 {
        a[r][r] += lambda;
        b[r][r] += lambda;
    }
    let am = Mat3(a.map(|r| r.map(|v| v as f32)));
    let bm = Mat3(b.map(|r| r.map(|v| v as f32)));
    // Use f64 inversion for accuracy on near-singular sums.
    let inv = invert64(a).map(|r| r.map(|v| v as f32));
    let _ = am;
    bm.mul(&Mat3(inv))
}

fn invert64(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let d = if det.abs() < 1e-30 { 1e-30 } else { det };
    [
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) / d,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) / d,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) / d,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) / d,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) / d,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) / d,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) / d,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) / d,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) / d,
        ],
    ]
}

/// The published values as floats, for use as a solve target.
pub fn classic_as_target() -> [[f32; 3]; PATCHES] {
    let mut t = [[0.0f32; 3]; PATCHES];
    for i in 0..PATCHES {
        t[i] = CLASSIC_SRGB[i].map(f32::from);
    }
    t
}
