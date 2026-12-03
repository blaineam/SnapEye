//! A straight-alpha RGBA8 picture, top-down.

use crate::model::Color;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Frame {
    pub fn solid(width: u32, height: u32, c: Color) -> Frame {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..width as usize * height as usize {
            rgba.extend_from_slice(&[c.0, c.1, c.2, c.3]);
        }
        Frame {
            width,
            height,
            rgba,
        }
    }

    pub fn px(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// Source-over a colour with extra coverage (0..1) onto pixel (x, y), straight alpha.
    pub fn blend(&mut self, x: i32, y: i32, c: Color, cov: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let a = (c.3 as f32 / 255.0) * cov.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let da = self.rgba[i + 3] as f32 / 255.0;
        let oa = a + da * (1.0 - a);
        for (k, s) in [c.0, c.1, c.2].into_iter().enumerate() {
            let d = self.rgba[i + k] as f32;
            let v = (s as f32 * a + d * da * (1.0 - a)) / oa;
            self.rgba[i + k] = v.round().clamp(0.0, 255.0) as u8;
        }
        self.rgba[i + 3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    /// The alpha channel as a luma picture (the key output: white where the slide has content).
    pub fn alpha_as_luma(&self) -> Frame {
        let mut out = Vec::with_capacity(self.rgba.len());
        for p in self.rgba.as_chunks::<4>().0.iter() {
            out.extend_from_slice(&[p[3], p[3], p[3], 255]);
        }
        Frame {
            width: self.width,
            height: self.height,
            rgba: out,
        }
    }

    /// PNG bytes, for the browser output, the Cast image path and golden files.
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let enc = image::codecs::png::PngEncoder::new(&mut out);
        image::ImageEncoder::write_image(
            enc,
            &self.rgba,
            self.width,
            self.height,
            image::ExtendedColorType::Rgba8,
        )
        .expect("png encode into memory");
        out
    }

    pub fn from_png(bytes: &[u8]) -> Option<Frame> {
        let img = image::load_from_memory(bytes).ok()?.to_rgba8();
        Some(Frame {
            width: img.width(),
            height: img.height(),
            rgba: img.into_raw(),
        })
    }
}
