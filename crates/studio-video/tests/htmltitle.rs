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
            @keyframes spin { from {opacity:0} to {opacity:1} }
            .a .b { color: red }
            p { font-family: Comic Sans MS }
        </style>
        <div style="display:flex;transform:rotate(3deg);background:linear-gradient(red, blue)"><img src="x.png"></div>"#,
    );
    let all = notes.join(" | ");
    for want in [
        "@keyframes",
        "selector",
        "display: flex",
        "font-family",
    ] {
        assert!(all.contains(want), "{want} missing from: {all}");
    }
    assert!(unsupported(r#"<div style="color:red;padding:4px">Hi</div>"#).is_empty());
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
