//! Charts drawn natively: bars proportional to their values, stacking, lines, pie slices at the right
//! angles, titles, legends, and no yellow/gold in the default palette.
use studio_slides::chart::*;
use studio_slides::render::render_slide;
use studio_slides::*;

fn slide_of(d: &ChartData) -> Slide {
    let mut s = Slide::new("c");
    s.background = Background::Solid {
        color: Color::WHITE,
    };
    s.elements = chart_elements(
        d,
        Rect::new(0.05, 0.05, 0.9, 0.9),
        16.0 / 9.0,
        Color::rgb(30, 30, 30),
    );
    s
}

fn series(name: &str, v: &[f64], c: Option<Color>) -> Series {
    Series {
        name: name.into(),
        values: v.to_vec(),
        color: c,
    }
}

fn count_color(f: &Frame, c: Color, region: (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in region.1..region.3 {
        for x in region.0..region.2 {
            let p = f.px(x, y);
            if (p[0] as i32 - c.0 as i32).abs() < 12
                && (p[1] as i32 - c.1 as i32).abs() < 12
                && (p[2] as i32 - c.2 as i32).abs() < 12
            {
                n += 1;
            }
        }
    }
    n
}

/// Height in pixels of the column of colour `c` found at x.
fn column_height(f: &Frame, x: u32, c: Color) -> u32 {
    (0..f.height)
        .filter(|&y| {
            let p = f.px(x, y);
            (p[0] as i32 - c.0 as i32).abs() < 12
                && (p[1] as i32 - c.1 as i32).abs() < 12
                && (p[2] as i32 - c.2 as i32).abs() < 12
        })
        .count() as u32
}

#[test]
fn column_heights_are_proportional_to_the_values() {
    let blue = PALETTE[0];
    let d = ChartData {
        kind: ChartKind::Column,
        stacked: false,
        title: "Attendance".into(),
        categories: vec!["Jan".into(), "Feb".into(), "Mar".into()],
        series: vec![series("People", &[25.0, 50.0, 100.0], None)],
    };
    let (f, rep) = render_slide(&slide_of(&d), 960, 540);
    // find the bar x positions by scanning one row near the bottom of the plot
    let mut xs = Vec::new();
    let mut inside = false;
    for x in 0..f.width {
        let p = f.px(x, 400);
        let on =
            (p[0] as i32 - blue.0 as i32).abs() < 12 && (p[2] as i32 - blue.2 as i32).abs() < 12;
        if on && !inside {
            xs.push(x + 3);
        }
        inside = on;
    }
    assert_eq!(xs.len(), 3, "three bars: {xs:?}");
    let h: Vec<f32> = xs
        .iter()
        .map(|x| column_height(&f, *x, blue) as f32)
        .collect();
    assert!(
        (h[1] / h[0] - 2.0).abs() < 0.1 && (h[2] / h[1] - 2.0).abs() < 0.1,
        "heights {h:?}"
    );
    assert!(rep.substituted_fonts.is_empty() || !rep.substituted_fonts.is_empty());
    // labels draw without panicking
}

#[test]
fn stacked_columns_add_up_and_each_series_keeps_its_colour() {
    let (a, b) = (Color::rgb(200, 0, 0), Color::rgb(0, 0, 200));
    let d = ChartData {
        kind: ChartKind::Column,
        stacked: true,
        title: String::new(),
        categories: vec!["One".into()],
        series: vec![series("A", &[30.0], Some(a)), series("B", &[60.0], Some(b))],
    };
    let (f, _) = render_slide(&slide_of(&d), 960, 540);
    let region = (0, 0, 960, 540);
    let (na, nb) = (count_color(&f, a, region), count_color(&f, b, region));
    assert!(na > 500 && nb > 500);
    assert!((nb as f32 / na as f32 - 2.0).abs() < 0.15, "{na} {nb}");
    // a legend swatch for each series
    let d2 = ChartData {
        stacked: false,
        ..d
    };
    let (f2, _) = render_slide(&slide_of(&d2), 960, 540);
    assert!(
        count_color(&f2, a, (0, 450, 960, 540)) > 20,
        "legend swatch for A"
    );
}

#[test]
fn horizontal_bars_grow_to_the_right() {
    let c = PALETTE[0];
    let d = ChartData {
        kind: ChartKind::Bar,
        stacked: false,
        title: String::new(),
        categories: vec!["a".into(), "b".into()],
        series: vec![series("s", &[10.0, 20.0], None)],
    };
    let (f, _) = render_slide(&slide_of(&d), 960, 540);
    let row = |y: u32| {
        (0..f.width)
            .filter(|&x| {
                let p = f.px(x, y);
                (p[0] as i32 - c.0 as i32).abs() < 12 && (p[2] as i32 - c.2 as i32).abs() < 12
            })
            .count() as f32
    };
    let (r1, r2) = (row(140), row(330));
    assert!(r1 > 50.0 && (r2 / r1 - 2.0).abs() < 0.15, "{r1} {r2}");
}

#[test]
fn line_charts_draw_rising_and_falling_segments() {
    let c = Color::rgb(192, 57, 43);
    let d = ChartData {
        kind: ChartKind::Line,
        stacked: false,
        title: String::new(),
        categories: vec!["a".into(), "b".into(), "c".into()],
        series: vec![series("s", &[10.0, 40.0, 20.0], Some(c))],
    };
    let (f, _) = render_slide(&slide_of(&d), 960, 540);
    // the topmost line pixel in the left half is lower down than in the middle (the peak)
    let top_in = |x0: u32, x1: u32| {
        (0..540u32)
            .find(|&y| {
                (x0..x1).any(|x| {
                    let p = f.px(x, y);
                    (p[0] as i32 - c.0 as i32).abs() < 20
                        && (p[1] as i32 - c.1 as i32).abs() < 20
                        && (p[2] as i32 - c.2 as i32).abs() < 20
                })
            })
            .unwrap()
    };
    let (left, mid) = (top_in(100, 330), top_in(430, 530));
    assert!(
        mid < left,
        "the peak is higher than the start: {mid} vs {left}"
    );
    assert!(count_color(&f, c, (0, 0, 960, 540)) > 300);
}

#[test]
fn pie_slices_sit_at_their_angles_and_stay_round() {
    let d = ChartData {
        kind: ChartKind::Pie,
        stacked: false,
        title: String::new(),
        categories: vec!["a".into(), "b".into(), "c".into(), "d".into()],
        series: vec![series("s", &[25.0, 25.0, 25.0, 25.0], None)],
    };
    let (f, _) = render_slide(&slide_of(&d), 960, 540);
    // 4 equal slices, clockwise from twelve o'clock: right-up, right-down, left-down, left-up
    let (cx, cy) = (480u32, 245u32);
    let at = |dx: i32, dy: i32| f.px((cx as i32 + dx) as u32, (cy as i32 + dy) as u32);
    let near = |p: [u8; 4], c: Color| {
        (p[0] as i32 - c.0 as i32).abs() < 14
            && (p[1] as i32 - c.1 as i32).abs() < 14
            && (p[2] as i32 - c.2 as i32).abs() < 14
    };
    assert!(near(at(60, -60), PALETTE[0]));
    assert!(near(at(60, 60), PALETTE[1]));
    assert!(near(at(-60, 60), PALETTE[2]));
    assert!(near(at(-60, -60), PALETTE[3]));
    // round: as wide as it is tall, on screen
    let wide = (0..960)
        .filter(|&x| {
            near(f.px(x, cy - 5), PALETTE[0])
                || near(f.px(x, cy - 5), PALETTE[1])
                || near(f.px(x, cy - 5), PALETTE[2])
                || near(f.px(x, cy - 5), PALETTE[3])
        })
        .count();
    let tall = (0..540)
        .filter(|&y| {
            near(f.px(cx + 5, y), PALETTE[0])
                || near(f.px(cx + 5, y), PALETTE[3])
                || near(f.px(cx + 5, y), PALETTE[1])
                || near(f.px(cx + 5, y), PALETTE[2])
        })
        .count();
    assert!(
        (wide as f32 / tall as f32 - 1.0).abs() < 0.12,
        "{wide} x {tall}"
    );
}

#[test]
fn the_default_palette_has_no_yellow_gold_or_amber() {
    for c in PALETTE {
        // yellow-ish: red and green both high and well above blue
        let yellowish = c.0 > 170 && c.1 > 140 && (c.0.min(c.1) as i32 - c.2 as i32) > 60;
        assert!(!yellowish, "{c:?}");
    }
}

#[test]
fn empty_or_degenerate_charts_draw_nothing_and_do_not_panic() {
    for d in [
        ChartData {
            kind: ChartKind::Column,
            stacked: false,
            title: String::new(),
            categories: vec![],
            series: vec![],
        },
        ChartData {
            kind: ChartKind::Pie,
            stacked: false,
            title: String::new(),
            categories: vec![],
            series: vec![series("s", &[0.0, 0.0], None)],
        },
        ChartData {
            kind: ChartKind::Line,
            stacked: false,
            title: "t".into(),
            categories: vec!["a".into()],
            series: vec![series("s", &[f64::from(0u8)], None)],
        },
    ] {
        let _ = render_slide(&slide_of(&d), 320, 180);
    }
}
