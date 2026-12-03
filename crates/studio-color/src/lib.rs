//! Colour science for SnapEye Studio: pure, OS-neutral (builds for wasm32, iOS and Android).
//!
//! Everything works on RGBA8 pictures (encoded sRGB / Rec.709-primaries) or on linear-light
//! `[f32; 3]` triples. The GPU stage in `studio-video` applies a [`Grade`] with the same maths as
//! [`Grade::apply_rgb8`], which is the reference the golden tests compare against.

pub mod cdl;
pub mod chart;
pub mod compare;
pub mod curve;
pub mod gamut;
pub mod lut;
pub mod matcher;
pub mod scopes;
pub mod space;
pub mod stats;
pub mod synth;
pub mod wb;

pub use cdl::{Cdl, Grade};
pub use lut::Lut3d;
pub use matcher::{MatchConfig, MatchSession, MatchState};
pub use space::{delta_e_2000, Mat3};
pub use stats::Stats;

/// A borrowed top-down RGBA8 picture.
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

impl<'a> Picture<'a> {
    pub fn new(width: u32, height: u32, rgba: &'a [u8]) -> Self {
        assert_eq!(
            rgba.len(),
            width as usize * height as usize * 4,
            "a picture is width x height x 4 bytes"
        );
        Picture {
            width,
            height,
            rgba,
        }
    }

    pub fn px(&self, x: u32, y: u32) -> [u8; 3] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2]]
    }
}
