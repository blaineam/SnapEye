//! Motion backgrounds: GIF and APNG decoding, looping, the show advancing the picture with time, and
//! the layers controls. The animations are generated here.
use std::sync::Arc;
use studio_slides::motion::*;
use studio_slides::output::effective_slide;
use studio_slides::render::render_slide;
use studio_slides::show::*;
use studio_slides::*;

fn colour_frame(c: [u8; 4]) -> image::Frame {
    let mut img = image::RgbaImage::new(16, 9);
    for p in img.pixels_mut() {
        *p = image::Rgba(c);
    }
    image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(100, 1))
}

fn gif(colors: &[[u8; 4]]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = image::codecs::gif::GifEncoder::new(&mut out);
        enc.set_repeat(image::codecs::gif::Repeat::Infinite)
            .unwrap();
        for c in colors {
            enc.encode_frame(colour_frame(*c)).unwrap();
        }
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let mut body = ty.to_vec();
    body.extend(data);
    out.extend(&body);
    out.extend(crc32(&body).to_be_bytes());
}

/// An animated PNG: each frame is a normal PNG's compressed data, repackaged as fdAT chunks.
fn apng(colors: &[[u8; 3]]) -> Vec<u8> {
    let png_of = |c: [u8; 3]| {
        let mut img = image::RgbImage::new(16, 9);
        for p in img.pixels_mut() {
            *p = image::Rgb(c);
        }
        let mut v = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png)
            .unwrap();
        v
    };
    let idat_of = |png: &[u8]| {
        let mut at = 8;
        let mut data = Vec::new();
        while at + 8 <= png.len() {
            let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
            if &png[at + 4..at + 8] == b"IDAT" {
                data.extend(&png[at + 8..at + 8 + len]);
            }
            at += 12 + len;
        }
        data
    };
    let first = png_of(colors[0]);
    let mut out = first[..8].to_vec();
    let ihdr_len = u32::from_be_bytes(first[8..12].try_into().unwrap()) as usize;
    out.extend(&first[8..8 + 12 + ihdr_len]);
    let mut actl = Vec::new();
    actl.extend((colors.len() as u32).to_be_bytes());
    actl.extend(0u32.to_be_bytes()); // loop forever
    chunk(&mut out, b"acTL", &actl);
    let mut seq = 0u32;
    for (i, c) in colors.iter().enumerate() {
        let mut fctl = Vec::new();
        fctl.extend(seq.to_be_bytes());
        seq += 1;
        fctl.extend(16u32.to_be_bytes());
        fctl.extend(9u32.to_be_bytes());
        fctl.extend(0u32.to_be_bytes());
        fctl.extend(0u32.to_be_bytes());
        fctl.extend(100u16.to_be_bytes()); // delay 100/1000 s
        fctl.extend(1000u16.to_be_bytes());
        fctl.push(0);
        fctl.push(0);
        chunk(&mut out, b"fcTL", &fctl);
        let data = idat_of(&png_of(*c));
        if i == 0 {
            chunk(&mut out, b"IDAT", &data);
        } else {
            let mut fd = seq.to_be_bytes().to_vec();
            seq += 1;
            fd.extend(data);
            chunk(&mut out, b"fdAT", &fd);
        }
    }
    chunk(&mut out, b"IEND", &[]);
    out
}

fn px(f: &Frame) -> [u8; 3] {
    let p = f.px(2, 2);
    [p[0], p[1], p[2]]
}

#[test]
fn gif_decodes_with_delays_and_loops() {
    let clip = decode_animation(&gif(&[
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
    ]))
    .unwrap();
    assert_eq!(clip.len(), 3);
    assert_eq!(clip.duration_ms(), 300);
    let at = |ms| clip.frame_at(ms).map(|f| px(&f)).unwrap();
    assert_eq!(at(0), [255, 0, 0]);
    assert_eq!(at(150), [0, 255, 0]);
    assert_eq!(at(250), [0, 0, 255]);
    assert_eq!(at(310), [255, 0, 0], "loops");
    assert_eq!(at(1_000_050), [0, 255, 0], "and keeps looping");
}

#[test]
fn apng_decodes_too_and_stills_and_videos_are_refused_plainly() {
    let clip = decode_animation(&apng(&[[200, 0, 0], [0, 0, 200]])).unwrap();
    assert_eq!(clip.len(), 2);
    assert_eq!(px(&clip.frame_at(0).unwrap()), [200, 0, 0]);
    assert_eq!(px(&clip.frame_at(120).unwrap()), [0, 0, 200]);
    // a still PNG is an image background, not a motion one
    let mut still = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::new(4, 4))
        .write_to(
            &mut std::io::Cursor::new(&mut still),
            image::ImageFormat::Png,
        )
        .unwrap();
    assert!(matches!(
        decode_animation(&still),
        Err(MotionError::NotAnimated(_))
    ));
    assert!(decode_animation(b"garbage").is_err());
    let e = load_motion_file(std::path::Path::new("loop.mp4"))
        .err()
        .unwrap();
    assert!(e.to_string().contains("video player"), "{e}");
}

fn motion_slide() -> Slide {
    let mut s = Slide::new("m");
    s.background = Background::Motion {
        source: "loop.gif".into(),
        fallback: Color::rgb(9, 9, 9),
    };
    s.elements.push(Element::Shape(Shape {
        kind: ShapeKind::Rect,
        rect: Rect::new(0.4, 0.4, 0.2, 0.2),
        fill: Some(Color::WHITE),
        stroke: None,
        radius: 0.0,
        text: None,
    }));
    s
}

#[test]
fn the_show_moves_the_background_with_time_and_the_layers_control_it() {
    let clip = decode_animation(&gif(&[[255, 0, 0, 255], [0, 0, 255, 255]])).unwrap();
    let mut show = Show::from_slides(vec![motion_slide()]);
    show.apply(&Action::Next);
    let draw = |show: &Show| render_slide(&effective_slide(&show.snapshot()), 160, 90).0;
    let corner = |f: &Frame| f.px(5, 5);
    // no player registered yet: the still fallback colour
    assert_eq!(corner(&draw(&show)), [9, 9, 9, 255]);
    show.set_motion("loop.gif", Arc::new(clip));
    assert_eq!(corner(&draw(&show)), [255, 0, 0, 255]);
    let seq = show.snapshot().seq;
    show.tick(100); // 100 ms in: the second picture
    assert_ne!(show.snapshot().seq, seq, "outputs are told to redraw");
    assert_eq!(corner(&draw(&show)), [0, 0, 255, 255]);
    show.tick(100); // the loop restarts
    assert_eq!(corner(&draw(&show)), [255, 0, 0, 255]);
    // the white box is still on top
    assert_eq!(draw(&show).px(80, 45), [255, 255, 255, 255]);
    // a new slide restarts the motion; clearing the media layer shows no motion
    show.apply(&Action::ClearMedia);
    assert_eq!(corner(&draw(&show)), [0, 0, 0, 255]);
    show.apply(&Action::Restore);
    assert_eq!(corner(&draw(&show)), [255, 0, 0, 255]);
}

#[test]
fn a_motion_picture_of_another_shape_is_scaled_to_cover() {
    let mut s = motion_slide();
    s.backdrop = Some(Arc::new(Frame::solid(40, 40, Color::rgb(0, 200, 0))));
    let f = render_slide(&s, 160, 90).0;
    assert_eq!(f.px(1, 1), [0, 200, 0, 255]);
    assert_eq!(f.px(158, 88), [0, 200, 0, 255], "covers every pixel");
}
