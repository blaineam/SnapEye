//! Basic charts (bar, column, stacked, line, pie) drawn natively from their numbers, so an imported
//! chart stays crisp at any size and its text stays text. The result is ordinary slide elements.

use crate::model::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartKind {
    /// Vertical bars.
    Column,
    /// Horizontal bars.
    Bar,
    Line,
    Pie,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub values: Vec<f64>,
    pub color: Option<Color>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartData {
    pub kind: ChartKind,
    pub stacked: bool,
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
    } else if d.series.len() > 1 {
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
        ChartKind::Column | ChartKind::Line | ChartKind::Bar => {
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
                    out.push(text(
                        Rect::new(px + slot * c as f32, py + ph, slot, cat_h),
                        &name,
                        cat_h * 0.55,
                        ink,
                        HAlign::Center,
                        false,
                    ));
                }
                if d.kind == ChartKind::Line {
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
                        out.push(rect_shape(r, color_of(d, si)));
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
        }
    }
    out
}
