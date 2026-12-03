//! Basic charts (bar, column, stacked, line, pie) drawn natively from their numbers, so an imported
//! chart stays crisp at any size and its text stays text. The result is ordinary slide elements.

use crate::model::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChartKind {
    /// Vertical bars.
    #[default]
    Column,
    /// Horizontal bars.
    Bar,
    Line,
    Pie,
    /// Filled areas under the lines.
    Area,
    /// Points (and optionally lines) on two number axes.
    Scatter,
    /// Points sized by a third number.
    Bubble,
    /// A web with one spoke per category.
    Radar,
    /// High-low (and open-close) marks per category.
    Stock,
    /// A grid of cells coloured by height (a surface seen from above, as a contour chart).
    Surface,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Series {
    pub name: String,
    pub values: Vec<f64>,
    /// The x numbers of a scatter series (empty for other charts).
    pub xs: Vec<f64>,
    /// The bubble sizes of a bubble series.
    pub sizes: Vec<f64>,
    pub color: Option<Color>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartData {
    pub kind: ChartKind,
    pub stacked: bool,
    /// A 3-D chart, drawn as its 2-D projection with depth faces.
    pub depth: bool,
    /// Scatter charts join their points with lines.
    pub lines: bool,
    /// Radar charts fill their polygons.
    pub filled: bool,
    /// Line series laid over a column, bar or area chart (a combo chart).
    pub overlay: Vec<Series>,
    /// The overlay has its own value axis, drawn on the right.
    pub secondary: bool,
    pub title: String,
    pub categories: Vec<String>,
    pub series: Vec<Series>,
}

/// Chart colours: distinct, none of them yellow, gold or amber.
pub const PALETTE: [Color; 8] = [
    Color(68, 114, 196, 255),
    Color(42, 157, 143, 255),
    Color(192, 57, 43, 255),
    Color(126, 87, 194, 255),
    Color(67, 160, 71, 255),
    Color(84, 110, 122, 255),
    Color(216, 27, 96, 255),
    Color(30, 136, 229, 255),
];

fn nice_max(v: f64) -> f64 {
    if v <= 0.0 {
        return 1.0;
    }
    let mag = 10f64.powf(v.log10().floor());
    for k in [1.0, 2.0, 2.5, 5.0, 10.0] {
        if v <= k * mag {
            return k * mag;
        }
    }
    10.0 * mag
}

fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

fn text(rect: Rect, s: &str, size: f32, color: Color, align: HAlign, bold: bool) -> Element {
    let mut r = Run::new(s).sized(size).colored(color);
    r.bold = bold;
    let mut tb = TextBox::new(
        rect,
        vec![Paragraph {
            runs: vec![r],
            align: Some(align),
            ..Default::default()
        }],
    );
    tb.autofit = AutoFit::Shrink;
    tb.valign = VAlign::Middle;
    Element::Text(tb)
}

fn rect_shape(rect: Rect, fill: Color) -> Element {
    Element::Shape(Shape {
        kind: ShapeKind::Rect,
        rect,
        fill: Some(fill),
        stroke: None,
        radius: 0.0,
        text: None,
    })
}

fn line_shape(kind: ShapeKind, rect: Rect, color: Color, w: f32) -> Element {
    Element::Shape(Shape {
        kind,
        rect,
        fill: None,
        stroke: Some((color, w)),
        radius: 0.0,
        text: None,
    })
}

/// A thin line between two points (fractions of the slide).
fn seg_line(a: (f32, f32), b: (f32, f32), color: Color) -> Element {
    let (l, r) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let kind = if r.1 <= l.1 {
        ShapeKind::LineUp
    } else {
        ShapeKind::Line
    };
    line_shape(
        kind,
        Rect::new(
            l.0,
            l.1.min(r.1),
            (r.0 - l.0).max(0.0005),
            (r.1 - l.1).abs().max(0.0005),
        ),
        color,
        0.006,
    )
}

fn quad_shape(pts: [(f32, f32); 4], fill: Color) -> Element {
    let (x0, x1) = (
        pts.iter().map(|p| p.0).fold(f32::MAX, f32::min),
        pts.iter().map(|p| p.0).fold(f32::MIN, f32::max),
    );
    let (y0, y1) = (
        pts.iter().map(|p| p.1).fold(f32::MAX, f32::min),
        pts.iter().map(|p| p.1).fold(f32::MIN, f32::max),
    );
    let (w, h) = ((x1 - x0).max(1e-5), (y1 - y0).max(1e-5));
    // corners must run clockwise on screen (positive shoelace sum): flip when they do not
    let area: f32 = (0..4)
        .map(|i| pts[i].0 * pts[(i + 1) % 4].1 - pts[(i + 1) % 4].0 * pts[i].1)
        .sum();
    let mut pts = pts;
    if area < 0.0 {
        pts.reverse();
    }
    let mut q = [0.0f32; 8];
    for (i, p) in pts.iter().enumerate() {
        q[2 * i] = (p.0 - x0) / w;
        q[2 * i + 1] = (p.1 - y0) / h;
    }
    Element::Shape(Shape {
        kind: ShapeKind::Quad(q),
        rect: Rect::new(x0, y0, w, h),
        fill: Some(fill),
        stroke: None,
        radius: 0.0,
        text: None,
    })
}

fn shade(c: Color, k: f32) -> Color {
    let m = |v: u8| {
        if k >= 1.0 {
            (v as f32 + (255.0 - v as f32) * (k - 1.0))
                .round()
                .min(255.0) as u8
        } else {
            (v as f32 * k).round() as u8
        }
    };
    Color(m(c.0), m(c.1), m(c.2), c.3)
}

fn color_of(d: &ChartData, i: usize) -> Color {
    d.series
        .get(i)
        .and_then(|s| s.color)
        .unwrap_or(PALETTE[i % PALETTE.len()])
}

/// Draw `d` inside `frame` (fractions of the slide). `aspect` is the slide's width over height, which a
/// pie needs to stay round. `ink` is the text and axis colour.
pub fn chart_elements(d: &ChartData, frame: Rect, aspect: f32, ink: Color) -> Vec<Element> {
    let mut out = Vec::new();
    let grid = Color(ink.0, ink.1, ink.2, 70);
    let mut top = frame.y;
    let mut bottom = frame.y + frame.h;
    let fh = frame.h;
    if !d.title.is_empty() {
        out.push(text(
            Rect::new(frame.x, top, frame.w, fh * 0.1),
            &d.title,
            fh * 0.07,
            ink,
            HAlign::Center,
            true,
        ));
        top += fh * 0.11;
    }
    // legend: a row of swatches and names under the plot
    let legend: Vec<(String, Color)> = if d.kind == ChartKind::Pie {
        d.categories
            .iter()
            .enumerate()
            .map(|(i, c)| (c.clone(), PALETTE[i % PALETTE.len()]))
            .collect()
    } else if d.series.len() > 1 && !matches!(d.kind, ChartKind::Stock | ChartKind::Surface) {
        d.series
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.clone(), color_of(d, i)))
            .collect()
    } else {
        Vec::new()
    };
    if !legend.is_empty() {
        let row_h = fh * 0.08;
        bottom -= row_h;
        let slot = frame.w / legend.len() as f32;
        for (i, (name, c)) in legend.iter().enumerate() {
            let x = frame.x + slot * i as f32;
            let sw = row_h * 0.5 / aspect;
            out.push(rect_shape(
                Rect::new(x + slot * 0.05, bottom + row_h * 0.25, sw, row_h * 0.5),
                *c,
            ));
            out.push(text(
                Rect::new(
                    x + slot * 0.05 + sw * 1.4,
                    bottom,
                    slot * 0.9 - sw * 1.4,
                    row_h,
                ),
                name,
                row_h * 0.6,
                ink,
                HAlign::Left,
                false,
            ));
        }
        bottom -= fh * 0.02;
    }
    let plot_h = (bottom - top).max(0.05);

    match d.kind {
        ChartKind::Pie => {
            let vals: &[f64] = d.series.first().map(|s| s.values.as_slice()).unwrap_or(&[]);
            let total: f64 = vals.iter().filter(|v| **v > 0.0).sum();
            if total <= 0.0 {
                return out;
            }
            let side_h = plot_h * 0.95;
            let side_w = side_h / aspect; // the same length on screen
            let (cx, cy) = (frame.x + frame.w / 2.0, top + plot_h / 2.0);
            let rect = Rect::new(cx - side_w / 2.0, cy - side_h / 2.0, side_w, side_h);
            if d.depth {
                // the pie's thickness: the same slices, darker, a little lower
                let mut at = 0.0f32;
                for (i, v) in vals.iter().enumerate() {
                    if *v <= 0.0 {
                        continue;
                    }
                    let sweep = (*v / total) as f32 * 360.0;
                    out.push(Element::Shape(Shape {
                        kind: ShapeKind::Wedge {
                            start: at,
                            end: at + sweep,
                        },
                        rect: Rect::new(rect.x, rect.y + side_h * 0.05, rect.w, rect.h),
                        fill: Some(shade(PALETTE[i % PALETTE.len()], 0.6)),
                        stroke: None,
                        radius: 0.0,
                        text: None,
                    }));
                    at += sweep;
                }
            }
            let mut at = 0.0f32;
            for (i, v) in vals.iter().enumerate() {
                if *v <= 0.0 {
                    continue;
                }
                let sweep = (*v / total) as f32 * 360.0;
                out.push(Element::Shape(Shape {
                    kind: ShapeKind::Wedge {
                        start: at,
                        end: at + sweep,
                    },
                    rect,
                    fill: Some(PALETTE[i % PALETTE.len()]),
                    stroke: None,
                    radius: 0.0,
                    text: None,
                }));
                at += sweep;
            }
        }
        ChartKind::Radar => {
            let n = d
                .categories
                .len()
                .max(d.series.iter().map(|s| s.values.len()).max().unwrap_or(0));
            if n < 3 || d.series.is_empty() {
                return out;
            }
            let max = d
                .series
                .iter()
                .flat_map(|s| s.values.iter().copied())
                .fold(0.0, f64::max);
            let top_v = nice_max(max);
            let ry = plot_h * 0.36;
            let rx = ry / aspect;
            let (cx, cy) = (frame.x + frame.w / 2.0, top + plot_h / 2.0);
            let at = |i: usize, f: f32| {
                let a = std::f32::consts::TAU * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
                (cx + rx * f * a.cos(), cy + ry * f * a.sin())
            };
            for ring in 1..=4 {
                let f = ring as f32 / 4.0;
                out.push(Element::Shape(Shape {
                    kind: ShapeKind::Ellipse,
                    rect: Rect::new(cx - rx * f, cy - ry * f, rx * f * 2.0, ry * f * 2.0),
                    fill: None,
                    stroke: Some((grid, 0.002)),
                    radius: 0.0,
                    text: None,
                }));
            }
            for i in 0..n {
                out.push(seg_line((cx, cy), at(i, 1.0), grid));
                let (lx, ly) = at(i, 1.16);
                out.push(text(
                    Rect::new(lx - 0.07, ly - 0.03, 0.14, 0.06),
                    &d.categories.get(i).cloned().unwrap_or_default(),
                    0.035,
                    ink,
                    HAlign::Center,
                    false,
                ));
            }
            for (si, s) in d.series.iter().enumerate() {
                let col = color_of(d, si);
                let pts: Vec<(f32, f32)> = (0..n)
                    .map(|i| at(i, (s.values.get(i).copied().unwrap_or(0.0) / top_v) as f32))
                    .collect();
                if d.filled {
                    for i in 0..n {
                        let (a, b) = (pts[i], pts[(i + 1) % n]);
                        out.push(quad_shape(
                            [(cx, cy), a, b, b],
                            Color(col.0, col.1, col.2, 110),
                        ));
                    }
                }
                for i in 0..n {
                    out.push(seg_line(pts[i], pts[(i + 1) % n], col));
                }
            }
        }
        ChartKind::Stock => {
            let n = d
                .categories
                .len()
                .max(d.series.iter().map(|s| s.values.len()).max().unwrap_or(0));
            if n == 0 || d.series.len() < 2 {
                return out;
            }
            let val = |si: usize, c: usize| d.series[si].values.get(c).copied().unwrap_or(0.0);
            let (o, h, l, cl) = if d.series.len() >= 4 {
                (Some(0), 1, 2, 3)
            } else {
                (None, 0, 1, d.series.len() - 1)
            };
            let lo = (0..n).map(|c| val(l, c)).fold(f64::MAX, f64::min);
            let hi = (0..n).map(|c| val(h, c)).fold(f64::MIN, f64::max);
            let pad = ((hi - lo) * 0.08).max(1e-9);
            let (y0, y1) = (lo - pad, hi + pad);
            let label_w = frame.w * 0.09;
            let cat_h = fh * 0.08;
            let (px, py, pw, ph) = (frame.x + label_w, top, frame.w - label_w, plot_h - cat_h);
            for step in 0..=4 {
                let f = step as f32 / 4.0;
                let gy = py + ph - ph * f;
                out.push(rect_shape(Rect::new(px, gy, pw, 0.0025), grid));
                out.push(text(
                    Rect::new(frame.x, gy - cat_h / 2.0, label_w * 0.92, cat_h),
                    &fmt_num((y0 + (y1 - y0) * f as f64 * 10.0).round() / 10.0),
                    cat_h * 0.55,
                    ink,
                    HAlign::Right,
                    false,
                ));
            }
            let slot = pw / n as f32;
            let yf = |v: f64| py + ph - ph * ((v - y0) / (y1 - y0)) as f32;
            for c in 0..n {
                let cx = px + slot * (c as f32 + 0.5);
                out.push(text(
                    Rect::new(px + slot * c as f32, py + ph, slot, cat_h),
                    &d.categories.get(c).cloned().unwrap_or_default(),
                    cat_h * 0.55,
                    ink,
                    HAlign::Center,
                    false,
                ));
                let (top_y, bot_y) = (yf(val(h, c)), yf(val(l, c)));
                out.push(rect_shape(
                    Rect::new(cx - 0.0015, top_y, 0.003, (bot_y - top_y).max(0.001)),
                    ink,
                ));
                let wide = slot * 0.5;
                if let Some(oi) = o {
                    let (a, b) = (yf(val(oi, c)), yf(val(cl, c)));
                    let up = val(cl, c) >= val(oi, c);
                    let col = if up { PALETTE[1] } else { PALETTE[2] };
                    out.push(rect_shape(
                        Rect::new(cx - wide / 2.0, a.min(b), wide, (a - b).abs().max(0.002)),
                        col,
                    ));
                } else {
                    let y = yf(val(cl, c));
                    out.push(rect_shape(
                        Rect::new(cx, y - 0.0015, wide / 2.0, 0.003),
                        ink,
                    ));
                }
            }
        }
        ChartKind::Surface => {
            let rows = d.series.len();
            let cols = d
                .categories
                .len()
                .max(d.series.iter().map(|s| s.values.len()).max().unwrap_or(0));
            if rows == 0 || cols == 0 {
                return out;
            }
            let max = d
                .series
                .iter()
                .flat_map(|s| s.values.iter().copied())
                .fold(f64::MIN, f64::max);
            let min = d
                .series
                .iter()
                .flat_map(|s| s.values.iter().copied())
                .fold(f64::MAX, f64::min);
            let ramp = [
                PALETTE[0], PALETTE[1], PALETTE[4], PALETTE[3], PALETTE[6], PALETTE[2],
            ];
            let (cw, ch) = (frame.w / cols as f32, plot_h / rows as f32);
            for (r, s) in d.series.iter().enumerate() {
                for c in 0..cols {
                    let v = s.values.get(c).copied().unwrap_or(min);
                    let t = if max > min {
                        ((v - min) / (max - min)) as f32
                    } else {
                        0.0
                    };
                    let band = ((t * ramp.len() as f32) as usize).min(ramp.len() - 1);
                    out.push(rect_shape(
                        Rect::new(
                            frame.x + cw * c as f32,
                            top + ch * r as f32,
                            cw * 1.002,
                            ch * 1.002,
                        ),
                        ramp[band],
                    ));
                }
            }
        }
        ChartKind::Scatter | ChartKind::Bubble => {
            let pts: Vec<(usize, f64, f64)> =
                d.series
                    .iter()
                    .enumerate()
                    .flat_map(|(si, s)| {
                        s.values.iter().enumerate().map(move |(i, y)| {
                            (si, s.xs.get(i).copied().unwrap_or(i as f64 + 1.0), *y)
                        })
                    })
                    .collect();
            if pts.is_empty() {
                return out;
            }
            let (xmin, xmax) = pts
                .iter()
                .fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
            let (ymin, ymax) = pts
                .iter()
                .fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.2), a.1.max(p.2)));
            let (x0, x1) = (xmin.min(0.0), nice_max(xmax.max(1e-9)));
            let (y0, y1) = (ymin.min(0.0), nice_max(ymax.max(1e-9)));
            let label_w = frame.w * 0.09;
            let cat_h = fh * 0.08;
            let (px, py, pw, ph) = (frame.x + label_w, top, frame.w - label_w, plot_h - cat_h);
            for step in 0..=4 {
                let f = step as f32 / 4.0;
                let gy = py + ph - ph * f;
                out.push(rect_shape(Rect::new(px, gy, pw, 0.0025), grid));
                out.push(text(
                    Rect::new(frame.x, gy - cat_h / 2.0, label_w * 0.92, cat_h),
                    &fmt_num(y0 + (y1 - y0) * f as f64),
                    cat_h * 0.55,
                    ink,
                    HAlign::Right,
                    false,
                ));
                out.push(text(
                    Rect::new(px + pw * f - frame.w * 0.05, py + ph, frame.w * 0.1, cat_h),
                    &fmt_num(x0 + (x1 - x0) * f as f64),
                    cat_h * 0.55,
                    ink,
                    HAlign::Center,
                    false,
                ));
            }
            let at = |x: f64, y: f64| {
                (
                    px + pw * ((x - x0) / (x1 - x0)) as f32,
                    py + ph - ph * ((y - y0) / (y1 - y0)) as f32,
                )
            };
            for (si, s) in d.series.iter().enumerate() {
                let col = color_of(d, si);
                let line: Vec<(f32, f32)> = s
                    .values
                    .iter()
                    .enumerate()
                    .map(|(i, y)| at(s.xs.get(i).copied().unwrap_or(i as f64 + 1.0), *y))
                    .collect();
                if d.lines {
                    for w in line.windows(2) {
                        let ((xa, ya), (xb, yb)) = (w[0], w[1]);
                        let (l, r) = if xa <= xb {
                            ((xa, ya), (xb, yb))
                        } else {
                            ((xb, yb), (xa, ya))
                        };
                        let kind = if r.1 <= l.1 {
                            ShapeKind::LineUp
                        } else {
                            ShapeKind::Line
                        };
                        out.push(line_shape(
                            kind,
                            Rect::new(
                                l.0,
                                l.1.min(r.1),
                                (r.0 - l.0).max(0.0005),
                                (r.1 - l.1).abs().max(0.0005),
                            ),
                            col,
                            0.006,
                        ));
                    }
                }
                let biggest = d
                    .series
                    .iter()
                    .flat_map(|s| s.sizes.iter().copied())
                    .fold(0.0, f64::max);
                for (i, (x, y)) in line.iter().enumerate() {
                    let r = if d.kind == ChartKind::Bubble && biggest > 0.0 {
                        0.012
                            + 0.07
                                * (s.sizes.get(i).copied().unwrap_or(0.0) / biggest).sqrt() as f32
                    } else {
                        0.012
                    };
                    let (rw, rh) = (r / aspect, r);
                    let col = if d.kind == ChartKind::Bubble {
                        Color(col.0, col.1, col.2, 170)
                    } else {
                        col
                    };
                    out.push(Element::Shape(Shape {
                        kind: ShapeKind::Ellipse,
                        rect: Rect::new(x - rw, y - rh, rw * 2.0, rh * 2.0),
                        fill: Some(col),
                        stroke: None,
                        radius: 0.0,
                        text: None,
                    }));
                }
            }
        }
        ChartKind::Column | ChartKind::Line | ChartKind::Bar | ChartKind::Area => {
            let n = d
                .categories
                .len()
                .max(d.series.iter().map(|s| s.values.len()).max().unwrap_or(0));
            if n == 0 || d.series.is_empty() {
                return out;
            }
            let horizontal = d.kind == ChartKind::Bar;
            let max = (0..n)
                .map(|c| {
                    if d.stacked {
                        d.series
                            .iter()
                            .map(|s| s.values.get(c).copied().unwrap_or(0.0).max(0.0))
                            .sum::<f64>()
                    } else {
                        d.series
                            .iter()
                            .map(|s| s.values.get(c).copied().unwrap_or(0.0))
                            .fold(0.0, f64::max)
                    }
                })
                .fold(0.0, f64::max);
            let top_v = nice_max(max);
            // the plot area, leaving room for value labels (left) and category labels (below)
            let label_w = frame.w * 0.09;
            let cat_h = fh * 0.08;
            let (px, py, pw, ph) = if horizontal {
                (
                    frame.x + frame.w * 0.16,
                    top,
                    frame.w * 0.82,
                    plot_h - cat_h,
                )
            } else {
                (frame.x + label_w, top, frame.w - label_w, plot_h - cat_h)
            };
            // 3-D charts keep their front faces inside the plot and push depth up and to the right
            let (ddx, ddy) = if d.depth {
                (0.014f32, -0.024f32)
            } else {
                (0.0, 0.0)
            };
            let (py, pw, ph) = (py - ddy, pw - ddx, ph + ddy);
            // gridlines and value labels, 4 steps
            for step in 0..=4 {
                let f = step as f32 / 4.0;
                let v = top_v * f as f64;
                if horizontal {
                    let gx = px + pw * f;
                    out.push(rect_shape(Rect::new(gx, py, 0.0015, ph), grid));
                    out.push(text(
                        Rect::new(gx - frame.w * 0.05, py + ph, frame.w * 0.1, cat_h),
                        &fmt_num(v),
                        cat_h * 0.55,
                        ink,
                        HAlign::Center,
                        false,
                    ));
                } else {
                    let gy = py + ph - ph * f;
                    out.push(rect_shape(Rect::new(px, gy, pw, 0.0025), grid));
                    out.push(text(
                        Rect::new(frame.x, gy - cat_h / 2.0, label_w * 0.92, cat_h),
                        &fmt_num(v),
                        cat_h * 0.55,
                        ink,
                        HAlign::Right,
                        false,
                    ));
                }
            }
            let slot = if horizontal {
                ph / n as f32
            } else {
                pw / n as f32
            };
            let sers = d.series.len();
            for c in 0..n {
                // category label
                let name = d.categories.get(c).cloned().unwrap_or_default();
                if horizontal {
                    out.push(text(
                        Rect::new(frame.x, py + slot * c as f32, frame.w * 0.15, slot),
                        &name,
                        (slot * 0.4).min(0.05),
                        ink,
                        HAlign::Right,
                        false,
                    ));
                } else {
                    let lx = if d.kind == ChartKind::Area {
                        // area charts run edge to edge: the points sit on the ticks
                        px + pw
                            * if n > 1 {
                                c as f32 / (n - 1) as f32
                            } else {
                                0.5
                            }
                            - slot / 2.0
                    } else {
                        px + slot * c as f32
                    };
                    out.push(text(
                        Rect::new(lx, py + ph, slot, cat_h),
                        &name,
                        cat_h * 0.55,
                        ink,
                        HAlign::Center,
                        false,
                    ));
                }
                if matches!(d.kind, ChartKind::Line | ChartKind::Area) {
                    continue;
                }
                let band = slot * 0.7;
                let mut stack = 0.0f64;
                for (si, s) in d.series.iter().enumerate() {
                    let v = s.values.get(c).copied().unwrap_or(0.0).max(0.0);
                    let (lo, hi, lane, lanes) = if d.stacked {
                        (stack, stack + v, 0, 1)
                    } else {
                        (0.0, v, si, sers)
                    };
                    stack += v;
                    let lane_w = band / lanes as f32;
                    let off = slot * 0.15 + lane_w * lane as f32;
                    let (f0, f1) = ((lo / top_v) as f32, (hi / top_v) as f32);
                    let r = if horizontal {
                        Rect::new(
                            px + pw * f0,
                            py + slot * c as f32 + off,
                            pw * (f1 - f0),
                            lane_w,
                        )
                    } else {
                        Rect::new(
                            px + slot * c as f32 + off,
                            py + ph - ph * f1,
                            lane_w,
                            ph * (f1 - f0),
                        )
                    };
                    if r.w > 0.0 && r.h > 0.0 {
                        let col = color_of(d, si);
                        if d.depth {
                            // top face (lighter) and right face (darker)
                            out.push(quad_shape(
                                [
                                    (r.x, r.y),
                                    (r.x + ddx, r.y + ddy),
                                    (r.x + r.w + ddx, r.y + ddy),
                                    (r.x + r.w, r.y),
                                ],
                                shade(col, 1.25),
                            ));
                            out.push(quad_shape(
                                [
                                    (r.x + r.w, r.y),
                                    (r.x + r.w + ddx, r.y + ddy),
                                    (r.x + r.w + ddx, r.y + r.h + ddy),
                                    (r.x + r.w, r.y + r.h),
                                ],
                                shade(col, 0.7),
                            ));
                        }
                        out.push(rect_shape(r, col));
                    }
                }
            }
            if d.kind == ChartKind::Area && n >= 2 {
                let xs: Vec<f32> = (0..n)
                    .map(|c| px + pw * c as f32 / (n - 1) as f32)
                    .collect();
                let y_of = |v: f64| py + ph - ph * (v / top_v) as f32;
                let mut lower = vec![0.0f64; n];
                for (si, s) in d.series.iter().enumerate() {
                    let col = color_of(d, si);
                    let upper: Vec<f64> = (0..n)
                        .map(|c| {
                            let v = s.values.get(c).copied().unwrap_or(0.0).max(0.0);
                            if d.stacked {
                                lower[c] + v
                            } else {
                                v
                            }
                        })
                        .collect();
                    for c in 0..n - 1 {
                        let seg = |off: (f32, f32), colour: Color| {
                            quad_shape(
                                [
                                    (xs[c] + off.0, y_of(upper[c]) + off.1),
                                    (xs[c + 1] + off.0, y_of(upper[c + 1]) + off.1),
                                    (xs[c + 1] + off.0, y_of(lower[c + 1]) + off.1),
                                    (xs[c] + off.0, y_of(lower[c]) + off.1),
                                ],
                                colour,
                            )
                        };
                        if d.depth {
                            out.push(seg((ddx, ddy), shade(col, 0.6)));
                        }
                        out.push(seg((0.0, 0.0), col));
                    }
                    if d.stacked {
                        lower = upper;
                    }
                }
            }
            if d.kind == ChartKind::Line {
                for (si, s) in d.series.iter().enumerate() {
                    let pts: Vec<(f32, f32)> = (0..n)
                        .map(|c| {
                            let v = s.values.get(c).copied().unwrap_or(0.0);
                            (
                                px + slot * (c as f32 + 0.5),
                                py + ph - ph * (v / top_v) as f32,
                            )
                        })
                        .collect();
                    let col = color_of(d, si);
                    if d.depth {
                        for w in pts.windows(2) {
                            let ((x0, y0), (x1, y1)) = (w[0], w[1]);
                            let kind = if y1 <= y0 {
                                ShapeKind::LineUp
                            } else {
                                ShapeKind::Line
                            };
                            let r = Rect::new(
                                x0 + ddx,
                                y0.min(y1) + ddy,
                                x1 - x0,
                                (y1 - y0).abs().max(0.0005),
                            );
                            out.push(line_shape(kind, r, shade(col, 0.6), 0.008));
                        }
                    }
                    for w in pts.windows(2) {
                        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
                        let kind = if y1 <= y0 {
                            ShapeKind::LineUp
                        } else {
                            ShapeKind::Line
                        };
                        let r = Rect::new(x0, y0.min(y1), x1 - x0, (y1 - y0).abs().max(0.0005));
                        out.push(line_shape(kind, r, col, 0.008));
                    }
                    for (x, y) in &pts {
                        let (rw, rh) = (0.012 / aspect, 0.012);
                        out.push(Element::Shape(Shape {
                            kind: ShapeKind::Ellipse,
                            rect: Rect::new(x - rw, y - rh, rw * 2.0, rh * 2.0),
                            fill: Some(col),
                            stroke: None,
                            radius: 0.0,
                            text: None,
                        }));
                    }
                }
            }
            if !d.overlay.is_empty() {
                // a combo chart's lines, on the right-hand axis when it has one
                let omax = d
                    .overlay
                    .iter()
                    .flat_map(|s| s.values.iter().copied())
                    .fold(0.0, f64::max);
                let ov = if d.secondary { nice_max(omax) } else { top_v };
                if d.secondary {
                    for step in 0..=4 {
                        let f = step as f32 / 4.0;
                        out.push(text(
                            Rect::new(
                                px + pw + 0.002,
                                py + ph - ph * f - cat_h / 2.0,
                                label_w,
                                cat_h,
                            ),
                            &fmt_num(ov * f as f64),
                            cat_h * 0.55,
                            ink,
                            HAlign::Left,
                            false,
                        ));
                    }
                }
                for (oi, s) in d.overlay.iter().enumerate() {
                    let col = s
                        .color
                        .unwrap_or(PALETTE[(d.series.len() + oi) % PALETTE.len()]);
                    let pts: Vec<(f32, f32)> = (0..n)
                        .map(|c| {
                            let v = s.values.get(c).copied().unwrap_or(0.0);
                            (px + slot * (c as f32 + 0.5), py + ph - ph * (v / ov) as f32)
                        })
                        .collect();
                    for w in pts.windows(2) {
                        out.push(seg_line(w[0], w[1], col));
                    }
                    for (x, y) in &pts {
                        let (rw, rh) = (0.012 / aspect, 0.012);
                        out.push(Element::Shape(Shape {
                            kind: ShapeKind::Ellipse,
                            rect: Rect::new(x - rw, y - rh, rw * 2.0, rh * 2.0),
                            fill: Some(col),
                            stroke: None,
                            radius: 0.0,
                            text: None,
                        }));
                    }
                }
            }
        }
    }
    out
}
