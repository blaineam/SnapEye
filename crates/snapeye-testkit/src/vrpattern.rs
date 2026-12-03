//! The test picture the fake `openvr_api.dll` serves for each eye, and the same
//! picture as the tests expect to find it. One definition, used by both sides.
//!
//! Each eye image is `WIDTH` x `HEIGHT` with a black hidden-area frame all round
//! (what a real headset's mesh hides). Inside it: a solid base colour that
//! differs per eye, a green marker block in the top-left (left eye) or top-right
//! (right eye) of the visible area, and a white square sweeping left to right,
//! one step per frame at 90 frames a second, along the middle.

use snapeye_core::vr::Eye;

pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 720;
/// Hidden-area depth on the left and right, and on the top and bottom, in pixels.
pub const HIDDEN_X: u32 = 32;
pub const HIDDEN_Y: u32 = 36;
/// The size of the visible picture the app should output after cropping.
pub const VISIBLE_W: u32 = WIDTH - 2 * HIDDEN_X;
pub const VISIBLE_H: u32 = HEIGHT - 2 * HIDDEN_Y;
/// The compositor's frame rate in the fake.
pub const FPS: u32 = 90;
pub const SQUARE: u32 = 48;
pub const STEP: u32 = 8;
pub const MARKER: u32 = 24;
pub const MARKER_COLOUR: [u8; 3] = [0, 200, 0];
pub const WHITE: [u8; 3] = [255, 255, 255];

pub fn base_colour(eye: Eye) -> [u8; 3] {
    match eye {
        Eye::Left => [190, 30, 30],
        Eye::Right => [30, 30, 190],
    }
}

/// Left edge of the white square, in visible-picture pixels, on frame `frame`.
pub fn square_x(frame: u64) -> u32 {
    ((frame * u64::from(STEP)) % u64::from(VISIBLE_W - SQUARE)) as u32
}

/// Where the marker block starts (visible-picture pixels).
pub fn marker_x(eye: Eye) -> u32 {
    match eye {
        Eye::Left => 0,
        Eye::Right => VISIBLE_W - MARKER,
    }
}

/// The colour of one pixel of the *visible* picture (after the hidden frame is cropped away).
pub fn visible_pixel(eye: Eye, frame: u64, x: u32, y: u32) -> [u8; 3] {
    let sx = square_x(frame);
    let (sy0, sy1) = (VISIBLE_H / 2 - SQUARE / 2, VISIBLE_H / 2 + SQUARE / 2);
    if (sx..sx + SQUARE).contains(&x) && (sy0..sy1).contains(&y) {
        return WHITE;
    }
    let mx = marker_x(eye);
    if (mx..mx + MARKER).contains(&x) && y < MARKER {
        return MARKER_COLOUR;
    }
    base_colour(eye)
}

/// The full eye image as RGBA bytes, hidden frame included.
pub fn render_rgba(eye: Eye, frame: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let inside = (HIDDEN_X..WIDTH - HIDDEN_X).contains(&x)
                && (HIDDEN_Y..HEIGHT - HIDDEN_Y).contains(&y);
            let c = if inside {
                visible_pixel(eye, frame, x - HIDDEN_X, y - HIDDEN_Y)
            } else {
                [0, 0, 0]
            };
            out.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    out
}

/// The hidden-area mesh the fake reports: a rectangular frame, as triangles in 0..1 coordinates.
pub fn hidden_mesh() -> Vec<(f32, f32)> {
    let (x0, x1) = (
        HIDDEN_X as f32 / WIDTH as f32,
        1.0 - HIDDEN_X as f32 / WIDTH as f32,
    );
    let (y0, y1) = (
        HIDDEN_Y as f32 / HEIGHT as f32,
        1.0 - HIDDEN_Y as f32 / HEIGHT as f32,
    );
    let quad = |a: (f32, f32), b, c, d| vec![a, b, c, a, c, d];
    let mut v = Vec::new();
    v.extend(quad((0.0, 0.0), (1.0, 0.0), (1.0, y0), (0.0, y0)));
    v.extend(quad((0.0, y1), (1.0, y1), (1.0, 1.0), (0.0, 1.0)));
    v.extend(quad((0.0, y0), (x0, y0), (x0, y1), (0.0, y1)));
    v.extend(quad((x1, y0), (1.0, y0), (1.0, y1), (x1, y1)));
    v
}

/// The expected visible picture's RGB bytes for one eye and frame, row by row.
pub fn expected_visible_rgb(eye: Eye, frame: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity((VISIBLE_W * VISIBLE_H * 3) as usize);
    for y in 0..VISIBLE_H {
        for x in 0..VISIBLE_W {
            out.extend_from_slice(&visible_pixel(eye, frame, x, y));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapeye_core::vr::{crop_rect, insets_from_hidden_mesh};

    #[test]
    fn eyes_differ_in_base_colour_and_marker() {
        assert_ne!(base_colour(Eye::Left), base_colour(Eye::Right));
        assert_eq!(
            visible_pixel(Eye::Left, 0, 0, 0),
            MARKER_COLOUR,
            "left marker is top-left"
        );
        assert_eq!(
            visible_pixel(Eye::Right, 0, 0, 0),
            base_colour(Eye::Right),
            "right has none there"
        );
        assert_eq!(
            visible_pixel(Eye::Right, 0, VISIBLE_W - 1, 0),
            MARKER_COLOUR
        );
    }

    #[test]
    fn the_square_moves_and_wraps() {
        assert_eq!(square_x(0), 0);
        assert_eq!(square_x(1), STEP);
        assert!(square_x(1000) < VISIBLE_W - SQUARE);
        assert_ne!(
            expected_visible_rgb(Eye::Left, 0),
            expected_visible_rgb(Eye::Left, 1)
        );
    }

    #[test]
    fn the_hidden_mesh_crops_to_exactly_the_visible_picture() {
        let insets = insets_from_hidden_mesh(&hidden_mesh());
        let r = crop_rect(WIDTH, HEIGHT, insets);
        assert_eq!(
            (r.x, r.y, r.width, r.height),
            (
                HIDDEN_X as i32,
                HIDDEN_Y as i32,
                VISIBLE_W,
                VISIBLE_H
            )
        );
    }

    #[test]
    fn full_image_has_a_black_frame() {
        let img = render_rgba(Eye::Left, 0);
        assert_eq!(&img[0..4], &[0, 0, 0, 255]);
        let i = ((HIDDEN_Y * WIDTH + HIDDEN_X) * 4) as usize;
        assert_eq!(&img[i..i + 3], &MARKER_COLOUR);
    }
}
