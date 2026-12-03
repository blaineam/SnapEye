//! VR per-eye capture: which eye, how a headset's hidden-area mesh turns into
//! a crop, and how output files for each eye are named. Pure maths with no
//! OpenVR in it, so every platform tests it.

use crate::target::Rect;
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
};

/// One eye of a headset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Eye {
    Left,
    Right,
}

impl Eye {
    /// OpenVR's `EVREye`: `Eye_Left` is 0 and `Eye_Right` is 1.
    pub fn openvr_index(self) -> u32 {
        match self {
            Eye::Left => 0,
            Eye::Right => 1,
        }
    }

    pub fn from_openvr_index(i: u32) -> Option<Eye> {
        match i {
            0 => Some(Eye::Left),
            1 => Some(Eye::Right),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Eye::Left => "left",
            Eye::Right => "right",
        }
    }
}

impl fmt::Display for Eye {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What the user asked for with `--vr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VrSelection {
    Left,
    Right,
    Both,
}

impl VrSelection {
    /// The eyes to capture, left first.
    pub fn eyes(self) -> Vec<Eye> {
        match self {
            VrSelection::Left => vec![Eye::Left],
            VrSelection::Right => vec![Eye::Right],
            VrSelection::Both => vec![Eye::Left, Eye::Right],
        }
    }
}

impl FromStr for VrSelection {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" | "l" => Ok(VrSelection::Left),
            "right" | "r" => Ok(VrSelection::Right),
            "both" => Ok(VrSelection::Both),
            other => Err(format!("expected left, right or both, got {other:?}")),
        }
    }
}

/// Whether SteamVR can be captured right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VrStatus {
    /// The compositor is up; the headset name is shown to the user.
    Ready { headset: String },
    /// Not capturable, with a sentence the user can act on.
    Unavailable(String),
}

impl VrStatus {
    pub fn is_ready(&self) -> bool {
        matches!(self, VrStatus::Ready { .. })
    }
}

/// `clip.mp4` for `Left` becomes `clip-left-eye.mp4`; used when both eyes are
/// captured so the two files can't overwrite each other.
pub fn eye_path(base: &Path, eye: Eye) -> PathBuf {
    let stem = base
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "vr".into());
    let name = match base.extension() {
        Some(ext) => format!("{stem}-{eye}-eye.{}", ext.to_string_lossy()),
        None => format!("{stem}-{eye}-eye"),
    };
    base.with_file_name(name)
}

/// How much of each side of the eye image is the headset's hidden area (black,
/// never seen through the lens), as a fraction of the image's width or height.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Insets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Insets {
    pub const NONE: Insets = Insets {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };
}

/// The visible part of an image of `width` x `height` pixels once `insets` are
/// removed. Always inside the image, never empty, and with even sides (H.264
/// needs that); a degenerate inset falls back to the whole image.
pub fn crop_rect(width: u32, height: u32, insets: Insets) -> Rect {
    let whole = Rect::new(0, 0, width, height);
    let clamp = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 0.9)
        } else {
            0.0
        }
    };
    let x0 = (clamp(insets.left) * width as f32).round() as u32;
    let x1 = width - (clamp(insets.right) * width as f32).round() as u32;
    let y0 = (clamp(insets.top) * height as f32).round() as u32;
    let y1 = height - (clamp(insets.bottom) * height as f32).round() as u32;
    if x1 <= x0 || y1 <= y0 {
        return whole;
    }
    // Even size, keeping the left/top edge where it is.
    let (w, h) = ((x1 - x0) & !1, (y1 - y0) & !1);
    if w < 2 || h < 2 {
        return whole;
    }
    Rect::new(x0 as i32, y0 as i32, w, h)
}

type P = (f32, f32);

/// The part of the line `coord == c` (along `axis`: 0 = a horizontal line at
/// y = c, 1 = a vertical line at x = c) that lies inside triangle `t`, as an
/// interval along the line.
fn line_in_triangle(t: &[P; 3], axis: usize, c: f32) -> Option<(f32, f32)> {
    let pick = |p: P| if axis == 0 { (p.0, p.1) } else { (p.1, p.0) };
    let mut hits: Vec<f32> = Vec::new();
    for i in 0..3 {
        let (a_along, a_across) = pick(t[i]);
        let (b_along, b_across) = pick(t[(i + 1) % 3]);
        let (lo, hi) = (a_across.min(b_across), a_across.max(b_across));
        if c < lo || c > hi {
            continue;
        }
        if (b_across - a_across).abs() < f32::EPSILON {
            hits.push(a_along);
            hits.push(b_along);
        } else {
            let f = (c - a_across) / (b_across - a_across);
            hits.push(a_along + f * (b_along - a_along));
        }
    }
    let lo = hits.iter().cloned().fold(f32::INFINITY, f32::min);
    let hi = hits.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    (lo <= hi).then_some((lo, hi))
}

/// How deep the hidden area reaches in from `start` (0.0 or 1.0) along the
/// middle line of the image, measured from the hidden-area triangles.
fn depth_from(tris: &[[P; 3]], axis: usize, from_far_end: bool) -> f32 {
    let mut spans: Vec<(f32, f32)> = tris
        .iter()
        .filter_map(|t| line_in_triangle(t, axis, 0.5))
        .collect();
    if from_far_end {
        spans = spans.into_iter().map(|(a, b)| (1.0 - b, 1.0 - a)).collect();
    }
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Grow the covered stretch from the edge for as long as spans keep touching it.
    let mut reach = 0.0f32;
    for (a, b) in spans {
        if a > reach + 0.002 {
            break;
        }
        reach = reach.max(b);
    }
    reach.clamp(0.0, 1.0)
}

/// Work out each side's hidden depth from a headset's hidden-area mesh: a list
/// of triangles, three points each, in 0..1 coordinates of the eye image (what
/// `IVRSystem::GetHiddenAreaMesh` returns). Depth is measured along the middle
/// of each side, so a lens-shaped mesh whose corners reach further in still
/// leaves the whole visible middle in the picture (the corners stay dark).
pub fn insets_from_hidden_mesh(vertices: &[(f32, f32)]) -> Insets {
    let tris: Vec<[P; 3]> = vertices.as_chunks::<3>().0.to_vec();
    if tris.is_empty() {
        return Insets::NONE;
    }
    Insets {
        left: depth_from(&tris, 0, false),
        right: depth_from(&tris, 0, true),
        top: depth_from(&tris, 1, false),
        bottom: depth_from(&tris, 1, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rectangular frame of hidden area as eight triangles (four quads).
    fn frame(l: f32, t: f32, r: f32, b: f32) -> Vec<P> {
        let (x0, y0, x1, y1) = (l, t, 1.0 - r, 1.0 - b);
        let quad = |a: P, b: P, c: P, d: P| vec![a, b, c, a, c, d];
        let mut v = Vec::new();
        v.extend(quad((0.0, 0.0), (1.0, 0.0), (1.0, y0), (0.0, y0))); // top
        v.extend(quad((0.0, y1), (1.0, y1), (1.0, 1.0), (0.0, 1.0))); // bottom
        v.extend(quad((0.0, y0), (x0, y0), (x0, y1), (0.0, y1))); // left
        v.extend(quad((x1, y0), (1.0, y0), (1.0, y1), (x1, y1))); // right
        v
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.005
    }

    #[test]
    fn eye_indexes_match_openvr() {
        assert_eq!(Eye::Left.openvr_index(), 0);
        assert_eq!(Eye::Right.openvr_index(), 1);
        for e in [Eye::Left, Eye::Right] {
            assert_eq!(Eye::from_openvr_index(e.openvr_index()), Some(e));
        }
        assert_eq!(Eye::from_openvr_index(2), None);
    }

    #[test]
    fn selection_parses_and_orders_left_first() {
        assert_eq!("left".parse(), Ok(VrSelection::Left));
        assert_eq!(" RIGHT ".parse(), Ok(VrSelection::Right));
        assert_eq!("both".parse(), Ok(VrSelection::Both));
        assert!("middle".parse::<VrSelection>().is_err());
        assert_eq!(VrSelection::Both.eyes(), vec![Eye::Left, Eye::Right]);
        assert_eq!(VrSelection::Right.eyes(), vec![Eye::Right]);
        assert_eq!(VrSelection::Left.eyes(), vec![Eye::Left]);
    }

    #[test]
    fn eye_paths_never_collide() {
        let base = Path::new("C:/v/clip.mp4");
        let (l, r) = (eye_path(base, Eye::Left), eye_path(base, Eye::Right));
        assert_ne!(l, r);
        assert!(l.to_string_lossy().ends_with("clip-left-eye.mp4"));
        assert!(r.to_string_lossy().ends_with("clip-right-eye.mp4"));
        assert_eq!(
            eye_path(Path::new("shot"), Eye::Left),
            Path::new("shot-left-eye")
        );
    }

    #[test]
    fn crop_without_insets_is_the_whole_image() {
        assert_eq!(
            crop_rect(2016, 2240, Insets::NONE),
            Rect::new(0, 0, 2016, 2240)
        );
    }

    #[test]
    fn crop_removes_insets_and_stays_even() {
        let r = crop_rect(
            1000,
            1000,
            Insets {
                left: 0.1,
                top: 0.05,
                right: 0.1,
                bottom: 0.05,
            },
        );
        assert_eq!(r, Rect::new(100, 50, 800, 900));
        // Odd result sizes round down to even without moving the origin.
        let r = crop_rect(
            101,
            101,
            Insets {
                left: 0.1,
                ..Insets::NONE
            },
        );
        assert_eq!((r.x, r.width % 2, r.height % 2), (10, 0, 0));
        assert!(r.x as u32 + r.width <= 101 && r.height <= 101);
    }

    #[test]
    fn crop_survives_nonsense() {
        let whole = Rect::new(0, 0, 640, 480);
        let bad = Insets {
            left: f32::NAN,
            top: -1.0,
            right: f32::INFINITY,
            bottom: 5.0,
        };
        let r = crop_rect(640, 480, bad);
        assert!(r.width >= 2 && r.height >= 2);
        assert!(r.intersect(&whole) == Some(r));
        // Insets that meet in the middle fall back to the whole image.
        let meet = Insets {
            left: 0.9,
            right: 0.9,
            ..Insets::NONE
        };
        assert_eq!(crop_rect(640, 480, meet), whole);
    }

    #[test]
    fn no_mesh_means_no_crop() {
        assert_eq!(insets_from_hidden_mesh(&[]), Insets::NONE);
        // A stray point or two is not a triangle.
        assert_eq!(insets_from_hidden_mesh(&[(0.1, 0.1)]), Insets::NONE);
    }

    #[test]
    fn rectangular_frame_gives_its_exact_insets() {
        let i = insets_from_hidden_mesh(&frame(0.08, 0.06, 0.08, 0.06));
        assert!(close(i.left, 0.08), "{i:?}");
        assert!(close(i.right, 0.08), "{i:?}");
        assert!(close(i.top, 0.06), "{i:?}");
        assert!(close(i.bottom, 0.06), "{i:?}");
    }

    #[test]
    fn insets_are_per_side() {
        let i = insets_from_hidden_mesh(&frame(0.20, 0.0, 0.05, 0.10));
        assert!(close(i.left, 0.20) && close(i.right, 0.05), "{i:?}");
        assert!(close(i.top, 0.0) && close(i.bottom, 0.10), "{i:?}");
    }

    #[test]
    fn lens_shaped_corners_do_not_eat_the_middle() {
        // Mid-edge depth 0.05, but a corner triangle reaching 0.3 in.
        let mut v = frame(0.05, 0.05, 0.05, 0.05);
        v.extend([(0.0, 0.0), (0.3, 0.0), (0.0, 0.3)]);
        let i = insets_from_hidden_mesh(&v);
        assert!(close(i.left, 0.05) && close(i.top, 0.05), "{i:?}");
    }

    #[test]
    fn left_and_right_depths_are_not_swapped() {
        let i = insets_from_hidden_mesh(&frame(0.12, 0.0, 0.02, 0.0));
        assert!(i.left > i.right, "{i:?}");
    }
}
