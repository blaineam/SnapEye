mod common;
use common::*;
use studio_slides::render::*;
use studio_slides::*;

const W: u32 = 640;
const H: u32 = 360;

fn text_slide(text: &str, rect: Rect, fit: AutoFit, size: f32) -> Slide {
    let mut tb = TextBox::new(
        rect,
        vec![Paragraph {
            runs: vec![Run::new(text).sized(size).bold()],
            ..Default::default()
        }],
    );
    tb.autofit = fit;
    let mut s = Slide::new("t");
    s.elements = vec![Element::Text(tb)];
    s
}

#[test]
fn rendering_is_deterministic() {
    let s = text_slide(
        "Amazing grace, how sweet the sound",
        Rect::new(0.1, 0.1, 0.8, 0.8),
        AutoFit::Fill,
        0.05,
    );
    assert_eq!(render_slide(&s, W, H).0, render_slide(&s, W, H).0);
}

#[test]
fn shrink_keeps_long_text_inside_the_box() {
    let long = "Praise God from whom all blessings flow, praise Him all creatures here below, praise Him above ye heavenly host, praise Father Son and Holy Ghost";
    let rect = Rect::new(0.2, 0.3, 0.5, 0.3);
    let s = text_slide(long, rect, AutoFit::Shrink, 0.12);
    let (f, rep) = render_slide(&s, W, H);
    assert_eq!(rep.overflowed, 0);
    assert!(
        rep.fit_scales[0] < 1.0,
        "should have shrunk, got {:?}",
        rep.fit_scales
    );
    let (x0, y0, x1, y1) = ink_bounds(&f, [0, 0, 0, 255]).unwrap();
    let (bx0, by0) = (
        (rect.x * W as f32) as u32 - 2,
        (rect.y * H as f32) as u32 - 2,
    );
    let (bx1, by1) = (
        ((rect.x + rect.w) * W as f32) as u32 + 2,
        ((rect.y + rect.h) * H as f32) as u32 + 2,
    );
    assert!(
        x0 >= bx0 && y0 >= by0 && x1 <= bx1 && y1 <= by1,
        "ink {x0},{y0},{x1},{y1} outside box"
    );
}

#[test]
fn shrink_never_grows_but_fill_does() {
    let rect = Rect::new(0.05, 0.05, 0.9, 0.9);
    let small = text_slide("Hi", rect, AutoFit::Shrink, 0.05);
    let fill = text_slide("Hi", rect, AutoFit::Fill, 0.05);
    let (_, r1) = render_slide(&small, W, H);
    let (_, r2) = render_slide(&fill, W, H);
    assert_eq!(r1.fit_scales[0], 1.0);
    assert!(
        r2.fit_scales[0] > 3.0,
        "fill should grow, got {}",
        r2.fit_scales[0]
    );
}

#[test]
fn lines_wrap_at_the_box_width_and_newlines_break() {
    let narrow = text_slide(
        "one two three four five six seven eight",
        Rect::new(0.3, 0.1, 0.25, 0.8),
        AutoFit::None,
        0.07,
    );
    let (f, _) = render_slide(&narrow, W, H);
    let (x0, _, x1, _) = ink_bounds(&f, [0, 0, 0, 255]).unwrap();
    assert!(
        x1 - x0 <= (0.25 * W as f32) as u32 + 2,
        "wrapped within width"
    );
    // two paragraphs from a newline are taller than one line
    let one = text_slide("a b", Rect::FULL, AutoFit::None, 0.1);
    let two = text_slide("a\nb", Rect::FULL, AutoFit::None, 0.1);
    let h1 = {
        let b = ink_bounds(&render_slide(&one, W, H).0, [0, 0, 0, 255]).unwrap();
        b.3 - b.1
    };
    let h2 = {
        let b = ink_bounds(&render_slide(&two, W, H).0, [0, 0, 0, 255]).unwrap();
        b.3 - b.1
    };
    assert!(h2 > h1 + 15, "{h1} vs {h2}");
}

#[test]
fn outline_and_shadow_add_ink_around_glyphs() {
    let mut s = text_slide("O", Rect::new(0.3, 0.2, 0.4, 0.6), AutoFit::None, 0.4);
    let plain = ink_bounds(&render_slide(&s, W, H).0, [0, 0, 0, 255]).unwrap();
    let Element::Text(tb) = &mut s.elements[0] else {
        unreachable!()
    };
    tb.outline = Some(Outline {
        color: Color::rgb(255, 0, 0),
        width: 0.01,
    });
    let (f, _) = render_slide(&s, W, H);
    let with = ink_bounds(&f, [0, 0, 0, 255]).unwrap();
    assert!(
        with.0 < plain.0 && with.2 > plain.2,
        "outline widens the ink"
    );
    let red = (0..W).any(|x| {
        (0..H).any(|y| {
            let p = f.px(x, y);
            p[0] > 200 && p[1] < 60 && p[2] < 60
        })
    });
    assert!(red, "outline colour present");
}

#[test]
fn overlay_is_transparent_except_for_content_and_gives_a_key() {
    let s = text_slide(
        "Key me",
        Rect::new(0.2, 0.4, 0.6, 0.2),
        AutoFit::Shrink,
        0.1,
    );
    let (o, _) = render_overlay(&s, W, H);
    assert_eq!(o.px(2, 2)[3], 0, "corner is clear");
    assert!(
        o.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
        "glyph cores are opaque"
    );
    let k = o.alpha_as_luma();
    assert_eq!(k.px(2, 2), [0, 0, 0, 255]);
    assert!(k.rgba.as_chunks::<4>().0.iter().any(|p| p[0] == 255));
}

#[test]
fn unavailable_fonts_are_reported_not_hidden() {
    let mut s = text_slide("x", Rect::FULL, AutoFit::None, 0.1);
    let Element::Text(tb) = &mut s.elements[0] else {
        unreachable!()
    };
    tb.paragraphs[0].runs[0].font = Some("Helvetica Neue".into());
    assert_eq!(
        render_slide(&s, 64, 36).1.substituted_fonts,
        vec!["Helvetica Neue".to_string()]
    );
}

#[test]
fn mixed_run_styles_share_a_line() {
    let tb = TextBox::new(
        Rect::FULL,
        vec![Paragraph {
            runs: vec![
                Run::new("Hal").sized(0.1),
                Run::new("le")
                    .sized(0.1)
                    .bold()
                    .colored(Color::rgb(255, 0, 0)),
                Run::new("lujah").sized(0.1),
            ],
            ..Default::default()
        }],
    );
    let mut s = Slide::new("m");
    s.elements = vec![Element::Text(tb)];
    let (f, _) = render_slide(&s, W, H);
    let has_red = f
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[0] > 200 && p[1] < 50);
    let has_white = f
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[0] > 200 && p[1] > 200);
    assert!(has_red && has_white);
}

#[test]
fn shapes_and_pictures_draw() {
    let mut s = Slide::new("sh");
    s.elements.push(Element::Shape(Shape {
        kind: ShapeKind::Ellipse,
        rect: Rect::new(0.1, 0.1, 0.3, 0.5),
        fill: Some(Color::rgb(0, 200, 0)),
        stroke: None,
        radius: 0.0,
        text: None,
    }));
    s.elements.push(Element::Shape(Shape {
        kind: ShapeKind::RoundRect,
        rect: Rect::new(0.5, 0.1, 0.4, 0.4),
        fill: Some(Color::rgb(0, 0, 200)),
        stroke: Some((Color::WHITE, 0.01)),
        radius: 0.2,
        text: None,
    }));
    let png = Frame::solid(8, 8, Color::rgb(200, 0, 200)).to_png();
    s.elements.push(Element::Picture(Picture {
        rect: Rect::new(0.1, 0.7, 0.3, 0.25),
        image: ImageData {
            name: "p".into(),
            bytes: png,
        },
        fit: ImageFit::Cover,
        opacity: 1.0,
        crop: None,
    }));
    let (f, _) = render_slide(&s, W, H);
    assert_eq!(
        f.px((0.25 * W as f32) as u32, (0.35 * H as f32) as u32),
        [0, 200, 0, 255]
    );
    assert_eq!(
        f.px((0.7 * W as f32) as u32, (0.3 * H as f32) as u32),
        [0, 0, 200, 255]
    );
    assert_eq!(
        f.px((0.25 * W as f32) as u32, (0.8 * H as f32) as u32),
        [200, 0, 200, 255]
    );
    assert_eq!(f.px(0, 0), [0, 0, 0, 255], "ellipse corner stays clear");
}

#[test]
fn golden_lyrics_slide() {
    let mut look = Look::plain("Plain");
    look.background = Background::Gradient {
        from: Color::rgb(10, 20, 60),
        to: Color::rgb(60, 20, 80),
        angle: 0.0,
    };
    let song = songs::parse_plain(
        "Test Song\n[Verse 1]\nAmazing grace how sweet the sound\nThat saved a wretch like me",
    );
    let slides = song.to_slides(&look, 4);
    assert_golden("lyrics", &render_slide(&slides[0], W, H).0);
}

#[test]
fn golden_announcement_with_shapes_and_bullets() {
    let mut s = Slide::new("a");
    s.background = Background::Solid {
        color: Color::rgb(245, 245, 240),
    };
    s.elements.push(Element::Shape(Shape {
        kind: ShapeKind::Rect,
        rect: Rect::new(0.0, 0.0, 1.0, 0.18),
        fill: Some(Color::rgb(30, 60, 120)),
        stroke: None,
        radius: 0.0,
        text: None,
    }));
    let mut title = TextBox::new(
        Rect::new(0.05, 0.02, 0.9, 0.14),
        vec![Paragraph {
            runs: vec![Run::new("This Week").sized(0.09).bold()],
            ..Default::default()
        }],
    );
    title.halign = HAlign::Left;
    s.elements.push(Element::Text(title));
    let bullets = [
        "Potluck after service",
        "Youth night Friday 7pm",
        "Nursery volunteers needed",
    ]
    .iter()
    .map(|t| Paragraph {
        runs: vec![Run::new(*t).sized(0.06).colored(Color::rgb(20, 20, 20))],
        bullet: true,
        align: Some(HAlign::Left),
        level: 0,
        ..Default::default()
    })
    .collect();
    let mut b = TextBox::new(Rect::new(0.08, 0.28, 0.84, 0.6), bullets);
    b.halign = HAlign::Left;
    b.valign = VAlign::Top;
    s.elements.push(Element::Text(b));
    assert_golden("announcement", &render_slide(&s, W, H).0);
}

#[test]
fn outline_and_shadow_apply_to_their_own_run_only() {
    let mut a = Run::new("AAAA").sized(0.25).colored(Color::WHITE);
    a.outline = Some(Outline {
        color: Color::rgb(255, 0, 0),
        width: 0.01,
    });
    let b = Run::new("BBBB").sized(0.25).colored(Color::WHITE);
    let mut tb = TextBox::new(
        Rect::new(0.0, 0.0, 1.0, 1.0),
        vec![
            Paragraph {
                runs: vec![a],
                align: Some(HAlign::Center),
                ..Default::default()
            },
            Paragraph {
                runs: vec![b],
                align: Some(HAlign::Center),
                ..Default::default()
            },
        ],
    );
    tb.autofit = AutoFit::None;
    let mut s = Slide::new("o");
    s.background = Background::Solid {
        color: Color::BLACK,
    };
    s.elements.push(Element::Text(tb));
    let f = render_slide(&s, 640, 360).0;
    let red_rows: Vec<u32> = (0..360u32)
        .filter(|&y| {
            (0..640u32).any(|x| {
                let p = f.px(x, y);
                p[0] > 200 && p[1] < 60
            })
        })
        .collect();
    assert!(!red_rows.is_empty(), "the first line is outlined");
    assert!(
        *red_rows.last().unwrap() < 200,
        "the second line is not: red stops above {:?}",
        red_rows.last()
    );
}
