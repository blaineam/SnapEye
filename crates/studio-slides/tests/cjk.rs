//! A deck written in Japanese, Korean and Chinese draws its letters (not boxes or blanks) wherever
//! the platform has a font for them, and wraps long unspaced lines.

use studio_slides::{render::render_slide, Slide};

fn slide(text: &str) -> Slide {
    serde_json::from_value(serde_json::json!({
        "id": "s", "elements": [{"type": "text", "rect": {"x": 0.1, "y": 0.1, "w": 0.8, "h": 0.8},
            "autofit": "none",
            "paragraphs": [{"runs": [{"text": text, "size": 0.1}]}]}]
    }))
    .expect("a slide")
}

fn pixels(text: &str) -> Vec<u8> {
    render_slide(&slide(text), 640, 360).0.rgba
}

#[test]
fn japanese_korean_and_chinese_draw_where_the_platform_has_a_font() {
    for (text, probe) in [
        ("ようこそ。本日の予定", 'よ'),
        ("환영합니다 오늘의 순서", '환'),
        ("欢迎观看今天的节目", '欢'),
    ] {
        if studio_sysfont::glyph_font(probe).is_none() {
            eprintln!("skipped: no platform font has {probe}");
            continue;
        }
        // Boxes of the same number of letters would draw alike for any text of that length.
        let other: String = std::iter::repeat_n(probe, text.chars().count()).collect();
        assert_ne!(pixels(text), pixels(&other), "{text} draws its own letters");
        assert_ne!(pixels(text), pixels(" "), "{text} draws something");
    }
}

#[test]
fn a_long_unspaced_line_wraps_instead_of_running_off_the_slide() {
    if studio_sysfont::glyph_font('欢').is_none() {
        eprintln!("skipped: no platform font with Chinese letters");
        return;
    }
    let frame = render_slide(&slide(&"欢迎观看今天的节目，".repeat(3)), 640, 360).0;
    let background = &frame.rgba[0..4].to_vec();
    let inked_rows = (0..360usize)
        .filter(|y| (0..640usize).any(|x| frame.rgba[(y * 640 + x) * 4..][..4] != background[..]))
        .count();
    // One line of 36 px letters inks under 45 rows; wrapped text inks several lines.
    assert!(inked_rows > 80, "{inked_rows} rows");
}

#[test]
fn letters_left_blank_are_reported() {
    let text = "欢迎";
    assert_eq!(
        render_slide(&slide(text), 640, 360).1.no_cjk_font,
        studio_sysfont::lacks_cjk(text)
    );
    assert!(!render_slide(&slide("Welcome"), 640, 360).1.no_cjk_font);
}
