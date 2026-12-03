//! Webcam support that is the same on every OS: where the overlay goes, how a
//! camera picture is shrunk into it, and a built-in test-pattern "camera" so the
//! whole path can be tested on machines that have no webcam.

use crate::{recording::even, settings::Corner, target::Rect};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraInfo {
    /// What to pass back to open it.
    pub id: String,
    pub name: String,
}

/// Which camera to use.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CameraChoice {
    /// The system's first camera.
    #[default]
    Default,
    /// A camera by (part of) its name.
    Named(String),
    /// The built-in test pattern, for testing without hardware.
    TestPattern,
    /// A video file played as if it were a camera (`file:clip.mp4`). It goes through the same
    /// Media Foundation reading code as a real camera, so a machine without one can still test it.
    File(std::path::PathBuf),
}

impl CameraChoice {
    pub fn parse(s: &str) -> CameraChoice {
        if let Some(path) = s.trim().strip_prefix("file:") {
            return CameraChoice::File(path.trim().into());
        }
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "default" => CameraChoice::Default,
            "test" | "test-pattern" => CameraChoice::TestPattern,
            _ => CameraChoice::Named(s.trim().to_string()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WebcamOptions {
    pub camera: CameraChoice,
    pub corner: Corner,
    /// Overlay width as a fraction of the video width (0.05 to 0.5).
    pub size_fraction: f32,
    /// Flip the overlay left to right, like a mirror.
    pub mirror: bool,
    /// Also save the camera's own picture, at its full resolution, to this file.
    pub separate_file: Option<std::path::PathBuf>,
}

impl Default for WebcamOptions {
    fn default() -> Self {
        Self {
            camera: CameraChoice::Default,
            corner: Corner::BottomRight,
            size_fraction: 0.2,
            mirror: false,
            separate_file: None,
        }
    }
}

/// Space left between the overlay and the edge of the video, as a fraction of the video width.
const MARGIN: f32 = 0.02;

/// Where the webcam overlay sits in a `video_w` x `video_h` picture, keeping the
/// camera's own shape. Even sizes, so encoders are happy, and never off the edge.
pub fn overlay_rect(
    video_w: u32,
    video_h: u32,
    cam_w: u32,
    cam_h: u32,
    corner: Corner,
    fraction: f32,
) -> Rect {
    let fraction = fraction.clamp(0.05, 0.5);
    let w = even((video_w as f32 * fraction).round() as u32).max(2);
    let h = even(((w as f32) * cam_h as f32 / cam_w.max(1) as f32).round() as u32).max(2);
    let (w, h) = (w.min(video_w), h.min(video_h));
    let m = (video_w as f32 * MARGIN).round() as i32;
    let (right, bottom) = (video_w as i32 - w as i32 - m, video_h as i32 - h as i32 - m);
    let (x, y) = match corner {
        Corner::TopLeft => (m, m),
        Corner::TopRight => (right, m),
        Corner::BottomLeft => (m, bottom),
        Corner::BottomRight => (right, bottom),
    };
    Rect::new(x.max(0), y.max(0), w, h)
}

/// Shrink (or stretch) a BGRA picture to `dw` x `dh` by averaging the source pixels each output
/// pixel covers, so thin detail doesn't shimmer. Optionally flipped left to right.
pub fn scale_bgra(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32, mirror: bool) -> Vec<u8> {
    let (sw, sh, dw, dh) = (sw as usize, sh as usize, dw as usize, dh as usize);
    let mut out = vec![0u8; dw * dh * 4];
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src.len() < sw * sh * 4 {
        return out;
    }
    for dy in 0..dh {
        let (y0, y1) = (
            dy * sh / dh,
            ((dy + 1) * sh / dh).max(dy * sh / dh + 1).min(sh),
        );
        for dx in 0..dw {
            let sx = if mirror { dw - 1 - dx } else { dx };
            let (x0, x1) = (
                sx * sw / dw,
                ((sx + 1) * sw / dw).max(sx * sw / dw + 1).min(sw),
            );
            // Sample a few points inside the covered block rather than every pixel: plenty for a
            // thumbnail-sized overlay, and cheap enough to do for every camera frame.
            let step_y = ((y1 - y0) / 4).max(1);
            let step_x = ((x1 - x0) / 4).max(1);
            let (mut acc, mut n) = ([0u32; 4], 0u32);
            let mut y = y0;
            while y < y1 {
                let mut x = x0;
                while x < x1 {
                    let i = (y * sw + x) * 4;
                    for c in 0..4 {
                        acc[c] += u32::from(src[i + c]);
                    }
                    n += 1;
                    x += step_x;
                }
                y += step_y;
            }
            let o = (dy * dw + dx) * 4;
            for c in 0..4 {
                out[o + c] = (acc[c] / n.max(1)) as u8;
            }
        }
    }
    out
}

pub const PATTERN_W: u32 = 1280;
pub const PATTERN_H: u32 = 720;
const BARS: [[u8; 3]; 7] = [
    [235, 235, 235],
    [30, 200, 200],
    [40, 200, 40],
    [200, 40, 200],
    [220, 40, 40],
    [40, 40, 220],
    [120, 120, 120],
];

/// The colour (red, green, blue) of test-pattern bar `i`.
pub fn pattern_bar(i: usize) -> [u8; 3] {
    BARS[i % BARS.len()]
}

/// Rows of the test pattern that hold the colour bars (the rest holds the moving block).
pub const PATTERN_BARS_HEIGHT: u32 = PATTERN_H * 7 / 10;
/// Width of the moving white block, and how far it moves each frame.
pub const PATTERN_BLOCK_W: u32 = PATTERN_W * 12 / 100;
pub const PATTERN_BLOCK_STEP: u32 = 6;

/// One frame of the test pattern (BGRA): seven colour bars across the top 70%, and below them a
/// white block that moves right by 6 px a frame and wraps round.
pub fn test_pattern(frame: u64) -> Vec<u8> {
    let (w, h) = (PATTERN_W as usize, PATTERN_H as usize);
    let mut px = vec![0u8; w * h * 4];
    let bars_h = PATTERN_BARS_HEIGHT as usize;
    let block_x =
        ((frame * u64::from(PATTERN_BLOCK_STEP)) % (PATTERN_W - PATTERN_BLOCK_W) as u64) as usize;
    for y in 0..h {
        for x in 0..w {
            let c = if y < bars_h {
                BARS[x * BARS.len() / w]
            } else if x >= block_x && x < block_x + PATTERN_BLOCK_W as usize {
                [255, 255, 255]
            } else {
                [24, 24, 24]
            };
            let i = (y * w + x) * 4;
            px[i..i + 4].copy_from_slice(&[c[2], c[1], c[0], 255]);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_file_can_stand_in_for_a_camera() {
        assert_eq!(
            CameraChoice::parse("file:C:\\clips\\a.mp4"),
            CameraChoice::File("C:\\clips\\a.mp4".into())
        );
        assert_eq!(
            CameraChoice::parse(" file: x.mp4 "),
            CameraChoice::File("x.mp4".into())
        );
        assert_eq!(
            CameraChoice::parse("File"),
            CameraChoice::Named("File".into())
        );
    }

    #[test]
    fn overlay_sits_in_the_chosen_corner_with_the_cameras_shape() {
        let r = overlay_rect(1920, 1080, 1280, 720, Corner::BottomRight, 0.2);
        assert_eq!((r.width, r.height), (384, 216));
        assert_eq!(
            (r.x, r.y),
            (1498, 826),
            "2% margin from the right and bottom"
        );
        let tl = overlay_rect(1920, 1080, 1280, 720, Corner::TopLeft, 0.2);
        assert_eq!((tl.x, tl.y), (38, 38));
        let tr = overlay_rect(1920, 1080, 1280, 720, Corner::TopRight, 0.2);
        assert_eq!((tr.x, tr.y), (1498, 38));
        let bl = overlay_rect(1920, 1080, 1280, 720, Corner::BottomLeft, 0.2);
        assert_eq!((bl.x, bl.y), (38, 826));
    }

    #[test]
    fn overlay_keeps_a_portrait_camera_portrait_and_stays_inside() {
        let r = overlay_rect(1920, 1080, 720, 1280, Corner::BottomRight, 0.2);
        assert!(r.height > r.width);
        assert!(r.x >= 0 && r.y >= 0);
        assert!(r.x + r.width as i32 <= 1920 && r.y + r.height as i32 <= 1080);
        // Absurd sizes are pulled into range.
        let big = overlay_rect(640, 360, 1280, 720, Corner::TopLeft, 9.0);
        assert_eq!(big.width, 320);
        let tiny = overlay_rect(640, 360, 1280, 720, Corner::TopLeft, 0.0);
        assert_eq!(tiny.width, 32);
    }

    #[test]
    fn scaling_averages_and_mirrors() {
        // 4x2 source: left half red, right half blue.
        let mut src = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                src.extend_from_slice(if x < 2 {
                    &[0, 0, 255, 255]
                } else {
                    &[255, 0, 0, 255]
                });
            }
        }
        let out = scale_bgra(&src, 4, 2, 2, 1, false);
        assert_eq!(&out[0..4], &[0, 0, 255, 255]);
        assert_eq!(&out[4..8], &[255, 0, 0, 255]);
        let flipped = scale_bgra(&src, 4, 2, 2, 1, true);
        assert_eq!(&flipped[0..4], &[255, 0, 0, 255]);
        // Averaging: everything into one pixel gives purple.
        let one = scale_bgra(&src, 4, 2, 1, 1, false);
        assert!((127..=128).contains(&one[0]) && (127..=128).contains(&one[2]));
        // Bad input doesn't panic.
        assert_eq!(scale_bgra(&[], 0, 0, 2, 2, false).len(), 16);
    }

    #[test]
    fn the_test_pattern_has_known_bars_and_a_moving_block() {
        let f0 = test_pattern(0);
        let at = |f: &[u8], x: usize, y: usize| {
            let i = (y * PATTERN_W as usize + x) * 4;
            [f[i + 2], f[i + 1], f[i]]
        };
        let bar_w = PATTERN_W as usize / 7;
        for i in 0..7 {
            assert_eq!(
                at(&f0, i * bar_w + bar_w / 2, 100),
                pattern_bar(i),
                "bar {i}"
            );
        }
        let y = (PATTERN_H - 50) as usize;
        assert_eq!(at(&f0, 10, y), [255, 255, 255], "block starts at the left");
        assert_eq!(at(&f0, 700, y), [24, 24, 24]);
        let f10 = test_pattern(10);
        assert_eq!(at(&f10, 10, y), [24, 24, 24], "block has moved on");
        assert_eq!(at(&f10, 10 + 60, y), [255, 255, 255]);
    }

    #[test]
    fn camera_choice_parses() {
        assert_eq!(CameraChoice::parse("default"), CameraChoice::Default);
        assert_eq!(CameraChoice::parse(" Test "), CameraChoice::TestPattern);
        assert_eq!(
            CameraChoice::parse("Logitech"),
            CameraChoice::Named("Logitech".into())
        );
    }
}
