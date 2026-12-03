//! SmartArt without a saved drawing: the diagram's data (its nodes and how they nest) drawn in the layout
//! family its layout definition names. The common families are covered: list, process, cycle, hierarchy
//! and matrix; any other layout is reported so the slide can be flattened instead.

use crate::model::*;
use roxmltree::{Document, Node};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    List,
    VerticalList,
    Process,
    Cycle,
    Hierarchy,
    Matrix,
}

/// The family a layout definition id belongs to (`urn:microsoft.com/office/officeart/2005/8/layout/cycle2`).
pub fn family_of(layout_id: &str) -> Option<Family> {
    let name = layout_id
        .rsplit('/')
        .next()
        .unwrap_or(layout_id)
        .to_lowercase();
    let has = |k: &str| name.contains(k);
    Some(if has("cycle") || has("radial") || has("gear") {
        Family::Cycle
    } else if has("hierarchy") || has("orgchart") || has("tree") {
        Family::Hierarchy
    } else if has("matrix") {
        Family::Matrix
    } else if has("process") || has("chevron") || has("arrow") || has("equation") || has("flow") {
        Family::Process
    } else if has("vlist") || has("vertical") {
        Family::VerticalList
    } else if has("list") || name == "default" || has("block") {
        Family::List
    } else {
        return None;
    })
}

/// One node of the diagram with its children, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct DiagramNode {
    pub text: String,
    pub children: Vec<DiagramNode>,
}

fn text_of(pt: Node) -> String {
    pt.descendants()
        .filter(|n| {
            n.is_element()
                && n.tag_name().name() == "t"
                && n.parent().is_some_and(|p| p.tag_name().name() == "r")
        })
        .filter_map(|n| n.text())
        .collect::<Vec<_>>()
        .join("")
}

/// The diagram's top-level nodes (the children of the document point), each with its descendants.
pub fn parse_data(xml: &str) -> Option<Vec<DiagramNode>> {
    let doc = Document::parse(xml).ok()?;
    let mut texts: HashMap<String, String> = HashMap::new();
    let mut doc_id = String::new();
    for pt in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "pt")
    {
        let id = pt.attribute("modelId")?.to_owned();
        match pt.attribute("type").unwrap_or("node") {
            "doc" => doc_id = id,
            "node" => {
                texts.insert(id, text_of(pt));
            }
            _ => {}
        }
    }
    let mut kids: HashMap<String, Vec<(u32, String)>> = HashMap::new();
    for c in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "cxn")
    {
        if c.attribute("type").is_some_and(|t| t != "parOf") {
            continue;
        }
        let (Some(src), Some(dst)) = (c.attribute("srcId"), c.attribute("destId")) else {
            continue;
        };
        if !texts.contains_key(dst) {
            continue;
        }
        let order = c
            .attribute("srcOrd")
            .and_then(|o| o.parse().ok())
            .unwrap_or(0);
        kids.entry(src.to_owned())
            .or_default()
            .push((order, dst.to_owned()));
    }
    fn build(
        id: &str,
        texts: &HashMap<String, String>,
        kids: &HashMap<String, Vec<(u32, String)>>,
        depth: usize,
    ) -> DiagramNode {
        let mut ch: Vec<(u32, String)> = kids.get(id).cloned().unwrap_or_default();
        ch.sort();
        DiagramNode {
            text: texts.get(id).cloned().unwrap_or_default(),
            children: if depth > 12 {
                Vec::new()
            } else {
                ch.iter()
                    .map(|(_, c)| build(c, texts, kids, depth + 1))
                    .collect()
            },
        }
    }
    let mut top: Vec<(u32, String)> = kids.get(&doc_id).cloned().unwrap_or_default();
    top.sort();
    let nodes: Vec<DiagramNode> = top
        .iter()
        .map(|(_, c)| build(c, &texts, &kids, 0))
        .collect();
    (!nodes.is_empty()).then_some(nodes)
}

fn boxed(rect: Rect, text: &str, fill: Color, kind: ShapeKind, size: f32) -> Element {
    let mut tb = TextBox::new(
        rect,
        vec![Paragraph {
            runs: vec![{
                let mut r = Run::new(text).sized(size).colored(Color::WHITE);
                r.bold = true;
                r
            }],
            align: Some(HAlign::Center),
            ..Default::default()
        }],
    );
    tb.autofit = AutoFit::Shrink;
    tb.valign = VAlign::Middle;
    tb.padding = 0.04;
    Element::Shape(Shape {
        kind,
        rect,
        fill: Some(fill),
        stroke: None,
        radius: 0.12,
        text: Some(tb),
    })
}

fn line(a: (f32, f32), b: (f32, f32), color: Color) -> Element {
    let (l, r) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let kind = if r.1 <= l.1 {
        ShapeKind::LineUp
    } else {
        ShapeKind::Line
    };
    Element::Shape(Shape {
        kind,
        rect: Rect::new(
            l.0,
            l.1.min(r.1),
            (r.0 - l.0).max(0.0005),
            (r.1 - l.1).abs().max(0.0005),
        ),
        fill: None,
        stroke: Some((color, 0.006)),
        radius: 0.0,
        text: None,
    })
}

/// Draw the nodes in `family` inside `frame` (fractions of the slide); `aspect` is the slide's width over height.
pub fn draw(
    family: Family,
    nodes: &[DiagramNode],
    frame: Rect,
    aspect: f32,
    palette: &[Color],
) -> Vec<Element> {
    let col = |i: usize| palette[i % palette.len().max(1)];
    let n = nodes.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let text_size = (frame.h * 0.12).min(0.06);
    match family {
        Family::List => {
            let cols = ((n as f32 * frame.w * aspect / frame.h).sqrt().ceil() as usize).clamp(1, n);
            let rows = n.div_ceil(cols);
            let (gx, gy) = (frame.w * 0.03, frame.h * 0.05);
            let (w, h) = (
                (frame.w - gx * (cols - 1) as f32) / cols as f32,
                (frame.h - gy * (rows - 1) as f32) / rows as f32,
            );
            for (i, nd) in nodes.iter().enumerate() {
                let (c, r) = (i % cols, i / cols);
                out.push(boxed(
                    Rect::new(
                        frame.x + c as f32 * (w + gx),
                        frame.y + r as f32 * (h + gy),
                        w,
                        h,
                    ),
                    &nd.text,
                    col(i),
                    ShapeKind::RoundRect,
                    text_size,
                ));
            }
        }
        Family::VerticalList => {
            let gap = frame.h * 0.04;
            let h = (frame.h - gap * (n - 1) as f32) / n as f32;
            for (i, nd) in nodes.iter().enumerate() {
                out.push(boxed(
                    Rect::new(frame.x, frame.y + i as f32 * (h + gap), frame.w, h),
                    &nd.text,
                    col(i),
                    ShapeKind::RoundRect,
                    text_size,
                ));
            }
        }
        Family::Process => {
            let arrow_w = frame.w * 0.04;
            let w = (frame.w - arrow_w * 1.6 * (n - 1) as f32) / n as f32;
            let h = (frame.h * 0.5).min(w * aspect);
            let y = frame.y + (frame.h - h) / 2.0;
            for (i, nd) in nodes.iter().enumerate() {
                let x = frame.x + i as f32 * (w + arrow_w * 1.6);
                out.push(boxed(
                    Rect::new(x, y, w, h),
                    &nd.text,
                    col(i),
                    ShapeKind::RoundRect,
                    text_size,
                ));
                if i + 1 < n {
                    out.push(Element::Shape(Shape {
                        kind: ShapeKind::Quad([0.0, 0.0, 1.0, 0.5, 0.0, 1.0, 0.0, 1.0]),
                        rect: Rect::new(x + w + arrow_w * 0.3, y + h * 0.35, arrow_w, h * 0.3),
                        fill: Some(Color(120, 120, 120, 255)),
                        stroke: None,
                        radius: 0.0,
                        text: None,
                    }));
                }
            }
        }
        Family::Cycle => {
            let (cx, cy) = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
            let ry = frame.h * 0.34;
            let rx = ry / aspect;
            let node_h = (frame.h * 0.22).min(ry * 1.2);
            let node_w = node_h / aspect * 1.6;
            let pos: Vec<(f32, f32)> = (0..n)
                .map(|i| {
                    let a =
                        std::f32::consts::TAU * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
                    (cx + rx * a.cos(), cy + ry * a.sin())
                })
                .collect();
            if n > 1 {
                for i in 0..n {
                    out.push(line(pos[i], pos[(i + 1) % n], Color(150, 150, 150, 255)));
                }
            }
            for (i, nd) in nodes.iter().enumerate() {
                out.push(boxed(
                    Rect::new(
                        pos[i].0 - node_w / 2.0,
                        pos[i].1 - node_h / 2.0,
                        node_w,
                        node_h,
                    ),
                    &nd.text,
                    col(i),
                    ShapeKind::Ellipse,
                    text_size * 0.8,
                ));
            }
        }
        Family::Matrix => {
            let cols = if n <= 4 { 2 } else { 3 };
            let rows = n.div_ceil(cols);
            let (gx, gy) = (frame.w * 0.02, frame.h * 0.03);
            let (w, h) = (
                (frame.w - gx * (cols - 1) as f32) / cols as f32,
                (frame.h - gy * (rows - 1) as f32) / rows as f32,
            );
            for (i, nd) in nodes.iter().enumerate() {
                let (c, r) = (i % cols, i / cols);
                out.push(boxed(
                    Rect::new(
                        frame.x + c as f32 * (w + gx),
                        frame.y + r as f32 * (h + gy),
                        w,
                        h,
                    ),
                    &nd.text,
                    col(i),
                    ShapeKind::Rect,
                    text_size,
                ));
            }
        }
        Family::Hierarchy => {
            // levels down the slide; a node sits above the middle of its children
            fn depth(n: &DiagramNode) -> usize {
                1 + n.children.iter().map(depth).max().unwrap_or(0)
            }
            fn leaves(n: &DiagramNode) -> usize {
                if n.children.is_empty() {
                    1
                } else {
                    n.children.iter().map(leaves).sum()
                }
            }
            let levels = nodes.iter().map(depth).max().unwrap_or(1);
            let total_leaves: usize = nodes.iter().map(leaves).sum();
            let slot_w = frame.w / total_leaves as f32;
            let level_h = frame.h / levels as f32;
            let node_h = level_h * 0.5;
            #[allow(clippy::too_many_arguments)]
            fn place(
                n: &DiagramNode,
                lvl: usize,
                first_leaf: usize,
                frame: Rect,
                slot_w: f32,
                level_h: f32,
                node_h: f32,
                size: f32,
                palette: &[Color],
                out: &mut Vec<Element>,
                lines: &mut Vec<Element>,
            ) -> (f32, usize) {
                let span = leaves(n);
                let mut cx = frame.x + slot_w * (first_leaf as f32 + span as f32 / 2.0);
                let y = frame.y + lvl as f32 * level_h + (level_h - node_h) / 2.0;
                let mut at = first_leaf;
                let mut child_xs = Vec::new();
                for c in &n.children {
                    let (x, used) = place(
                        c,
                        lvl + 1,
                        at,
                        frame,
                        slot_w,
                        level_h,
                        node_h,
                        size,
                        palette,
                        out,
                        lines,
                    );
                    child_xs.push(x);
                    at += used;
                }
                if let (Some(a), Some(b)) = (child_xs.first(), child_xs.last()) {
                    cx = (a + b) / 2.0;
                    for x in &child_xs {
                        lines.push(line(
                            (cx, y + node_h),
                            (*x, y + level_h),
                            Color(150, 150, 150, 255),
                        ));
                    }
                }
                let w = (slot_w * span as f32 * 0.9)
                    .min(slot_w * 0.9)
                    .max(slot_w * 0.6);
                out.push(boxed(
                    Rect::new(cx - w / 2.0, y, w, node_h),
                    &n.text,
                    palette[lvl % palette.len()],
                    ShapeKind::RoundRect,
                    size,
                ));
                (cx, span)
            }
            let (mut boxes, mut lines) = (Vec::new(), Vec::new());
            let mut at = 0;
            for nd in nodes {
                let (_, used) = place(
                    nd,
                    0,
                    at,
                    frame,
                    slot_w,
                    level_h,
                    node_h,
                    text_size * 0.8,
                    palette,
                    &mut boxes,
                    &mut lines,
                );
                at += used;
            }
            out.extend(lines);
            out.extend(boxes);
        }
    }
    out
}
