//! Decode a PNG (what the desktop portal and `grim` hand back) into a [`Frame`].

use snapeye_core::{Error, Frame, PixelFormat, Result};

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn decode_png(bytes: &[u8]) -> Result<Frame> {
    let bad = |e: png::DecodingError| Error::Backend(format!("could not read the screenshot: {e}"));
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(bad)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| Error::Backend("the screenshot is too large to read".into()))?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).map_err(bad)?;
    let (w, h) = (info.width as usize, info.height as usize);
    let channels = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => {
            return Err(Error::Backend("unexpected palette screenshot".into()))
        }
    };
    let mut data = Vec::with_capacity(w * h * 4);
    for row in buf.chunks_exact(info.line_size).take(h) {
        for px in row.chunks_exact(channels).take(w) {
            let (r, g, b, a) = match channels {
                4 => (px[0], px[1], px[2], px[3]),
                3 => (px[0], px[1], px[2], 255),
                2 => (px[0], px[0], px[0], px[1]),
                _ => (px[0], px[0], px[0], 255),
            };
            data.extend_from_slice(&[b, g, r, a]);
        }
    }
    Ok(Frame {
        width: info.width,
        height: info.height,
        format: PixelFormat::Bgra8,
        stride: w * 4,
        data,
        pts_us: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(w: u32, h: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(color);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(data).unwrap();
        out
    }

    #[test]
    fn rgb_becomes_bgra() {
        let png = encode(2, 1, png::ColorType::Rgb, &[10, 20, 30, 1, 2, 3]);
        let f = decode_png(&png).unwrap();
        assert_eq!((f.width, f.height, f.stride), (2, 1, 8));
        assert_eq!(f.data, vec![30, 20, 10, 255, 3, 2, 1, 255]);
    }

    #[test]
    fn rgba_keeps_alpha_and_gray_expands() {
        let f = decode_png(&encode(1, 1, png::ColorType::Rgba, &[1, 2, 3, 4])).unwrap();
        assert_eq!(f.data, vec![3, 2, 1, 4]);
        let g = decode_png(&encode(1, 1, png::ColorType::Grayscale, &[7])).unwrap();
        assert_eq!(g.data, vec![7, 7, 7, 255]);
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(decode_png(b"not a png").is_err());
    }
}
