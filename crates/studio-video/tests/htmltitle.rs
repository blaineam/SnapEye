//! The HTML/CSS title renderer: boxes, colours, text, wrapping, alignment, positioning,
//! animations, what is reported as unsupported, and a title through the real program.

use studio_video::htmltitle::{render, unsupported, HtmlTitleRaster};
use studio_video::titleraster::TitleRasterizer;

const W: u32 = 960;
const H: u32 = 540;

fn solid_box(css: &str) -> studio_video::titleraster::RenderedTitle {
    render(&format!(r#"<div style="{css}"></div>"#), W, H, None).expect("something is drawn")
}

#[test]
fn a_box_has_its_size_colour_and_place() {
    let t = solid_box(
        "position:absolute;left:100px;top:50px;width:200px;height:80px;background:#ff0000",
    );
    assert_eq!((t.frame.width, t.frame.height), (200, 80));
    assert_eq!(t.frame.pixel(100, 40), [255, 0, 0, 255]);
    assert!((t.rect.x - 100.0 / W as f32).abs() < 0.002);
    assert!((t.rect.y - 50.0 / H as f32).abs() < 0.002);
}

#[test]
fn colours_come_in_hex_rgb_and_with_alpha() {
    for (css, want) in [
        ("#0f0", [0, 255, 0, 255]),
        ("#00ff0080", [0, 255, 0, 128]),
        ("rgb(10, 20, 30)", [10, 20, 30, 255]),
        ("rgba(10,20,30,0.5)", [10, 20, 30, 128]),
        ("blue", [0, 0, 255, 255]),
    ] {
        let t = solid_box(&format!("width:40px;height:40px;background:{css}"));
        let p = t.frame.pixel(20, 20);
        for k in 0..4 {
            assert!(p[k].abs_diff(want[k]) <= 1, "{css}: {p:?} vs {want:?}");
        }
    }
}

#[test]
fn padding_border_and_radius_shape_the_box() {
    let t = solid_box(
        "width:100px;height:60px;background:#00ff00;border:6px solid #ffffff;border-radius:20px;padding:10px",
    );
    assert_eq!(
        t.frame.width, 100,
        "width is the content box plus nothing extra only when given"
    );
    assert_eq!(
        t.frame.pixel(50, 3)[..3],
        [255, 255, 255],
        "the border is drawn"
    );
    assert_eq!(
        t.frame.pixel(50, 30)[..3],
        [0, 255, 0],
        "the fill inside it"
    );
    assert_eq!(t.frame.pixel(0, 0)[3], 0, "the corner is rounded away");
}

#[test]
fn text_is_drawn_in_its_colour_and_grows_with_its_size() {
    let small = render(
        r#"<div style="color:#ffffff;font-size:20px">Hello</div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    let big = render(
        r#"<div style="color:#ffffff;font-size:60px">Hello</div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    assert!(big.frame.width > small.frame.width * 2);
    assert!(big.frame.height > small.frame.height * 2);
    assert!(small.frame.rgba.chunks(4).any(|p| p[3] > 200 && p[0] > 200));
    let none = render("<div></div>", W, H, None);
    assert!(none.is_none(), "nothing to draw");
}

#[test]
fn bold_is_wider_than_regular() {
    let reg = render(
        r#"<span style="font-size:40px">Wide Words</span>"#,
        W,
        H,
        None,
    )
    .unwrap();
    let bold = render(r#"<b style="font-size:40px">Wide Words</b>"#, W, H, None).unwrap();
    assert!(bold.frame.width > reg.frame.width);
}

#[test]
fn long_text_wraps_inside_a_set_width() {
    let one = render(
        r#"<div style="font-size:30px">alpha beta gamma delta</div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    let wrapped = render(
        r#"<div style="font-size:30px;width:200px">alpha beta gamma delta</div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    assert!(wrapped.frame.width <= 200);
    assert!(
        wrapped.frame.height > one.frame.height * 2,
        "{} vs {}",
        wrapped.frame.height,
        one.frame.height
    );
}

#[test]
fn text_align_moves_the_text_inside_a_box() {
    let draw = |align: &str| {
        let t = render(
            &format!(r#"<div style="width:400px;background:rgba(0,0,0,0.01);font-size:30px;text-align:{align}">Hi</div>"#),
            W,
            H,
            None,
        )
        .unwrap();
        // Centre of the bright pixels, left to right.
        let (mut sum, mut n) = (0usize, 0usize);
        for y in 0..t.frame.height {
            for x in 0..t.frame.width {
                if t.frame.pixel(x, y)[0] > 200 {
                    sum += x as usize;
                    n += 1;
                }
            }
        }
        sum as f32 / n.max(1) as f32
    };
    let (l, c, r) = (draw("left"), draw("center"), draw("right"));
    assert!(l < c && c < r, "{l} {c} {r}");
    assert!((c - 200.0).abs() < 25.0, "centred in 400 px: {c}");
}

#[test]
fn stylesheets_apply_by_tag_class_and_id_with_the_right_precedence() {
    let html = r#"<style>
        div { background:#ff0000; width:50px; height:50px }
        .a { background:#00ff00 }
        #b { background:#0000ff }
    </style>
    <div style="position:absolute;left:0;top:0"></div>
    <div class="a" style="position:absolute;left:100px;top:0"></div>
    <div class="a" id="b" style="position:absolute;left:200px;top:0"></div>
    <div id="b" class="a" style="position:absolute;left:300px;top:0;background:#ffffff"></div>"#;
    let t = render(html, W, H, None).unwrap();
    assert_eq!(t.frame.pixel(10, 10)[..3], [255, 0, 0], "tag");
    assert_eq!(t.frame.pixel(110, 10)[..3], [0, 255, 0], "class beats tag");
    assert_eq!(t.frame.pixel(210, 10)[..3], [0, 0, 255], "id beats class");
    assert_eq!(
        t.frame.pixel(310, 10)[..3],
        [255, 255, 255],
        "inline beats id"
    );
}

#[test]
fn a_lower_third_sits_where_the_css_says() {
    let html = r#"<div style="position:absolute;left:5%;bottom:10%;background:rgba(10,10,10,0.8);padding:16px 24px;border-radius:8px">
        <div style="font-size:44px;font-weight:bold;color:#fff">Pastor Sam</div>
        <div style="font-size:26px;color:#cccccc">Welcome</div></div>"#;
    let t = render(html, W, H, None).unwrap();
    assert!((t.rect.x - 0.05).abs() < 0.005);
    assert!(
        (t.rect.y + t.rect.h - 0.90).abs() < 0.01,
        "bottom edge at 90%: {}",
        t.rect.y + t.rect.h
    );
    assert!(t.frame.width > 150 && t.frame.height > 70);
}

#[test]
fn opacity_and_display_none() {
    let t = solid_box("width:30px;height:30px;background:#ffffff;opacity:0.5");
    assert!(t.frame.pixel(15, 15)[3].abs_diff(128) <= 2);
    assert!(render(
        r#"<div style="display:none;background:#fff;width:20px;height:20px"></div>"#,
        W,
        H,
        None
    )
    .is_none());
}

#[test]
fn animations_run_by_name_over_their_duration() {
    let html = r#"<div style="animation:fade 1s;width:40px;height:40px;background:#ffffff"></div>"#;
    let a0 = render(html, W, H, Some(0));
    let half = render(html, W, H, Some(500_000)).unwrap();
    let full = render(html, W, H, Some(1_000_000)).unwrap();
    assert!(a0.is_none(), "invisible at the start");
    let a = half.frame.pixel(20, 20)[3];
    assert!((100..=156).contains(&a), "about half: {a}");
    assert_eq!(full.frame.pixel(20, 20)[3], 255);
    let slide = r#"<div style="animation:slide-up 1s;position:absolute;left:0;top:200px;width:40px;height:40px;background:#fff"></div>"#;
    let s_half = render(slide, W, H, Some(500_000)).unwrap();
    let s_full = render(slide, W, H, Some(1_000_000)).unwrap();
    assert!(s_half.rect.y > s_full.rect.y, "it rises into place");
    let tw = r#"<div style="animation:typewriter 2s;font-size:40px">abcdefghij</div>"#;
    let part = render(tw, W, H, Some(1_000_000)).unwrap();
    let all = render(tw, W, H, Some(2_000_000)).unwrap();
    assert!(part.frame.width < all.frame.width, "half the letters");
}

#[test]
fn what_is_not_supported_is_said_not_hidden() {
    let notes = unsupported(
        r#"<style>
            @media (min-width: 600px) { div { color: red } }
            .a .b { color: red }
            p { font-family: Comic Sans MS }
            div::before { content: "x" }
        </style>
        <div style="float:left;filter:blur(2px)">x</div>"#,
    );
    let all = notes.join(" | ");
    for want in ["@media", "selector", "font-family", "float", "filter"] {
        assert!(all.contains(want), "{want} missing from: {all}");
    }
    assert!(unsupported(r#"<div style="color:red;padding:4px">Hi</div>"#).is_empty());
    // What used to be on this list is drawn now.
    assert!(unsupported(
        r#"<style>@keyframes k { from { opacity: 0 } to { opacity: 1 } }</style>
           <div style="display:flex;flex-wrap:wrap;transform:rotate(3deg);background:linear-gradient(red, blue);animation:k 1s;box-shadow:0 0 4px red;width:calc(50% - 4px)">x</div>"#
    )
    .is_empty());
}

#[test]
fn entities_and_line_breaks_are_handled() {
    let one = render(r#"<div style="font-size:30px">A &amp; B</div>"#, W, H, None).unwrap();
    let two = render(r#"<div style="font-size:30px">A<br>B</div>"#, W, H, None).unwrap();
    assert!(
        two.frame.height > one.frame.height + 20,
        "a break makes a second line"
    );
}

#[test]
fn it_plugs_into_the_program_as_the_title_rasteriser() {
    let t = HtmlTitleRaster.rasterize(
        r#"<div style="position:absolute;left:10%;top:10%;background:#ff0000;width:20%;height:10%"></div>"#,
        1920,
        1080,
    );
    assert_eq!(t.frame.width, 384);
    assert_eq!(t.frame.height, 108);
    assert!((t.rect.x - 0.1).abs() < 0.002);
    let empty = HtmlTitleRaster.rasterize("<div></div>", 1920, 1080);
    assert_eq!(
        empty.frame.pixel(0, 0)[3],
        0,
        "nothing drawn is a clear pixel"
    );
}

// ---- gradients and pictures ----

use studio_video::htmltitle::{render_with, RenderOptions};

/// A 4x2 PNG: the left half red, the right half blue (opaque), as bytes.
fn two_colour_png() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, 4, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        let mut data = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                data.extend_from_slice(if x < 2 {
                    &[255, 0, 0, 255]
                } else {
                    &[0, 0, 255, 255]
                });
            }
        }
        w.write_image_data(&data).unwrap();
    }
    out
}

fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    s
}

#[test]
fn a_linear_gradient_runs_from_one_colour_to_the_other_in_its_direction() {
    let t =
        solid_box("width:100px;height:40px;background:linear-gradient(to right, #ff0000, #0000ff)");
    let (l, m, r) = (
        t.frame.pixel(2, 20),
        t.frame.pixel(50, 20),
        t.frame.pixel(97, 20),
    );
    assert!(l[0] > 240 && l[2] < 15, "red on the left: {l:?}");
    assert!(r[2] > 240 && r[0] < 15, "blue on the right: {r:?}");
    assert!(
        m[0].abs_diff(128) < 12 && m[2].abs_diff(128) < 12,
        "purple between: {m:?}"
    );
    // An angle, with a stop position: black to white at the 50% mark, top to bottom.
    let v = solid_box("width:20px;height:100px;background:linear-gradient(180deg, #000000 0%, #ffffff 50%, #ffffff 100%)");
    assert!(v.frame.pixel(10, 2)[0] < 20);
    assert!(v.frame.pixel(10, 50)[0] > 240);
    assert!(v.frame.pixel(10, 97)[0] > 240);
}

#[test]
fn a_radial_gradient_is_one_colour_in_the_middle_and_another_at_the_corners() {
    let t =
        solid_box("width:100px;height:100px;background:radial-gradient(circle, #ffffff, #000000)");
    assert!(t.frame.pixel(50, 50)[0] > 240, "white in the middle");
    assert!(
        t.frame.pixel(2, 2)[0] < 30,
        "black in the corner: {:?}",
        t.frame.pixel(2, 2)
    );
}

#[test]
fn an_image_from_a_data_url_is_drawn_scaled_to_the_size_the_css_gives() {
    let url = format!("data:image/png;base64,{}", b64(&two_colour_png()));
    let t = render(
        &format!(r#"<img src="{url}" style="width:80px;height:40px">"#),
        W,
        H,
        None,
    )
    .expect("a picture");
    assert_eq!((t.frame.width, t.frame.height), (80, 40));
    let (l, r) = (t.frame.pixel(10, 20), t.frame.pixel(70, 20));
    assert!(l[0] > 240 && l[2] < 15, "left half red: {l:?}");
    assert!(r[2] > 240 && r[0] < 15, "right half blue: {r:?}");
    // One side set keeps the picture's proportions (4:2).
    let t = render(
        &format!(r#"<img src="{url}" style="width:60px">"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert_eq!((t.frame.width, t.frame.height), (60, 30));
}

#[test]
fn an_image_file_and_a_background_image_are_found_in_the_base_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("logo.png"), two_colour_png()).unwrap();
    let opts = RenderOptions {
        base_dir: Some(dir.path().to_path_buf()),
    };
    let t = render_with(
        r#"<img src="logo.png" style="width:40px;height:20px">"#,
        W,
        H,
        None,
        &opts,
    )
    .unwrap();
    assert!(t.frame.pixel(5, 10)[0] > 240);
    // As a background, stretched over a box (cover would crop, fill squeezes).
    let t = render_with(
        r#"<div style="width:80px;height:20px;background-image:url(logo.png);background-size:100% 100%"></div>"#,
        W,
        H,
        None,
        &opts,
    )
    .unwrap();
    assert!(t.frame.pixel(5, 10)[0] > 240 && t.frame.pixel(75, 10)[2] > 240);
    // Without the folder the file cannot be found: nothing is drawn and it is reported.
    assert!(render(r#"<img src="logo.png">"#, W, H, None).is_none());
    assert!(
        unsupported(r#"<div style="background:linear-gradient(red, blue)">x</div>"#).is_empty()
    );
}

// ---- transforms ----

#[test]
fn a_box_can_be_translated_scaled_and_rotated_about_its_centre() {
    let base = "position:absolute;left:100px;top:100px;width:100px;height:20px;background:#00ff00";
    let plain = render(&format!(r#"<div style="{base}"></div>"#), W, H, None).unwrap();
    assert_eq!((plain.frame.width, plain.frame.height), (100, 20));
    let near = |a: f32, b: f32| (a - b).abs() < 2.0;
    // Moved right and down.
    let t = render(
        &format!(r#"<div style="{base};transform:translate(30px, 10px)"></div>"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert!(
        near(t.rect.x * W as f32, 130.0) && near(t.rect.y * H as f32, 110.0),
        "{:?}",
        t.rect
    );
    // Doubled about the centre (150, 110): 200x40 around it.
    let t = render(
        &format!(r#"<div style="{base};transform:scale(2)"></div>"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert!((t.frame.width as i32 - 200).abs() <= 2 && (t.frame.height as i32 - 40).abs() <= 2);
    assert!(near(t.rect.x * W as f32, 50.0));
    // A quarter turn: 20 wide, 100 tall, about the same centre.
    let t = render(
        &format!(r#"<div style="{base};transform:rotate(90deg)"></div>"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert!(
        (t.frame.width as i32 - 20).abs() <= 2 && (t.frame.height as i32 - 100).abs() <= 2,
        "{}x{}",
        t.frame.width,
        t.frame.height
    );
    assert!(
        near((t.rect.x + t.rect.w / 2.0) * W as f32, 150.0)
            && near((t.rect.y + t.rect.h / 2.0) * H as f32, 110.0)
    );
    // Half a turn about the left edge: the box lands to the left of where it was.
    let t = render(
        &format!(r#"<div style="{base};transform:rotate(180deg);transform-origin:left"></div>"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert!(
        near((t.rect.x + t.rect.w) * W as f32, 100.0),
        "{:?}",
        t.rect
    );
    // 45 degrees: the corners of the bounding rectangle are empty, the middle is not.
    let t = render(
        &format!(r#"<div style="{base};transform:rotate(45deg)"></div>"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert_eq!(t.frame.pixel(0, 0)[3], 0);
    assert!(t.frame.pixel(t.frame.width / 2, t.frame.height / 2)[3] > 250);
    // Text goes with its box.
    let t = render(
        r#"<div style="position:absolute;left:100px;top:100px;font-size:30px;transform:rotate(90deg)">Hello</div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    assert!(
        t.frame.height > t.frame.width,
        "the text runs downwards: {}x{}",
        t.frame.width,
        t.frame.height
    );
    // Several functions apply right to left, like CSS: scale first, then move.
    let t = render(
        &format!(r#"<div style="{base};transform:translate(100px,0) scale(0.5)"></div>"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert!((t.frame.width as i32 - 50).abs() <= 2);
    assert!(
        near((t.rect.x + t.rect.w / 2.0) * W as f32, 250.0),
        "{:?}",
        t.rect
    );
}

// ---- flexbox and grid ----

/// The bounding box of the pixels of `colour` (r, g, b) in a render: (x0, y0, x1, y1) on the canvas.
fn bounds_of(html: &str, colour: [u8; 3]) -> Option<(i32, i32, i32, i32)> {
    let t = render(html, W, H, None)?;
    let (ox, oy) = (
        (t.rect.x * W as f32).round() as i32,
        (t.rect.y * H as f32).round() as i32,
    );
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for y in 0..t.frame.height {
        for x in 0..t.frame.width {
            let p = t.frame.pixel(x, y);
            if p[3] > 200
                && p[0].abs_diff(colour[0]) < 12
                && p[1].abs_diff(colour[1]) < 12
                && p[2].abs_diff(colour[2]) < 12
            {
                x0 = x0.min(ox + x as i32);
                y0 = y0.min(oy + y as i32);
                x1 = x1.max(ox + x as i32 + 1);
                y1 = y1.max(oy + y as i32 + 1);
            }
        }
    }
    (x1 > x0).then_some((x0, y0, x1, y1))
}

fn boxed(colour: &str, w: u32, h: u32, extra: &str) -> String {
    format!(r#"<div style="width:{w}px;height:{h}px;background:{colour};{extra}"></div>"#)
}

#[test]
fn a_flex_row_lays_children_side_by_side_with_gaps_and_grows_them() {
    let two = |container: &str| {
        format!(
            r#"<div style="position:absolute;left:0;top:0;width:400px;height:50px;display:flex;{container}">{}{}</div>"#,
            boxed("#ff0000", 100, 50, ""),
            boxed("#0000ff", 100, 50, "")
        )
    };
    // Side by side, with a gap.
    let r = bounds_of(&two("gap:20px"), [255, 0, 0]).unwrap();
    let b = bounds_of(&two("gap:20px"), [0, 0, 255]).unwrap();
    assert_eq!((r.0, r.2), (0, 100));
    assert_eq!(
        (b.0, b.2),
        (120, 220),
        "the second starts after the first and the gap"
    );
    // justify-content moves the pair across the free space (400 - 200).
    let c = bounds_of(&two("justify-content:center"), [255, 0, 0]).unwrap();
    assert_eq!(c.0, 100);
    let e = bounds_of(&two("justify-content:flex-end"), [0, 0, 255]).unwrap();
    assert_eq!(e.2, 400);
    let sb = bounds_of(&two("justify-content:space-between"), [0, 0, 255]).unwrap();
    assert_eq!(sb.2, 400, "space-between puts the last at the end");
    // flex-grow shares the free space.
    let grown = format!(
        r#"<div style="position:absolute;left:0;top:0;width:400px;height:50px;display:flex">{}{}</div>"#,
        boxed("#ff0000", 100, 50, "flex-grow:1"),
        boxed("#0000ff", 100, 50, "flex-grow:3")
    );
    let (r, b) = (
        bounds_of(&grown, [255, 0, 0]).unwrap(),
        bounds_of(&grown, [0, 0, 255]).unwrap(),
    );
    assert_eq!(r.2 - r.0, 150, "100 + a quarter of 200");
    assert_eq!(b.2 - b.0, 250, "100 + three quarters of 200");
    assert_eq!(b.2, 400);
}

#[test]
fn flex_children_shrink_when_there_is_not_room_and_align_across() {
    let tight = format!(
        r#"<div style="position:absolute;left:0;top:0;width:200px;height:60px;display:flex">{}{}</div>"#,
        boxed("#ff0000", 150, 20, ""),
        boxed("#0000ff", 150, 20, "")
    );
    let (r, b) = (
        bounds_of(&tight, [255, 0, 0]).unwrap(),
        bounds_of(&tight, [0, 0, 255]).unwrap(),
    );
    assert_eq!(
        (r.2 - r.0, b.2 - b.0),
        (100, 100),
        "300 wanted, 200 available: each gives up half"
    );
    let centred = format!(
        r#"<div style="position:absolute;left:0;top:0;width:200px;height:60px;display:flex;align-items:center">{}</div>"#,
        boxed("#ff0000", 50, 20, "")
    );
    let c = bounds_of(&centred, [255, 0, 0]).unwrap();
    assert_eq!((c.1, c.3), (20, 40), "centred across the 60 px line");
    let end = centred.replace("center", "flex-end");
    assert_eq!(bounds_of(&end, [255, 0, 0]).unwrap().3, 60);
    let stretched = r#"<div style="position:absolute;left:0;top:0;width:200px;height:60px;display:flex"><div style="width:50px;background:#ff0000"></div></div>"#;
    let s = bounds_of(stretched, [255, 0, 0]).unwrap();
    assert_eq!(
        (s.1, s.3),
        (0, 60),
        "a child without a height stretches to the line"
    );
}

#[test]
fn a_flex_column_stacks_with_gaps_and_can_centre_and_grow() {
    let col = format!(
        r#"<div style="position:absolute;left:0;top:0;width:200px;height:200px;display:flex;flex-direction:column;gap:10px">{}{}</div>"#,
        boxed("#ff0000", 200, 30, ""),
        boxed("#0000ff", 200, 30, "")
    );
    let (r, b) = (
        bounds_of(&col, [255, 0, 0]).unwrap(),
        bounds_of(&col, [0, 0, 255]).unwrap(),
    );
    assert_eq!((r.1, r.3), (0, 30));
    assert_eq!((b.1, b.3), (40, 70));
    let centred = col.replace("gap:10px", "justify-content:center");
    let r = bounds_of(&centred, [255, 0, 0]).unwrap();
    assert_eq!(r.1, 70, "the 60 px of children centred in 200");
    let grown = format!(
        r#"<div style="position:absolute;left:0;top:0;width:200px;height:200px;display:flex;flex-direction:column">{}{}</div>"#,
        boxed("#ff0000", 200, 30, ""),
        boxed("#0000ff", 200, 30, "flex-grow:1")
    );
    let b = bounds_of(&grown, [0, 0, 255]).unwrap();
    assert_eq!((b.1, b.3), (30, 200), "the growing child takes the rest");
}

#[test]
fn a_grid_places_children_in_rows_and_columns_with_fr_tracks_gaps_and_spans() {
    let cell = |c: &str| format!(r#"<div style="background:{c};height:40px"></div>"#);
    let html = format!(
        r#"<div style="position:absolute;left:0;top:0;width:400px;display:grid;grid-template-columns:100px 1fr 2fr;gap:10px">{}{}{}{}</div>"#,
        cell("#ff0000"),
        cell("#00ff00"),
        cell("#0000ff"),
        cell("#ffffff")
    );
    // Columns: 100, then 400 - 100 - 20 of gaps = 280 shared 1:2 -> 93.3 and 186.7.
    let r = bounds_of(&html, [255, 0, 0]).unwrap();
    let g = bounds_of(&html, [0, 255, 0]).unwrap();
    let b = bounds_of(&html, [0, 0, 255]).unwrap();
    let w = bounds_of(&html, [255, 255, 255]).unwrap();
    assert_eq!((r.0, r.2), (0, 100));
    assert_eq!(g.0, 110);
    assert!((g.2 - g.0 - 93).abs() <= 1, "{}", g.2 - g.0);
    assert!((b.2 - b.0 - 187).abs() <= 1, "{}", b.2 - b.0);
    assert_eq!(b.2, 400);
    assert_eq!(
        (w.0, w.1),
        (0, 50),
        "the fourth wraps to a second row, after a row and a gap"
    );
    // repeat() and a span.
    let html = format!(
        r#"<div style="position:absolute;left:0;top:0;width:300px;display:grid;grid-template-columns:repeat(3, 1fr)">{}{}</div>"#,
        r#"<div style="background:#ff0000;height:20px;grid-column:span 2"></div>"#,
        cell("#0000ff")
    );
    let r = bounds_of(&html, [255, 0, 0]).unwrap();
    let b = bounds_of(&html, [0, 0, 255]).unwrap();
    assert_eq!((r.0, r.2), (0, 200), "two of three columns");
    assert_eq!((b.0, b.2), (200, 300), "the next in the third");
}

#[test]
fn text_in_a_flex_row_is_laid_out_in_its_items_and_a_shrinking_container_fits_them() {
    let t = render(
        r#"<div style="position:absolute;left:0;top:0;display:flex;gap:10px;font-size:20px;color:#fff;background:#202020"><div>One</div><div>Two</div></div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    // The container is as wide as its children (no width was set), so well under the canvas.
    assert!(t.frame.width < 160, "{}", t.frame.width);
    let wide = render(
        r#"<div style="position:absolute;left:0;top:0;display:flex;gap:10px;font-size:20px"><div>One</div><div>Two</div></div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    let narrow = render(
        r#"<div style="position:absolute;left:0;top:0;font-size:20px"><div>One</div></div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    assert!(
        wide.frame.width > narrow.frame.width * 2,
        "both words are on the line"
    );
    assert!(
        wide.frame.height < narrow.frame.height * 2,
        "and it is one line high"
    );
}

// ---- fonts and keyframes ----

fn bold_font_bytes() -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../studio-slides/assets/NotoSans-Bold.ttf"),
    )
    .unwrap()
}

#[test]
fn a_font_face_from_a_file_or_a_data_url_is_used_for_its_family() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("heavy.ttf"), bold_font_bytes()).unwrap();
    let opts = RenderOptions {
        base_dir: Some(dir.path().to_path_buf()),
    };
    let css = "@font-face { font-family: 'Heavy'; src: url(heavy.ttf) }";
    let text = |family: &str| {
        format!(
            r#"<style>{css}</style><div style="font-size:40px;font-family:{family}">Wide Words</div>"#
        )
    };
    let heavy = render_with(&text("Heavy"), W, H, None, &opts).unwrap();
    let plain = render_with(&text("Nothing"), W, H, None, &opts).unwrap();
    let bold = render_with(
        r#"<b style="font-size:40px">Wide Words</b>"#,
        W,
        H,
        None,
        &opts,
    )
    .unwrap();
    assert!(
        heavy.frame.width > plain.frame.width + 5,
        "{} vs {}",
        heavy.frame.width,
        plain.frame.width
    );
    assert_eq!(
        heavy.frame.width, bold.frame.width,
        "the bold file draws as the built-in bold does"
    );
    // The same from a data URL, which needs no folder.
    let data = format!(
        "@font-face {{ font-family: Data; src: url(data:font/ttf;base64,{}) }}",
        b64(&bold_font_bytes())
    );
    let d = render(&format!(r#"<style>{data}</style><div style="font-size:40px;font-family:Data, sans-serif">Wide Words</div>"#), W, H, None).unwrap();
    assert_eq!(d.frame.width, bold.frame.width);
    // The family is reported only when it cannot be found.
    assert!(unsupported(&format!(
        r#"<style>{css}</style><div style="font-family:Heavy">x</div>"#
    ))
    .is_empty());
    assert!(unsupported(r#"<div style="font-family:Heavy">x</div>"#)
        .iter()
        .any(|n| n.contains("font-family")));
    // A file that is not there is the plain font again, and is not a crash.
    let missing = render_with(&text("Heavy"), W, H, None, &RenderOptions::default()).unwrap();
    assert_eq!(missing.frame.width, plain.frame.width);
}

#[test]
fn keyframes_animate_opacity_position_colour_and_transform_with_easing() {
    let css = "@keyframes rise { from { opacity: 0; left: 0px } to { opacity: 1; left: 100px } }";
    let html = format!(
        r#"<style>{css}</style><div style="position:absolute;top:10px;width:40px;height:20px;background:#ff0000;animation:rise 1s linear"></div>"#
    );
    assert!(
        render(&html, W, H, Some(0)).is_none(),
        "invisible at the start"
    );
    let half = render(&html, W, H, Some(500_000)).unwrap();
    assert!(
        (half.rect.x * W as f32 - 50.0).abs() < 2.0,
        "halfway along: {}",
        half.rect.x * W as f32
    );
    assert!(
        (half.frame.pixel(5, 5)[3] as i32 - 128).abs() < 6,
        "half opaque: {}",
        half.frame.pixel(5, 5)[3]
    );
    let end = render(&html, W, H, Some(2_000_000)).unwrap();
    assert!(
        (end.rect.x * W as f32 - 100.0).abs() < 2.0 && end.frame.pixel(5, 5)[3] == 255,
        "it stays where it ended"
    );
    // With no time asked for, a finished title is shown finished.
    let fin = render(&html, W, H, None).unwrap();
    assert!((fin.rect.x * W as f32 - 100.0).abs() < 2.0);

    // Colours blend, and a percentage step in the middle is honoured.
    let colour = r#"<style>@keyframes c { 0% { background-color: #ff0000 } 50% { background-color: #0000ff } 100% { background-color: #00ff00 } }</style><div style="width:20px;height:20px;animation:c 2s linear"></div>"#;
    let mid = render(colour, W, H, Some(1_000_000))
        .unwrap()
        .frame
        .pixel(10, 10);
    assert!(mid[2] > 240 && mid[0] < 15, "blue at 50%: {mid:?}");
    let q = render(colour, W, H, Some(500_000))
        .unwrap()
        .frame
        .pixel(10, 10);
    assert!(
        q[0].abs_diff(128) < 6 && q[2].abs_diff(128) < 6,
        "purple at 25%: {q:?}"
    );

    // Transforms blend function by function.
    let spin = r#"<style>@keyframes spin { from { transform: rotate(0deg) } to { transform: rotate(90deg) } }</style><div style="position:absolute;left:100px;top:100px;width:100px;height:20px;background:#00ff00;animation:spin 1s linear"></div>"#;
    let start = render(spin, W, H, Some(0)).unwrap();
    assert_eq!((start.frame.width, start.frame.height), (100, 20));
    let done = render(spin, W, H, Some(1_000_000)).unwrap();
    assert!(
        (done.frame.width as i32 - 20).abs() <= 2 && (done.frame.height as i32 - 100).abs() <= 2
    );

    // Delay, and a loop that repeats (and one that goes back and forth).
    let delayed = format!(
        r#"<style>{css}</style><div style="position:absolute;top:10px;width:40px;height:20px;background:#ff0000;animation:rise 1s linear 2s"></div>"#
    );
    assert!(
        render(&delayed, W, H, Some(1_000_000)).is_none(),
        "still waiting"
    );
    assert!(
        (render(&delayed, W, H, Some(2_500_000)).unwrap().rect.x * W as f32 - 50.0).abs() < 2.0
    );
    let looped = format!(
        r#"<style>{css}</style><div style="position:absolute;top:10px;width:40px;height:20px;background:#ff0000;animation:rise 1s linear infinite"></div>"#
    );
    let x = |t| render(&looped, W, H, Some(t)).map(|r| r.rect.x * W as f32);
    assert!(
        (x(2_250_000).unwrap() - 25.0).abs() < 2.0,
        "the third pass is a quarter through"
    );
    let back = looped.replace("infinite", "infinite alternate");
    let xb = render(&back, W, H, Some(1_250_000))
        .map(|r| r.rect.x * W as f32)
        .unwrap();
    assert!(
        (xb - 75.0).abs() < 2.0,
        "the second pass runs backwards: {xb}"
    );
    // Easing changes the middle: ease-in is behind linear at half time.
    let eased = format!(
        r#"<style>{css}</style><div style="position:absolute;top:10px;width:40px;height:20px;background:#ff0000;animation:rise 1s ease-in"></div>"#
    );
    let xe = render(&eased, W, H, Some(500_000)).unwrap().rect.x * W as f32;
    assert!(xe < 45.0, "ease-in starts slowly: {xe}");
}

// ---- more picture and font formats ----

fn solid_rgba(w: u32, h: u32, left: [u8; 4], right: [u8; 4]) -> image::RgbaImage {
    image::RgbaImage::from_fn(w, h, |x, _| {
        image::Rgba(if x < w / 2 { left } else { right })
    })
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", b64(bytes))
}

fn assert_halves(t: &studio_video::titleraster::RenderedTitle, what: &str) {
    let (l, r) = (
        t.frame.pixel(4, t.frame.height / 2),
        t.frame.pixel(t.frame.width - 5, t.frame.height / 2),
    );
    assert!(l[0] > 200 && l[2] < 60, "{what}: left half red: {l:?}");
    assert!(r[2] > 200 && r[0] < 60, "{what}: right half blue: {r:?}");
}

#[test]
fn jpeg_and_webp_pictures_are_drawn() {
    let img = solid_rgba(64, 32, [255, 0, 0, 255], [0, 0, 255, 255]);
    let mut jpeg = Vec::new();
    image::DynamicImage::ImageRgba8(img.clone())
        .to_rgb8()
        .write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    let mut webp = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut webp),
        image::ImageFormat::WebP,
    )
    .unwrap();
    for (mime, bytes, what) in [("image/jpeg", jpeg, "JPEG"), ("image/webp", webp, "WebP")] {
        let t = render(
            &format!(
                r#"<img src="{}" style="width:64px">"#,
                data_url(mime, &bytes)
            ),
            W,
            H,
            None,
        )
        .unwrap_or_else(|| panic!("{what} drew nothing"));
        assert_eq!((t.frame.width, t.frame.height), (64, 32), "{what}");
        assert_halves(&t, what);
    }
}

#[test]
fn an_svg_is_drawn_sharp_at_the_size_it_is_shown_at() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10" viewBox="0 0 20 10"><rect width="10" height="10" fill="#ff0000"/><rect x="10" width="10" height="10" fill="#0000ff"/></svg>"##;
    let url = data_url("image/svg+xml", svg.as_bytes());
    // At its own size, then enlarged: the edge between the colours stays a clean line.
    let small = render(&format!(r#"<img src="{url}">"#), W, H, None).unwrap();
    assert_eq!((small.frame.width, small.frame.height), (20, 10));
    assert_halves(&small, "SVG at 20x10");
    let big = render(
        &format!(r#"<img src="{url}" style="width:400px">"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert_eq!((big.frame.width, big.frame.height), (400, 200));
    assert_halves(&big, "SVG at 400x200");
    let (a, b) = (big.frame.pixel(197, 100), big.frame.pixel(203, 100));
    assert!(
        a[0] > 240 && b[2] > 240,
        "a crisp edge, not a smear: {a:?} {b:?}"
    );
    // A file works too.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("flag.svg"), svg).unwrap();
    let opts = RenderOptions {
        base_dir: Some(dir.path().to_path_buf()),
    };
    let f = render_with(
        r#"<img src="flag.svg" style="width:40px">"#,
        W,
        H,
        None,
        &opts,
    )
    .unwrap();
    assert_eq!((f.frame.width, f.frame.height), (40, 20));
    // Something that is not a picture is reported and draws nothing.
    assert!(render(r#"<img src="data:text/plain;base64,aGVsbG8=">"#, W, H, None).is_none());
}

/// A WOFF 1.0 file made from a TTF: each table deflated.
fn make_woff1(ttf: &[u8]) -> Vec<u8> {
    let n = u16::from_be_bytes([ttf[4], ttf[5]]) as usize;
    let flavor = &ttf[0..4];
    let mut tables = Vec::new();
    for i in 0..n {
        let e = 12 + i * 16;
        let tag = &ttf[e..e + 4];
        let checksum = &ttf[e + 4..e + 8];
        let off = u32::from_be_bytes(ttf[e + 8..e + 12].try_into().unwrap()) as usize;
        let len = u32::from_be_bytes(ttf[e + 12..e + 16].try_into().unwrap()) as usize;
        let raw = &ttf[off..off + len];
        let comp = miniz_oxide::deflate::compress_to_vec_zlib(raw, 6);
        let (data, clen) = if comp.len() < raw.len() {
            (comp.clone(), comp.len())
        } else {
            (raw.to_vec(), raw.len())
        };
        tables.push((tag.to_vec(), checksum.to_vec(), data, clen, len));
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"wOFF");
    out.extend_from_slice(flavor);
    out.extend_from_slice(&[0; 4]); // length, filled below
    out.extend_from_slice(&(n as u16).to_be_bytes());
    out.extend_from_slice(&[0; 2]);
    out.extend_from_slice(&(ttf.len() as u32).to_be_bytes());
    out.extend_from_slice(&[0; 24]); // version, meta and private blocks: none
    let mut offset = 44 + n * 20;
    for (tag, checksum, _, clen, len) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(*clen as u32).to_be_bytes());
        out.extend_from_slice(&(*len as u32).to_be_bytes());
        out.extend_from_slice(checksum);
        offset += clen.div_ceil(4) * 4;
    }
    for (_, _, data, _, _) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    let total = out.len() as u32;
    out[8..12].copy_from_slice(&total.to_be_bytes());
    out
}

#[test]
fn woff_and_woff2_fonts_draw_like_the_plain_file() {
    let ttf = bold_font_bytes();
    let woff = make_woff1(&ttf);
    let woff2 = ttf2woff2::encode(&ttf, ttf2woff2::BrotliQuality::default()).expect("a WOFF2 file");
    assert!(
        woff.len() < ttf.len() && woff2.len() < woff.len(),
        "{} {} {}",
        ttf.len(),
        woff.len(),
        woff2.len()
    );
    let width = |mime: &str, bytes: &[u8]| {
        let css = format!(
            "@font-face {{ font-family: F; src: url({}) }}",
            data_url(mime, bytes)
        );
        render(
            &format!(
                r#"<style>{css}</style><div style="font-size:40px;font-family:F">Wide Words</div>"#
            ),
            W,
            H,
            None,
        )
        .unwrap()
        .frame
        .width
    };
    let want = render(r#"<b style="font-size:40px">Wide Words</b>"#, W, H, None)
        .unwrap()
        .frame
        .width;
    assert_eq!(width("font/ttf", &ttf), want);
    assert_eq!(width("font/woff", &woff), want, "WOFF");
    assert_eq!(width("font/woff2", &woff2), want, "WOFF2");
    // A font file that is not one is the plain font again.
    let plain = render(
        r#"<div style="font-size:40px">Wide Words</div>"#,
        W,
        H,
        None,
    )
    .unwrap()
    .frame
    .width;
    assert_eq!(width("font/woff", b"wOFF not really"), plain);
}

// ---- calc() ----

#[test]
fn calc_mixes_pixels_percentages_and_scaling() {
    let w = |css: &str| {
        let t = render(&format!(r#"<div style="position:absolute;left:0;top:0;height:10px;background:#fff;{css}"></div>"#), W, H, None).unwrap();
        t.frame.width
    };
    assert_eq!(w("width:calc(100px + 20px)"), 120);
    assert_eq!(w("width:calc(50% - 10px)"), W / 2 - 10);
    assert_eq!(w("width:calc(100% - 2 * 30px)"), W - 60);
    assert_eq!(w("width:calc((10px + 10px) * 3)"), 60);
    assert_eq!(w("width:calc(100px / 4)"), 25);
    assert_eq!(
        w("width:calc(1em + 4px)"),
        (H as f32 / 45.0).round() as u32 + 4,
        "em is the font size here"
    );
    // Something that is not a valid calc() leaves the width alone (auto: an empty box has none).
    assert!(render(r#"<div style="position:absolute;left:0;top:0;height:10px;background:#fff;width:calc(10px + 5)"></div>"#, W, H, None).is_none());
    // In an animation, a calc() that mixes units snaps instead of blending, and does not crash.
    assert!(render(r#"<style>@keyframes a { from { left: calc(10% + 5px) } to { left: 0px } }</style><div style="position:absolute;width:10px;height:10px;background:#fff;animation:a 1s"></div>"#, W, H, Some(300_000)).is_some());
}

// ---- flex-wrap ----

#[test]
fn a_wrapping_flex_row_breaks_onto_new_lines_with_row_and_column_gaps() {
    let cells = |extra: &str| {
        format!(
            r#"<div style="position:absolute;left:0;top:0;width:250px;display:flex;flex-wrap:wrap;gap:10px 20px;{extra}">{}{}{}{}</div>"#,
            boxed("#ff0000", 100, 30, ""),
            boxed("#00ff00", 100, 30, ""),
            boxed("#0000ff", 100, 30, ""),
            boxed("#ffffff", 100, 30, "")
        )
    };
    // 250 wide holds two 100 px items and the 20 px gap (220); the third starts line two.
    let (r, g, b, w) = (
        bounds_of(&cells(""), [255, 0, 0]).unwrap(),
        bounds_of(&cells(""), [0, 255, 0]).unwrap(),
        bounds_of(&cells(""), [0, 0, 255]).unwrap(),
        bounds_of(&cells(""), [255, 255, 255]).unwrap(),
    );
    assert_eq!((r.0, r.1), (0, 0));
    assert_eq!(
        (g.0, g.1),
        (120, 0),
        "second on the first line after the column gap"
    );
    assert_eq!((b.0, b.1), (0, 40), "third on a new line after the row gap");
    assert_eq!((w.0, w.1), (120, 40));
    // justify-content works within each line; without wrap everything shrinks onto one line.
    let c = bounds_of(&cells("justify-content:center"), [255, 0, 0]).unwrap();
    assert_eq!(c.0, 15, "(250 - 220) / 2");
    let one = bounds_of(&cells("").replace("flex-wrap:wrap;", ""), [0, 0, 255]).unwrap();
    assert_eq!(one.1, 0, "no wrap: one line");
}

// ---- shadows ----

#[test]
fn a_box_shadow_sits_behind_the_box_offset_and_optionally_blurred() {
    let base = "position:absolute;left:100px;top:100px;width:40px;height:20px;background:#ffffff";
    // A sharp shadow offset by 10 px: red shows to the right and below, white box on top.
    let t = render(
        &format!(r#"<div style="{base};box-shadow:10px 10px 0 #ff0000"></div>"#),
        W,
        H,
        None,
    )
    .unwrap();
    let (ox, oy) = (
        (t.rect.x * W as f32).round() as u32,
        (t.rect.y * H as f32).round() as u32,
    );
    assert_eq!((ox, oy), (100, 100));
    assert_eq!(
        (t.frame.width, t.frame.height),
        (50, 30),
        "the box and the shadow's extra"
    );
    assert!(
        t.frame.pixel(5, 5)[0] > 240 && t.frame.pixel(5, 5)[1] > 240,
        "the box is on top"
    );
    let s = t.frame.pixel(45, 25);
    assert!(s[0] > 240 && s[1] < 15 && s[3] > 240, "the shadow: {s:?}");
    // A blurred, centred glow: soft edge outside the box, nothing far away.
    let g = render(
        &format!(r#"<div style="{base};box-shadow:0 0 20px #00ff00"></div>"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert!(
        g.frame.width > 40 + 20,
        "the glow extends beyond the box: {}",
        g.frame.width
    );
    let (gx, gy) = ((g.rect.x * W as f32) as u32, (g.rect.y * H as f32) as u32);
    let at = |x: u32, y: u32| g.frame.pixel(x - gx, y - gy);
    let near = at(98, 110);
    assert!(
        near[1] > 60 && near[1] < 200 || near[3] > 40,
        "a partial glow just outside the left edge: {near:?}"
    );
    assert!(near[3] < 250, "not solid");
    let far = at(gx, 110);
    assert!(far[3] < 20, "faint at the far edge: {far:?}");
    // The glow gets fainter the further out.
    assert!(at(98, 110)[3] > at(92, 110)[3], "fading");
    // Rounded corners and spread follow the box.
    let r = render(
        &format!(r#"<div style="{base};border-radius:10px;box-shadow:0 0 0 6px #0000ff"></div>"#),
        W,
        H,
        None,
    )
    .unwrap();
    assert_eq!((r.frame.width, r.frame.height), (52, 32), "a 6 px spread");
}

#[test]
fn a_text_shadow_is_drawn_behind_the_text_offset_and_blurred() {
    let plain = render(
        r#"<div style="font-size:40px;color:#ffffff">Hi</div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    let sharp = render(
        r#"<div style="font-size:40px;color:#ffffff;text-shadow:5px 5px 0 #ff0000">Hi</div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    assert!(
        sharp.frame.width >= plain.frame.width + 4 && sharp.frame.height >= plain.frame.height + 4,
        "room for the shadow"
    );
    let red = sharp
        .frame
        .rgba
        .chunks(4)
        .filter(|p| p[0] > 200 && p[1] < 60 && p[3] > 200)
        .count();
    let white = sharp
        .frame
        .rgba
        .chunks(4)
        .filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200)
        .count();
    assert!(red > 50 && white > 50, "red {red}, white {white}");
    // Blurred: no solid red, but a soft tint.
    let soft = render(
        r#"<div style="font-size:40px;color:#ffffff;text-shadow:0 0 12px #ff0000">Hi</div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    let solid_red = soft
        .frame
        .rgba
        .chunks(4)
        .filter(|p| p[0] > 200 && p[1] < 60 && p[3] > 240)
        .count();
    let tinted = soft
        .frame
        .rgba
        .chunks(4)
        .filter(|p| p[0] > 100 && p[1] < 80 && p[3] > 20 && p[3] < 230)
        .count();
    assert!(tinted > 100, "a soft red halo: {tinted}");
    assert!(
        solid_red < tinted,
        "mostly soft, not solid: {solid_red} vs {tinted}"
    );
    assert!(
        soft.frame.width > plain.frame.width + 12,
        "the halo has room"
    );
    // It is inherited by the text inside.
    let inherited = render(
        r#"<div style="text-shadow:3px 3px 0 #00ff00;font-size:30px"><span>Hi</span></div>"#,
        W,
        H,
        None,
    )
    .unwrap();
    assert!(inherited
        .frame
        .rgba
        .chunks(4)
        .any(|p| p[1] > 200 && p[0] < 60 && p[3] > 200));
}
