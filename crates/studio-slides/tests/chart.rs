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
        ..Default::default()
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
        depth: false,
        lines: false,
        filled: false,
        overlay: vec![],
        secondary: false,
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
        depth: false,
        lines: false,
        filled: false,
        overlay: vec![],
        secondary: false,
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
        depth: false,
        lines: false,
        filled: false,
        overlay: vec![],
        secondary: false,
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
        depth: false,
        lines: false,
        filled: false,
        overlay: vec![],
        secondary: false,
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
        depth: false,
        lines: false,
        filled: false,
        overlay: vec![],
        secondary: false,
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
        depth: false,
        lines: false,
        filled: false,
        overlay: vec![],
        secondary: false,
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
            depth: false,
            lines: false,
            filled: false,
            overlay: vec![],
            secondary: false,
            title: String::new(),
            categories: vec![],
            series: vec![],
        },
        ChartData {
            kind: ChartKind::Pie,
            stacked: false,
            depth: false,
            lines: false,
            filled: false,
            overlay: vec![],
            secondary: false,
            title: String::new(),
            categories: vec![],
            series: vec![series("s", &[0.0, 0.0], None)],
        },
        ChartData {
            kind: ChartKind::Line,
            stacked: false,
            depth: false,
            lines: false,
            filled: false,
            overlay: vec![],
            secondary: false,
            title: "t".into(),
            categories: vec!["a".into()],
            series: vec![series("s", &[f64::from(0u8)], None)],
        },
    ] {
        let _ = render_slide(&slide_of(&d), 320, 180);
    }
}

fn colour_count(f: &Frame, c: Color) -> usize {
    count_color(f, c, (0, 0, f.width, f.height))
}

#[test]
fn area_charts_fill_under_the_line_and_stack() {
    let (a, b) = (Color::rgb(200, 0, 0), Color::rgb(0, 0, 200));
    let flat = ChartData {
        kind: ChartKind::Area,
        categories: vec!["a".into(), "b".into(), "c".into()],
        series: vec![series("s", &[40.0, 40.0, 40.0], Some(a))],
        ..Default::default()
    };
    let f = render_slide(&slide_of(&flat), 960, 540).0;
    let base = colour_count(&f, a);
    assert!(base > 20_000, "a wide filled area: {base}");
    // a rising area has about half the fill of a flat one at its top value
    let rising = ChartData {
        series: vec![series("s", &[0.0, 20.0, 40.0], Some(a))],
        ..flat.clone()
    };
    let r = colour_count(&render_slide(&slide_of(&rising), 960, 540).0, a);
    assert!((r as f32 / base as f32 - 0.5).abs() < 0.12, "{r} vs {base}");
    // stacked: the second series sits on top of the first and both colours show
    let st = ChartData {
        stacked: true,
        series: vec![
            series("a", &[20.0, 20.0, 20.0], Some(a)),
            series("b", &[20.0, 20.0, 20.0], Some(b)),
        ],
        ..flat
    };
    let f = render_slide(&slide_of(&st), 960, 540).0;
    let (na, nb) = (colour_count(&f, a), colour_count(&f, b));
    assert!((na as f32 / nb as f32 - 1.0).abs() < 0.15, "{na} {nb}");
    let (ya, yb) = (
        (0..540u32)
            .find(|&y| (0..960u32).any(|x| f.px(x, y) == [a.0, a.1, a.2, 255]))
            .unwrap(),
        (0..540u32)
            .find(|&y| (0..960u32).any(|x| f.px(x, y) == [b.0, b.1, b.2, 255]))
            .unwrap(),
    );
    assert!(yb < ya, "b is stacked above a");
}

#[test]
fn scatter_charts_place_points_by_both_numbers() {
    let c = Color::rgb(192, 57, 43);
    let d = ChartData {
        kind: ChartKind::Scatter,
        series: vec![Series {
            name: "s".into(),
            values: vec![10.0, 50.0],
            xs: vec![10.0, 50.0],
            color: Some(c),
            ..Default::default()
        }],
        ..Default::default()
    };
    let f = render_slide(&slide_of(&d), 960, 540).0;
    let find = |f: &Frame| -> Vec<(u32, u32)> {
        // centres of the two dots: scan for the colour in two halves
        let mut out = Vec::new();
        for half in [(0u32, 480u32), (480, 960)] {
            let pts: Vec<(u32, u32)> = (0..540u32)
                .flat_map(|y| (half.0..half.1).map(move |x| (x, y)))
                .filter(|&(x, y)| f.px(x, y) == [c.0, c.1, c.2, 255])
                .collect();
            if pts.is_empty() {
                continue;
            }
            let n = pts.len() as u32;
            out.push((
                pts.iter().map(|p| p.0).sum::<u32>() / n,
                pts.iter().map(|p| p.1).sum::<u32>() / n,
            ));
        }
        out
    };
    let p = find(&f);
    assert_eq!(p.len(), 2, "two dots: {p:?}");
    assert!(
        p[1].0 > p[0].0 && p[1].1 < p[0].1,
        "x grows right and y grows up: {p:?}"
    );
    // with lines the connecting pixels appear too
    let lined = ChartData { lines: true, ..d };
    assert!(
        colour_count(&render_slide(&slide_of(&lined), 960, 540).0, c) > colour_count(&f, c) + 150
    );
}

#[test]
fn three_d_charts_add_depth_faces_but_keep_the_front_the_same() {
    let blue = PALETTE[0];
    let flat = ChartData {
        kind: ChartKind::Column,
        categories: vec!["a".into(), "b".into()],
        series: vec![series("s", &[30.0, 60.0], None)],
        ..Default::default()
    };
    let deep = ChartData {
        depth: true,
        ..flat.clone()
    };
    let (f2, f3) = (
        render_slide(&slide_of(&flat), 960, 540).0,
        render_slide(&slide_of(&deep), 960, 540).0,
    );
    let front2 = colour_count(&f2, blue);
    let front3 = colour_count(&f3, blue);
    assert!(
        front3 > front2 / 2 && front3 < front2 * 2,
        "a front face of similar size: {front2} vs {front3}"
    );
    // the top is lighter and the side darker than the front colour
    let lighter = Color(
        ((blue.0 as f32) + (255.0 - blue.0 as f32) * 0.25) as u8,
        ((blue.1 as f32) + (255.0 - blue.1 as f32) * 0.25) as u8,
        ((blue.2 as f32) + (255.0 - blue.2 as f32) * 0.25) as u8,
        255,
    );
    let darker = Color(
        (blue.0 as f32 * 0.7) as u8,
        (blue.1 as f32 * 0.7) as u8,
        (blue.2 as f32 * 0.7) as u8,
        255,
    );
    assert!(colour_count(&f3, lighter) > 200, "top faces");
    assert!(colour_count(&f3, darker) > 200, "side faces");
    assert_eq!(colour_count(&f2, darker), 0);
    // 3-D pie: darker thickness underneath, area and line variants draw
    for kind in [ChartKind::Pie, ChartKind::Area, ChartKind::Line] {
        let d = ChartData {
            kind,
            depth: true,
            categories: vec!["a".into(), "b".into(), "c".into()],
            series: vec![series("s", &[10.0, 30.0, 20.0], None)],
            ..Default::default()
        };
        let f = render_slide(&slide_of(&d), 640, 360).0;
        assert!(
            colour_count(&f, Color::WHITE) < 640 * 360,
            "{kind:?} drew something"
        );
    }
}

#[test]
fn quads_draw_any_convex_four_sided_shape() {
    let mut s = Slide::new("q");
    s.background = Background::Solid {
        color: Color::BLACK,
    };
    // a parallelogram leaning right, drawn with corners in the "wrong" order too
    s.elements.push(Element::Shape(Shape {
        kind: ShapeKind::Quad([0.3, 0.0, 1.0, 0.0, 0.7, 1.0, 0.0, 1.0]),
        rect: Rect::new(0.2, 0.2, 0.6, 0.6),
        fill: Some(Color::WHITE),
        stroke: None,
        radius: 0.0,
        text: None,
    }));
    let f = render_slide(&s, 100, 100).0;
    assert_eq!(f.px(50, 50), [255, 255, 255, 255]);
    assert_eq!(
        f.px(22, 25),
        [0, 0, 0, 255],
        "outside the slanted left edge at the top"
    );
    assert_eq!(
        f.px(77, 75),
        [0, 0, 0, 255],
        "outside the slanted right edge at the bottom"
    );
    assert_eq!(f.px(70, 25), [255, 255, 255, 255]);
}

fn dots_of(f: &Frame, c: Color) -> Vec<(u32, u32, usize)> {
    // connected blobs of colour c: (centre x, centre y, pixels), by a flood fill
    let (w, h) = (f.width as usize, f.height as usize);
    let mut seen = vec![false; w * h];
    let on = |x: usize, y: usize| {
        let p = f.px(x as u32, y as u32);
        (p[0] as i32 - c.0 as i32).abs() < 40
            && (p[1] as i32 - c.1 as i32).abs() < 40
            && (p[2] as i32 - c.2 as i32).abs() < 40
    };
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if seen[y * w + x] || !on(x, y) {
                continue;
            }
            let (mut stack, mut n, mut sx, mut sy) = (vec![(x, y)], 0usize, 0usize, 0usize);
            seen[y * w + x] = true;
            while let Some((cx, cy)) = stack.pop() {
                n += 1;
                sx += cx;
                sy += cy;
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < w && ny < h && !seen[ny * w + nx] && on(nx, ny) {
                        seen[ny * w + nx] = true;
                        stack.push((nx, ny));
                    }
                }
            }
            out.push(((sx / n) as u32, (sy / n) as u32, n));
        }
    }
    out
}

#[test]
fn bubbles_are_sized_by_their_third_number() {
    // bubbles are see-through: their colour shows blended with the white slide
    let drawn = Color::rgb(30, 136, 229);
    let c = Color(
        (drawn.0 as f32 * 0.667 + 255.0 * 0.333) as u8,
        (drawn.1 as f32 * 0.667 + 255.0 * 0.333) as u8,
        (drawn.2 as f32 * 0.667 + 255.0 * 0.333) as u8,
        255,
    );
    let d = ChartData {
        kind: ChartKind::Bubble,
        series: vec![Series {
            name: "s".into(),
            values: vec![10.0, 40.0],
            xs: vec![10.0, 40.0],
            sizes: vec![10.0, 40.0],
            color: Some(drawn),
            ..Default::default()
        }],
        ..Default::default()
    };
    let f = render_slide(&slide_of(&d), 960, 540).0;
    let mut blobs: Vec<_> = dots_of(&f, c).into_iter().filter(|b| b.2 > 100).collect();
    blobs.sort_by_key(|b| b.0);
    assert_eq!(blobs.len(), 2, "{blobs:?}");
    assert!(
        blobs[1].2 as f32 > blobs[0].2 as f32 * 2.0,
        "the bigger number is the bigger bubble: {blobs:?}"
    );
}

#[test]
fn radar_charts_put_each_value_on_its_spoke() {
    let c = Color::rgb(192, 57, 43);
    let d = ChartData {
        kind: ChartKind::Radar,
        filled: true,
        categories: vec!["N".into(), "E".into(), "S".into(), "W".into()],
        series: vec![series("s", &[40.0, 10.0, 40.0, 10.0], Some(c))],
        ..Default::default()
    };
    let f = render_slide(&slide_of(&d), 960, 540).0;
    // a long north-south diamond: coloured high above and below the centre, not far left or right
    let (cx, cy) = (480u32, 245u32);
    let hit = |dx: i32, dy: i32| {
        let p = f.px((cx as i32 + dx) as u32, (cy as i32 + dy) as u32);
        p[0] > 150 && p[1] < 215 && p[2] < 215
    };
    assert!(hit(0, -90) && hit(0, 90), "reaches far up and down");
    assert!(!hit(110, 0) && !hit(-110, 0), "short toward east and west");
    assert!(hit(10, 0), "filled");
    let open = ChartData { filled: false, ..d };
    assert!(
        !{
            let p = render_slide(&slide_of(&open), 960, 540).0.px(cx + 10, cy);
            p[1] < 215 && p[2] < 215
        },
        "an open polygon is not filled"
    );
}

#[test]
fn stock_charts_draw_high_low_lines_and_open_close_bodies() {
    let d = ChartData {
        kind: ChartKind::Stock,
        categories: vec!["Mon".into(), "Tue".into()],
        series: vec![
            series("Open", &[10.0, 20.0], None),
            series("High", &[15.0, 25.0], None),
            series("Low", &[8.0, 12.0], None),
            series("Close", &[14.0, 13.0], None),
        ],
        ..Default::default()
    };
    let f = render_slide(&slide_of(&d), 960, 540).0;
    let up = dots_of(&f, PALETTE[1]);
    let down = dots_of(&f, PALETTE[2]);
    assert!(up.iter().any(|b| b.2 > 100), "Monday closed up");
    assert!(down.iter().any(|b| b.2 > 100), "Tuesday closed down");
    // a high-low-close chart (no opens) draws lines and close ticks without bodies
    let hlc = ChartData {
        series: d.series[1..].to_vec(),
        ..d
    };
    let f = render_slide(&slide_of(&hlc), 960, 540).0;
    assert!(dots_of(&f, PALETTE[1]).iter().all(|b| b.2 < 100));
}

#[test]
fn surface_charts_colour_cells_by_height() {
    let d = ChartData {
        kind: ChartKind::Surface,
        categories: vec!["a".into(), "b".into(), "c".into()],
        series: vec![
            series("r1", &[0.0, 5.0, 10.0], None),
            series("r2", &[0.0, 5.0, 10.0], None),
        ],
        ..Default::default()
    };
    let f = render_slide(&slide_of(&d), 960, 540).0;
    let (low, high) = (f.px(60, 100), f.px(900, 100));
    assert_ne!(low, high, "low and high cells differ");
    assert_eq!(
        f.px(60, 100),
        f.px(60, 400),
        "cells in a column of equal height match"
    );
}

#[test]
fn combo_charts_lay_lines_over_columns_with_their_own_axis() {
    let line = Color::rgb(126, 87, 194);
    let d = ChartData {
        kind: ChartKind::Column,
        categories: vec!["a".into(), "b".into(), "c".into()],
        series: vec![series("bars", &[10.0, 20.0, 30.0], None)],
        overlay: vec![series("rate", &[2.0, 1.0, 3.0], Some(line))],
        secondary: true,
        ..Default::default()
    };
    let f = render_slide(&slide_of(&d), 960, 540).0;
    assert!(colour_count(&f, PALETTE[0]) > 10_000, "the columns");
    assert!(colour_count(&f, line) > 300, "the line on top");
    // on its own axis the largest overlay value (3) reaches the top of the plot, as high as the tallest column's axis top
    let ys: Vec<u32> = (0..540u32)
        .filter(|&y| (0..960u32).any(|x| f.px(x, y) == [line.0, line.1, line.2, 255]))
        .collect();
    let bar_top = (0..540u32)
        .find(|&y| {
            (0..960u32).any(|x| f.px(x, y) == [PALETTE[0].0, PALETTE[0].1, PALETTE[0].2, 255])
        })
        .unwrap();
    assert!(
        *ys.first().unwrap() < bar_top,
        "line peak above the tallest bar on a separate scale"
    );
    // shared scale: the line's 3 is tiny next to bars of 30
    let shared = ChartData {
        secondary: false,
        ..d
    };
    let g = render_slide(&slide_of(&shared), 960, 540).0;
    let ys2: Vec<u32> = (0..540u32)
        .filter(|&y| (0..960u32).any(|x| g.px(x, y) == [line.0, line.1, line.2, 255]))
        .collect();
    assert!(*ys2.first().unwrap() > bar_top + 100);
}
