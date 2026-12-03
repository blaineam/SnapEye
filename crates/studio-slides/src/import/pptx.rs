//! PowerPoint (.pptx) import: parsed from the open OOXML format into the slide model. Slides,
//! layouts and masters (position, size and background inheritance), theme colours and fonts,
//! text runs, shapes with basic geometry, pictures, group shapes, notes, slide order and simple
//! transitions. What is not drawn faithfully (tables, charts, SmartArt, video, WordArt, vector
//! pictures) is listed in [`Deck::warnings`] so the UI can offer the flattened-image fallback.

use crate::anim::{Build, BuildEffect, Edge, Emphasis, TextPart};
use std::collections::HashMap;
use std::io::{Read, Seek};

use roxmltree::{Document, Node};

use crate::model::*;

#[derive(Debug, thiserror::Error)]
pub enum PptxError {
    #[error("not a PowerPoint file: {0}")]
    NotPptx(String),
    #[error("the file is damaged: {0}")]
    Damaged(String),
}

const EMU_PER_PT: f32 = 12700.0;

type Rels = HashMap<String, (String, String)>; // id -> (type suffix, resolved target path)

/// One part larger than this is refused (a PPTX part is XML or a picture; 64 MiB is generous).
const MAX_PART_BYTES: u64 = 64 * 1024 * 1024;
/// All parts read from one file together.
const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

struct Pkg<R: Read + Seek> {
    zip: zip::ZipArchive<R>,
    read_total: u64,
}

impl<R: Read + Seek> Pkg<R> {
    fn bytes(&mut self, name: &str) -> Option<Vec<u8>> {
        // A deck is untrusted. Nothing is ever extracted to disk (parts are looked up by name and read
        // into memory), a part that declares more than the cap is refused, and the read itself is
        // capped too, because a lying header must not make us inflate a bomb.
        let f = self.zip.by_name(name.trim_start_matches('/')).ok()?;
        if f.size() > MAX_PART_BYTES || self.read_total.saturating_add(f.size()) > MAX_TOTAL_BYTES {
            return None;
        }
        let mut v = Vec::new();
        f.take(MAX_PART_BYTES + 1).read_to_end(&mut v).ok()?;
        if v.len() as u64 > MAX_PART_BYTES {
            return None;
        }
        self.read_total += v.len() as u64;
        Some(v)
    }
    fn text(&mut self, name: &str) -> Option<String> {
        String::from_utf8(self.bytes(name)?).ok()
    }
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map(|x| x.0).unwrap_or("")
}

fn resolve(base_dir: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_owned();
    }
    let mut parts: Vec<&str> = if base_dir.is_empty() {
        vec![]
    } else {
        base_dir.split('/').collect()
    };
    for seg in target.split('/') {
        match seg {
            ".." => {
                // a target that climbs out of the package refers to nothing
                if parts.pop().is_none() {
                    return "?outside-package".to_owned();
                }
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn rels_for<R: Read + Seek>(pkg: &mut Pkg<R>, part: &str) -> Rels {
    let dir = dir_of(part);
    let file = part.rsplit('/').next().unwrap_or(part);
    let path = if dir.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{dir}/_rels/{file}.rels")
    };
    let mut out = Rels::new();
    let Some(xml) = pkg.text(&path) else {
        return out;
    };
    let Ok(doc) = Document::parse(&xml) else {
        return out;
    };
    for n in doc.descendants().filter(|n| n.has_tag_name("Relationship")) {
        let (Some(id), Some(t), Some(target)) = (
            n.attribute("Id"),
            n.attribute("Type"),
            n.attribute("Target"),
        ) else {
            continue;
        };
        let ty = t.rsplit('/').next().unwrap_or(t).to_owned();
        let resolved = if n.attribute("TargetMode") == Some("External") {
            target.to_owned()
        } else {
            resolve(dir, target)
        };
        out.insert(id.to_owned(), (ty, resolved));
    }
    out
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

fn desc<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.descendants()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

fn num(n: Node, attr: &str) -> Option<f32> {
    n.attribute(attr)?.parse().ok()
}

#[derive(Default, Clone)]
struct Theme {
    colors: HashMap<String, Color>,
    major: String,
    minor: String,
}

fn parse_theme(xml: &str) -> Theme {
    let mut t = Theme::default();
    let Ok(doc) = Document::parse(xml) else {
        return t;
    };
    if let Some(cs) = desc(doc.root_element(), "clrScheme") {
        for c in cs.children().filter(|c| c.is_element()) {
            let name = c.tag_name().name().to_owned();
            if let Some(inner) = c.children().find(|x| x.is_element()) {
                let hex = inner
                    .attribute("val")
                    .filter(|_| inner.tag_name().name() == "srgbClr")
                    .or_else(|| inner.attribute("lastClr"));
                if let Some(col) = hex.and_then(Color::parse_hex) {
                    t.colors.insert(name, col);
                }
            }
        }
    }
    if let Some(fs) = desc(doc.root_element(), "fontScheme") {
        t.major = child(fs, "majorFont")
            .and_then(|m| child(m, "latin"))
            .and_then(|l| l.attribute("typeface"))
            .unwrap_or("")
            .to_owned();
        t.minor = child(fs, "minorFont")
            .and_then(|m| child(m, "latin"))
            .and_then(|l| l.attribute("typeface"))
            .unwrap_or("")
            .to_owned();
    }
    t
}

fn scheme_name(s: &str) -> &str {
    match s {
        "tx1" => "dk1",
        "bg1" => "lt1",
        "tx2" => "dk2",
        "bg2" => "lt2",
        o => o,
    }
}

fn lum_adjust(c: Color, lum_mod: Option<f32>, lum_off: Option<f32>) -> Color {
    if lum_mod.is_none() && lum_off.is_none() {
        return c;
    }
    let (r, g, b) = (c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    let (mut h, s) = if d == 0.0 {
        (0.0, 0.0)
    } else {
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if mx == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if mx == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h, s)
    };
    h *= 60.0;
    let l2 = (l * lum_mod.unwrap_or(1.0) + lum_off.unwrap_or(0.0)).clamp(0.0, 1.0);
    let cc = (1.0 - (2.0 * l2 - 1.0).abs()) * s;
    let x = cc * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l2 - cc / 2.0;
    let (r1, g1, b1) = match (h / 60.0) as u32 {
        0 => (cc, x, 0.0),
        1 => (x, cc, 0.0),
        2 => (0.0, cc, x),
        3 => (0.0, x, cc),
        4 => (x, 0.0, cc),
        _ => (cc, 0.0, x),
    };
    let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color(f(r1), f(g1), f(b1), c.3)
}

/// Resolve a colour element (srgbClr, schemeClr, sysClr, prstClr) with its modifiers.
fn resolve_color(n: Node, theme: &Theme) -> Option<Color> {
    let inner = n.children().find(|c| c.is_element())?;
    let base = match inner.tag_name().name() {
        "srgbClr" => Color::parse_hex(inner.attribute("val")?)?,
        "schemeClr" => *theme.colors.get(scheme_name(inner.attribute("val")?))?,
        "sysClr" => Color::parse_hex(inner.attribute("lastClr")?)?,
        "prstClr" => match inner.attribute("val")? {
            "black" => Color::BLACK,
            "white" => Color::WHITE,
            "red" => Color::rgb(255, 0, 0),
            "green" => Color::rgb(0, 128, 0),
            "blue" => Color::rgb(0, 0, 255),
            _ => return None,
        },
        _ => return None,
    };
    let pct = |name: &str| {
        child(inner, name)
            .and_then(|m| num(m, "val"))
            .map(|v| v / 100000.0)
    };
    let mut c = lum_adjust(base, pct("lumMod"), pct("lumOff"));
    // `tint` mixes toward white and `shade` toward black (table styles use them)
    if let Some(t) = pct("tint") {
        let m = |v: u8| (v as f32 * t + 255.0 * (1.0 - t)).round().clamp(0.0, 255.0) as u8;
        c = Color(m(c.0), m(c.1), m(c.2), c.3);
    }
    if let Some(s) = pct("shade") {
        let m = |v: u8| (v as f32 * s).round().clamp(0.0, 255.0) as u8;
        c = Color(m(c.0), m(c.1), m(c.2), c.3);
    }
    if let Some(a) = pct("alpha") {
        c.3 = (a * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    Some(c)
}

#[derive(Clone, Copy)]
struct Xf {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// Maps child coordinates of a group into slide EMU.
#[derive(Clone, Copy)]
struct GroupMap {
    off: (f32, f32),
    ext: (f32, f32),
    ch_off: (f32, f32),
    ch_ext: (f32, f32),
}

impl GroupMap {
    fn identity() -> Self {
        GroupMap {
            off: (0.0, 0.0),
            ext: (1.0, 1.0),
            ch_off: (0.0, 0.0),
            ch_ext: (1.0, 1.0),
        }
    }
    fn apply(&self, x: Xf) -> Xf {
        let sx = if self.ch_ext.0 == 0.0 {
            1.0
        } else {
            self.ext.0 / self.ch_ext.0
        };
        let sy = if self.ch_ext.1 == 0.0 {
            1.0
        } else {
            self.ext.1 / self.ch_ext.1
        };
        Xf {
            x: self.off.0 + (x.x - self.ch_off.0) * sx,
            y: self.off.1 + (x.y - self.ch_off.1) * sy,
            w: x.w * sx,
            h: x.h * sy,
        }
    }
}

fn xfrm_of(sp_pr: Node) -> Option<Xf> {
    let x =
        child(sp_pr, "xfrm").or_else(|| child(sp_pr, "grpSpPr").and_then(|g| child(g, "xfrm")))?;
    let off = child(x, "off")?;
    let ext = child(x, "ext")?;
    Some(Xf {
        x: num(off, "x")?,
        y: num(off, "y")?,
        w: num(ext, "cx")?,
        h: num(ext, "cy")?,
    })
}

#[derive(Clone, Default)]
struct Placeholder {
    ty: String,
    idx: Option<String>,
    xf: Option<Xf>,
    size_pt: Option<f32>,
    color: Option<Color>,
    bold: Option<bool>,
    align: Option<HAlign>,
}

fn ph_of(sp: Node) -> Option<(String, Option<String>)> {
    let ph = desc(child(sp, "nvSpPr")?, "ph")?;
    Some((
        ph.attribute("type").unwrap_or("body").to_owned(),
        ph.attribute("idx").map(str::to_owned),
    ))
}

fn algn(a: &str) -> Option<HAlign> {
    match a {
        "l" | "just" => Some(HAlign::Left),
        "ctr" => Some(HAlign::Center),
        "r" => Some(HAlign::Right),
        _ => None,
    }
}

fn collect_placeholders(doc: &Document, theme: &Theme) -> Vec<Placeholder> {
    let mut out = Vec::new();
    for sp in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "sp")
    {
        let Some((ty, idx)) = ph_of(sp) else { continue };
        let mut p = Placeholder {
            ty,
            idx,
            ..Default::default()
        };
        if let Some(pr) = child(sp, "spPr") {
            p.xf = xfrm_of(pr);
        }
        if let Some(l1) = child(sp, "txBody")
            .and_then(|t| child(t, "lstStyle"))
            .and_then(|l| child(l, "lvl1pPr"))
        {
            p.align = l1.attribute("algn").and_then(algn);
            if let Some(d) = child(l1, "defRPr") {
                p.size_pt = num(d, "sz").map(|v| v / 100.0);
                p.bold = d.attribute("b").map(|b| b == "1");
                p.color = child(d, "solidFill").and_then(|f| resolve_color(f, theme));
            }
        }
        out.push(p);
    }
    out
}

fn same_ph(a: &Placeholder, ty: &str, idx: &Option<String>) -> bool {
    match (&a.idx, idx) {
        (Some(x), Some(y)) if x == y => true,
        _ => {
            a.ty == ty
                || (ty == "ctrTitle" && a.ty == "title")
                || (ty == "subTitle" && a.ty == "body")
        }
    }
}

/// Master text styles by placeholder kind: (size pt, colour, bold, align).
fn master_style(doc: &Document, ty: &str, theme: &Theme) -> Placeholder {
    let mut p = Placeholder::default();
    let key = if ty == "title" || ty == "ctrTitle" {
        "titleStyle"
    } else if ty == "body" || ty == "subTitle" || ty == "obj" {
        "bodyStyle"
    } else {
        "otherStyle"
    };
    if let Some(l1) = desc(doc.root_element(), key).and_then(|s| child(s, "lvl1pPr")) {
        p.align = l1.attribute("algn").and_then(algn);
        if let Some(d) = child(l1, "defRPr") {
            p.size_pt = num(d, "sz").map(|v| v / 100.0);
            p.bold = d.attribute("b").map(|b| b == "1");
            p.color = child(d, "solidFill").and_then(|f| resolve_color(f, theme));
        }
    }
    p
}

struct Ctx<'a, R: Read + Seek> {
    /// shape id (`p:cNvPr id`) to the range of slide elements it produced
    shape_ids: HashMap<u32, (usize, usize)>,
    table_styles: &'a HashMap<String, TableStyle>,
    pkg: &'a mut Pkg<R>,
    theme: &'a Theme,
    rels: &'a Rels,
    slide_w: f32,
    slide_h: f32,
    layout_ph: Vec<Placeholder>,
    master_ph: Vec<Placeholder>,
    master_doc_styles: &'a dyn Fn(&str) -> Placeholder,
    warnings: Vec<String>,
    slide_no: usize,
    default_text: Color,
}

fn rect_of(x: Xf, w: f32, h: f32) -> Rect {
    Rect::new(x.x / w, x.y / h, x.w / w, x.h / h)
}

fn fill_of(sp_pr: Node, theme: &Theme) -> (Option<Color>, bool) {
    // (colour, explicit no fill)
    if child(sp_pr, "noFill").is_some() {
        return (None, true);
    }
    if let Some(f) = child(sp_pr, "solidFill") {
        return (resolve_color(f, theme), false);
    }
    if let Some(g) = child(sp_pr, "gradFill") {
        // a gradient is approximated by its first stop
        if let Some(gs) = desc(g, "gs") {
            return (resolve_color(gs, theme), false);
        }
    }
    (None, false)
}

fn parse_text_body<R: Read + Seek>(
    ctx: &mut Ctx<R>,
    body: Node,
    ph: &Placeholder,
    style_color: Option<Color>,
    rect: Rect,
    dark_bg: bool,
) -> Option<TextBox> {
    let mut paragraphs = Vec::new();
    let default_color = ph.color.or(style_color).unwrap_or(if dark_bg {
        Color::WHITE
    } else {
        ctx.default_text
    });
    let base_pt = ph.size_pt.unwrap_or(18.0);
    for p in body
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "p")
    {
        let ppr = child(p, "pPr");
        let align = ppr
            .and_then(|n| n.attribute("algn"))
            .and_then(algn)
            .or(ph.align);
        let bullet = ppr
            .map(|n| child(n, "buChar").is_some() || child(n, "buAutoNum").is_some())
            .unwrap_or(false);
        let level = ppr.and_then(|n| num(n, "lvl")).unwrap_or(0.0) as u8;
        let mut runs = Vec::new();
        for r in p.children().filter(|c| c.is_element()) {
            let name = r.tag_name().name();
            let text: String = match name {
                "r" | "fld" => child(r, "t")
                    .and_then(|t| t.text())
                    .unwrap_or("")
                    .to_owned(),
                "br" => "\n".to_owned(),
                _ => continue,
            };
            if text.is_empty() {
                continue;
            }
            let rpr = child(r, "rPr");
            let sz = rpr
                .and_then(|n| num(n, "sz"))
                .map(|v| v / 100.0)
                .unwrap_or(base_pt);
            let color = rpr
                .and_then(|n| child(n, "solidFill"))
                .and_then(|f| resolve_color(f, ctx.theme))
                .unwrap_or(default_color);
            // text outline (`a:ln`) and text shadow (`a:effectLst/a:outerShdw`) belong to the run
            let run_outline = rpr.and_then(|n| child(n, "ln")).and_then(|l| {
                let c = child(l, "solidFill").and_then(|f| resolve_color(f, ctx.theme))?;
                let w = num(l, "w").unwrap_or(12700.0);
                Some(Outline {
                    color: c,
                    width: w / ctx.slide_h,
                })
            });
            let run_shadow = rpr
                .and_then(|n| child(n, "effectLst"))
                .and_then(|e| child(e, "outerShdw"))
                .map(|s| {
                    let dist = num(s, "dist").unwrap_or(0.0);
                    let dir = (num(s, "dir").unwrap_or(0.0) / 60_000.0).to_radians();
                    Shadow {
                        color: resolve_color(s, ctx.theme).unwrap_or(Color(0, 0, 0, 128)),
                        dx: dist * dir.cos() / ctx.slide_h,
                        dy: dist * dir.sin() / ctx.slide_h,
                        blur: num(s, "blurRad").unwrap_or(0.0) / ctx.slide_h,
                    }
                });
            let font = rpr
                .and_then(|n| child(n, "latin"))
                .and_then(|l| l.attribute("typeface"))
                .map(str::to_owned)
                .or_else(|| {
                    let t = if ph.ty == "title" || ph.ty == "ctrTitle" {
                        &ctx.theme.major
                    } else {
                        &ctx.theme.minor
                    };
                    (!t.is_empty()).then(|| t.clone())
                });
            runs.push(Run {
                text,
                size: sz * EMU_PER_PT / ctx.slide_h,
                bold: rpr
                    .and_then(|n| n.attribute("b"))
                    .map(|b| b == "1")
                    .unwrap_or(ph.bold.unwrap_or(false)),
                italic: rpr
                    .and_then(|n| n.attribute("i"))
                    .map(|b| b == "1")
                    .unwrap_or(false),
                underline: rpr
                    .and_then(|n| n.attribute("u"))
                    .map(|u| u != "none")
                    .unwrap_or(false),
                color,
                font,
                outline: run_outline,
                shadow: run_shadow,
            });
        }
        if runs.is_empty() {
            // keep empty paragraphs as spacing, sized like the placeholder
            let mut r = Run::new("");
            r.size = base_pt * EMU_PER_PT / ctx.slide_h;
            runs.push(r);
        }
        let first_size = runs.first().map(|r| r.size).unwrap_or(0.05);
        let pts = |v: f32| v / 100.0 * EMU_PER_PT / ctx.slide_h;
        // `a:spcPct` (thousandths of a percent) or `a:spcPts` (hundredths of a point)
        let spacing = |tag: &str| -> Option<(bool, f32)> {
            let n = ppr.and_then(|n| child(n, tag))?;
            if let Some(v) = child(n, "spcPct").and_then(|c| num(c, "val")) {
                Some((true, v / 100_000.0))
            } else {
                child(n, "spcPts")
                    .and_then(|c| num(c, "val"))
                    .map(|v| (false, pts(v)))
            }
        };
        let line_spacing = match spacing("lnSpc") {
            Some((true, m)) => m,
            // an exact line height, expressed against the natural 1.2 of the first run
            Some((false, frac)) => (frac / (first_size * 1.2)).clamp(0.3, 4.0),
            None => 1.0,
        };
        let around = |tag: &str| match spacing(tag) {
            Some((true, pct)) => pct * first_size,
            Some((false, frac)) => frac,
            None => 0.0,
        };
        paragraphs.push(Paragraph {
            runs,
            align,
            bullet,
            level,
            line_spacing,
            space_before: around("spcBef"),
            space_after: around("spcAft"),
        });
    }
    if paragraphs.iter().all(|p| p.text().trim().is_empty()) {
        return None;
    }
    let body_pr = child(body, "bodyPr");
    let anchor = body_pr.and_then(|b| b.attribute("anchor")).unwrap_or("t");
    let first_align = paragraphs
        .iter()
        .find_map(|p| p.align)
        .unwrap_or(HAlign::Left);
    let mut tb = TextBox::new(rect, paragraphs);
    tb.halign = first_align;
    tb.valign = match anchor {
        "ctr" => VAlign::Middle,
        "b" => VAlign::Bottom,
        _ => VAlign::Top,
    };
    // PowerPoint's own shrink-on-overflow is honoured; otherwise draw as authored.
    tb.autofit = if body_pr
        .map(|b| child(b, "normAutofit").is_some())
        .unwrap_or(false)
    {
        AutoFit::Shrink
    } else {
        AutoFit::None
    };
    tb.line_height = 1.2;
    Some(tb)
}

fn image_from<R: Read + Seek>(ctx: &mut Ctx<R>, rid: &str) -> Option<ImageData> {
    let (_, target) = ctx.rels.get(rid)?.clone();
    let ext = target.rsplit('.').next().unwrap_or("").to_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
        ctx.warnings.push(format!(
            "slide {}: picture format .{ext} is not drawn (use the flattened import)",
            ctx.slide_no
        ));
        return None;
    }
    let bytes = ctx.pkg.bytes(&target)?;
    Some(ImageData {
        name: target.rsplit('/').next().unwrap_or("image").to_owned(),
        bytes,
    })
}

fn geom_kind(prst: &str) -> Option<ShapeKind> {
    Some(match prst {
        "rect" | "flowChartProcess" | "snip1Rect" | "snip2SameRect" => ShapeKind::Rect,
        "roundRect" | "round1Rect" | "round2SameRect" => ShapeKind::RoundRect,
        "ellipse" | "flowChartConnector" => ShapeKind::Ellipse,
        "triangle" | "rtTriangle" => ShapeKind::Triangle,
        "line" | "straightConnector1" => ShapeKind::Line,
        _ => return None,
    })
}

fn walk_tree<R: Read + Seek>(
    ctx: &mut Ctx<R>,
    tree: Node,
    map: GroupMap,
    elements: &mut Vec<Element>,
    dark_bg: bool,
) {
    for n in tree.children().filter(|c| c.is_element()) {
        let first = elements.len();
        let shape_id = desc(n, "cNvPr")
            .and_then(|c| c.attribute("id"))
            .and_then(|v| v.parse::<u32>().ok());
        match n.tag_name().name() {
            "sp" => parse_sp(ctx, n, map, elements, dark_bg),
            "pic" => {
                let Some(sp_pr) = child(n, "spPr") else {
                    continue;
                };
                let Some(xf) = xfrm_of(sp_pr) else { continue };
                let Some(rid) = desc(n, "blip").and_then(|b| {
                    b.attributes()
                        .find(|a| a.name() == "embed")
                        .map(|a| a.value().to_owned())
                }) else {
                    continue;
                };
                if let Some(image) = image_from(ctx, &rid) {
                    let x = map.apply(xf);
                    elements.push(Element::Picture(Picture {
                        rect: rect_of(x, ctx.slide_w, ctx.slide_h),
                        image,
                        fit: ImageFit::Stretch,
                        opacity: 1.0,
                        crop: crop_of(n),
                    }));
                }
            }
            "grpSp" => {
                let mut inner = map;
                if let Some(x) = child(n, "grpSpPr").and_then(|g| child(g, "xfrm")) {
                    let g = |p: &str, a: &str| child(x, p).and_then(|c| num(c, a)).unwrap_or(0.0);
                    let outer = map.apply(Xf {
                        x: g("off", "x"),
                        y: g("off", "y"),
                        w: g("ext", "cx"),
                        h: g("ext", "cy"),
                    });
                    inner = GroupMap {
                        off: (outer.x, outer.y),
                        ext: (outer.w, outer.h),
                        ch_off: (g("chOff", "x"), g("chOff", "y")),
                        ch_ext: (g("chExt", "cx"), g("chExt", "cy")),
                    };
                }
                walk_tree(ctx, n, inner, elements, dark_bg);
            }
            "graphicFrame" => parse_graphic_frame(ctx, n, map, elements, dark_bg),
            "AlternateContent" => {
                if let Some(c) = child(n, "Choice").or_else(|| child(n, "Fallback")) {
                    walk_tree(ctx, c, map, elements, dark_bg);
                }
            }
            _ => {}
        }
        if let Some(id) = shape_id {
            if elements.len() > first {
                ctx.shape_ids.insert(id, (first, elements.len()));
            }
        }
    }
}

/// Tables, charts and SmartArt: drawn natively where we can, reported where we cannot.
fn parse_graphic_frame<R: Read + Seek>(
    ctx: &mut Ctx<R>,
    n: Node,
    map: GroupMap,
    elements: &mut Vec<Element>,
    dark_bg: bool,
) {
    let uri = desc(n, "graphicData")
        .and_then(|g| g.attribute("uri"))
        .unwrap_or("");
    let Some(xf) = xfrm_of(n) else { return };
    let slide_no = ctx.slide_no;
    if uri.ends_with("/table") {
        if let Some(tbl) = desc(n, "tbl") {
            parse_table(ctx, tbl, xf, map, elements, dark_bg);
            return;
        }
    } else if uri.contains("chart") {
        let rid = desc(n, "chart").and_then(|c| {
            c.attributes()
                .find(|a| a.name() == "id")
                .map(|a| a.value().to_owned())
        });
        let path = rid.and_then(|r| ctx.rels.get(&r).map(|x| x.1.clone()));
        let xml = path.and_then(|p| ctx.pkg.text(&p));
        let data = xml.and_then(|x| parse_chart(&x, ctx.theme));
        match data {
            Some(d) => {
                let rect = rect_of(map.apply(xf), ctx.slide_w, ctx.slide_h);
                let ink = if dark_bg {
                    Color::WHITE
                } else {
                    ctx.default_text
                };
                elements.extend(crate::chart::chart_elements(
                    &d,
                    rect,
                    ctx.slide_w / ctx.slide_h,
                    ink,
                ));
                ctx.warnings.push(format!(
                    "approx: slide {slide_no}: a chart is redrawn from its numbers (bar, column, line, area, scatter or pie; 3-D charts as a 2-D projection with depth faces); chart styling beyond series colours, title and legend is not carried"
                ));
                return;
            }
            None => {
                ctx.warnings.push(format!("slide {slide_no}: this chart type (stock, surface, radar, bubble, combo) is not drawn by the editable import (use the flattened import for this slide)"));
                return;
            }
        }
    } else if uri.contains("diagram") {
        // PowerPoint saves a ready-made drawing of each SmartArt next to its data
        let drawing = ctx
            .rels
            .values()
            .find(|(t, _)| t == "diagramDrawing")
            .map(|(_, p)| p.clone());
        if let Some(xml) = drawing.and_then(|p| ctx.pkg.text(&p)) {
            if let Ok(doc) = Document::parse(&xml) {
                if let Some(tree) = desc(doc.root_element(), "spTree") {
                    let outer = map.apply(xf);
                    let inner = GroupMap {
                        off: (outer.x, outer.y),
                        ext: (outer.w, outer.h),
                        ch_off: (0.0, 0.0),
                        ch_ext: (xf.w, xf.h),
                    };
                    walk_tree(ctx, tree, inner, elements, dark_bg);
                    ctx.warnings.push(format!("approx: slide {slide_no}: SmartArt is drawn from the picture of it PowerPoint saved (shapes and text, not editable as a diagram)"));
                    return;
                }
            }
        }
    }
    if uri.contains("diagram") {
        // no saved drawing: draw the diagram's own data in the layout family its definition names
        let part = |kind: &str| {
            ctx.rels
                .values()
                .find(|(t, _)| t == kind)
                .map(|(_, p)| p.clone())
        };
        let layout_id = part("diagramLayout")
            .and_then(|p| ctx.pkg.text(&p))
            .and_then(|x| {
                Document::parse(&x)
                    .ok()
                    .and_then(|d| d.root_element().attribute("uniqueId").map(str::to_owned))
            })
            .unwrap_or_default();
        let data_part = part("diagramData");
        let mut data = data_part
            .as_ref()
            .and_then(|p| ctx.pkg.text(p))
            .and_then(|x| super::smartart::parse_data(&x));
        // pictures the nodes carry, from the data part's own relationships
        if let (Some(nodes), Some(dp)) = (&mut data, &data_part) {
            let drels = rels_for(ctx.pkg, dp);
            fn load<R: Read + Seek>(
                n: &mut super::smartart::DiagramNode,
                rels: &Rels,
                pkg: &mut Pkg<R>,
            ) {
                if let Some((_, path)) = n.image_rid.as_ref().and_then(|r| rels.get(r)) {
                    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
                    if matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
                        n.image = pkg.bytes(path).map(|bytes| ImageData {
                            name: path.rsplit('/').next().unwrap_or("image").to_owned(),
                            bytes,
                        });
                    }
                }
                for c in &mut n.children {
                    load(c, rels, pkg);
                }
            }
            for n in nodes.iter_mut() {
                load(n, &drels, ctx.pkg);
            }
        }
        match (super::smartart::family_of(&layout_id), data) {
            (Some(family), Some(nodes)) => {
                let rect = rect_of(map.apply(xf), ctx.slide_w, ctx.slide_h);
                let palette: Vec<Color> = (1..=6)
                    .filter_map(|i| ctx.theme.colors.get(&format!("accent{i}")).copied())
                    .collect();
                let palette = if palette.is_empty() {
                    crate::chart::PALETTE.to_vec()
                } else {
                    palette
                };
                elements.extend(super::smartart::draw(
                    family,
                    &nodes,
                    rect,
                    ctx.slide_w / ctx.slide_h,
                    &palette,
                ));
                ctx.warnings.push(format!("approx: slide {slide_no}: SmartArt ({family:?} layout) is redrawn from its text and structure; PowerPoint's exact spacing, shapes and colours are not carried"));
                return;
            }
            (None, Some(_)) => {
                ctx.warnings.push(format!("slide {slide_no}: SmartArt layout \"{layout_id}\" is not drawn by the editable import (use the flattened import for this slide)"));
                return;
            }
            _ => {}
        }
    }
    let what = if uri.ends_with("/table") {
        "table"
    } else if uri.contains("chart") {
        "chart"
    } else if uri.contains("diagram") {
        "SmartArt diagram"
    } else {
        "embedded object"
    };
    ctx.warnings.push(format!("slide {slide_no}: {what} is not drawn by the editable import (use the flattened import for this slide)"));
}

/// What one part of a table style (whole table, banded rows, header...) sets.
#[derive(Clone, Default)]
struct PartStyle {
    fill: Option<Color>,
    text: Option<Color>,
    bold: Option<bool>,
    border: Option<(Color, f32)>,
}

#[derive(Clone, Default)]
struct TableStyle {
    whole: PartStyle,
    band1h: PartStyle,
    band2h: PartStyle,
    band1v: PartStyle,
    band2v: PartStyle,
    first_row: PartStyle,
    last_row: PartStyle,
    first_col: PartStyle,
    last_col: PartStyle,
}

/// `ppt/tableStyles.xml`: PowerPoint writes the definition of every style a deck uses.
fn parse_table_styles(xml: &str, theme: &Theme) -> HashMap<String, TableStyle> {
    let mut out = HashMap::new();
    let Ok(doc) = Document::parse(xml) else {
        return out;
    };
    let part = |n: Option<Node>| -> PartStyle {
        let Some(n) = n else {
            return PartStyle::default();
        };
        let tx = child(n, "tcTxStyle");
        let text = tx.and_then(|t| {
            resolve_color(t, theme)
                .or_else(|| child(t, "fontRef").and_then(|f| resolve_color(f, theme)))
        });
        let bold = tx.and_then(|t| t.attribute("b")).map(|b| b == "on");
        let tc = child(n, "tcStyle");
        let fill = tc
            .and_then(|s| child(s, "fill"))
            .and_then(|f| child(f, "solidFill").and_then(|s| resolve_color(s, theme)))
            .or_else(|| {
                tc.and_then(|s| child(s, "fillRef"))
                    .and_then(|f| resolve_color(f, theme))
            });
        let border = tc.and_then(|s| child(s, "tcBdr")).and_then(|b| {
            ["insideH", "bottom", "top", "left", "right", "insideV"]
                .iter()
                .find_map(|k| {
                    let l = child(child(b, k)?, "ln")?;
                    let c = child(l, "solidFill").and_then(|f| resolve_color(f, theme))?;
                    Some((c, num(l, "w").unwrap_or(12700.0)))
                })
        });
        PartStyle {
            fill,
            text,
            bold,
            border,
        }
    };
    for st in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "tblStyle")
    {
        let Some(id) = st.attribute("styleId") else {
            continue;
        };
        out.insert(
            id.to_owned(),
            TableStyle {
                whole: part(child(st, "wholeTbl")),
                band1h: part(child(st, "band1H")),
                band2h: part(child(st, "band2H")),
                band1v: part(child(st, "band1V")),
                band2v: part(child(st, "band2V")),
                first_row: part(child(st, "firstRow")),
                last_row: part(child(st, "lastRow")),
                first_col: part(child(st, "firstCol")),
                last_col: part(child(st, "lastCol")),
            },
        );
    }
    out
}

/// The built-in Medium Style 2 family, used when a deck names one without carrying its definition.
fn builtin_table_style(id: &str, theme: &Theme) -> Option<TableStyle> {
    let accent = match id.to_ascii_uppercase().as_str() {
        "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}" => "accent1",
        "{21E4AEA4-8DFA-4A89-87EB-49C32662AFE0}" => "accent2",
        "{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}" => "accent3",
        "{00A15C55-8517-42AA-B614-E9B94910E393}" => "accent4",
        "{7DF18680-E054-41AD-8BC1-D1AEF772440D}" => "accent5",
        "{93296810-A885-4BE3-A3E7-6D5BEEA58F35}" => "accent6",
        "{073A0DAA-6AF3-43AB-8588-CEC1D06C72B9}" => "dk1",
        _ => return None,
    };
    let base = *theme.colors.get(accent)?;
    let white = theme.colors.get("lt1").copied().unwrap_or(Color::WHITE);
    let tint = |k: f32| {
        let m = |v: u8| (v as f32 * k + 255.0 * (1.0 - k)).round() as u8;
        Color(m(base.0), m(base.1), m(base.2), 255)
    };
    let line = Some((white, 12700.0));
    Some(TableStyle {
        whole: PartStyle {
            fill: Some(tint(0.2)),
            border: line,
            ..Default::default()
        },
        band1h: PartStyle {
            fill: Some(tint(0.4)),
            ..Default::default()
        },
        band1v: PartStyle {
            fill: Some(tint(0.4)),
            ..Default::default()
        },
        first_row: PartStyle {
            fill: Some(base),
            text: Some(white),
            bold: Some(true),
            ..Default::default()
        },
        last_row: PartStyle {
            fill: Some(base),
            text: Some(white),
            bold: Some(true),
            ..Default::default()
        },
        first_col: PartStyle {
            fill: Some(base),
            text: Some(white),
            bold: Some(true),
            ..Default::default()
        },
        last_col: PartStyle {
            fill: Some(base),
            text: Some(white),
            bold: Some(true),
            ..Default::default()
        },
        ..Default::default()
    })
}

/// A table becomes one shape per cell (fill, border, text), placed on the table's grid.
fn parse_table<R: Read + Seek>(
    ctx: &mut Ctx<R>,
    tbl: Node,
    xf: Xf,
    map: GroupMap,
    elements: &mut Vec<Element>,
    dark_bg: bool,
) {
    let cols: Vec<f32> = child(tbl, "tblGrid")
        .map(|g| {
            g.children()
                .filter(|c| c.is_element())
                .map(|c| num(c, "w").unwrap_or(0.0))
                .collect()
        })
        .unwrap_or_default();
    let rows: Vec<Node> = tbl
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "tr")
        .collect();
    if cols.is_empty() || rows.is_empty() {
        return;
    }
    let tbl_pr = child(tbl, "tblPr");
    let flag = |k: &str| tbl_pr.and_then(|p| p.attribute(k)) == Some("1");
    let (first_row, banded) = (flag("firstRow"), flag("bandRow"));
    let (last_row_f, first_col_f, last_col_f, band_col) = (
        flag("lastRow"),
        flag("firstCol"),
        flag("lastCol"),
        flag("bandCol"),
    );
    // the table's style: its definition from the deck, else a built-in one we know
    let style_id = tbl_pr
        .and_then(|p| child(p, "tableStyleId"))
        .and_then(|n| n.text())
        .unwrap_or("")
        .trim()
        .to_owned();
    let (style, from_deck) = match ctx.table_styles.get(&style_id) {
        Some(st) => (Some(st.clone()), true),
        None => (builtin_table_style(&style_id, ctx.theme), false),
    };
    let styled = style.is_some();
    let n_rows = rows.len();
    let heights: Vec<f32> = rows
        .iter()
        .map(|r| num(*r, "h").unwrap_or(370_840.0))
        .collect();
    let mut y = xf.y;
    let mut spans: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    for (ri, row) in rows.iter().enumerate() {
        let cells: Vec<Node> = row
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "tc")
            .collect();
        let mut x = xf.x;
        for (ci, tc) in cells.iter().enumerate() {
            let col_w = cols.get(ci).copied().unwrap_or(0.0);
            let merged_away =
                tc.attribute("hMerge") == Some("1") || tc.attribute("vMerge") == Some("1");
            let gs = tc
                .attribute("gridSpan")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                .max(1);
            let rs = tc
                .attribute("rowSpan")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                .max(1);
            if !merged_away {
                spans.insert((ri, ci), (gs, rs));
                let w: f32 = (ci..(ci + gs).min(cols.len())).map(|c| cols[c]).sum();
                let h: f32 = (ri..(ri + rs).min(rows.len())).map(|r| heights[r]).sum();
                let cell = map.apply(Xf { x, y, w, h });
                let rect = rect_of(cell, ctx.slide_w, ctx.slide_h);
                let tc_pr = child(*tc, "tcPr");
                let explicit = tc_pr
                    .and_then(|p| child(p, "solidFill"))
                    .and_then(|f| resolve_color(f, ctx.theme));
                let header = first_row && ri == 0;
                let mut ps = PartStyle::default();
                if let Some(st) = &style {
                    let merge = |ps: &mut PartStyle, o: &PartStyle| {
                        ps.fill = o.fill.or(ps.fill);
                        ps.text = o.text.or(ps.text);
                        ps.bold = o.bold.or(ps.bold);
                        ps.border = o.border.or(ps.border);
                    };
                    merge(&mut ps, &st.whole);
                    let data_row = ri.saturating_sub(first_row as usize);
                    if banded && !header {
                        merge(
                            &mut ps,
                            if data_row % 2 == 0 {
                                &st.band1h
                            } else {
                                &st.band2h
                            },
                        );
                    }
                    if band_col {
                        merge(&mut ps, if ci % 2 == 0 { &st.band1v } else { &st.band2v });
                    }
                    if first_col_f && ci == 0 {
                        merge(&mut ps, &st.first_col);
                    }
                    if last_col_f && ci + 1 == cols.len() {
                        merge(&mut ps, &st.last_col);
                    }
                    if last_row_f && ri + 1 == n_rows {
                        merge(&mut ps, &st.last_row);
                    }
                    if header {
                        merge(&mut ps, &st.first_row);
                    }
                }
                let no_fill = tc_pr.and_then(|p| child(p, "noFill")).is_some();
                let fill = explicit.or(if no_fill { None } else { ps.fill });
                let text_color = ps.text;
                // the first border that names a colour
                let stroke = tc_pr
                    .and_then(|p| {
                        ["lnL", "lnR", "lnT", "lnB"].iter().find_map(|k| {
                            let l = child(p, k)?;
                            let c = resolve_color(child(l, "solidFill")?, ctx.theme)?;
                            Some((c, num(l, "w").unwrap_or(12700.0) / ctx.slide_h))
                        })
                    })
                    .or(ps.border.map(|(c, w)| (c, w / ctx.slide_h)));
                let body = child(*tc, "txBody");
                let mut tb = body.and_then(|b| {
                    parse_text_body(
                        ctx,
                        b,
                        &Placeholder::default(),
                        text_color,
                        rect,
                        dark_bg && fill.is_none(),
                    )
                });
                if let Some(t) = &mut tb {
                    t.padding = 0.012;
                    t.valign = match tc_pr.and_then(|p| p.attribute("anchor")) {
                        Some("ctr") => VAlign::Middle,
                        Some("b") => VAlign::Bottom,
                        _ => VAlign::Top,
                    };
                    if ps.bold == Some(true) {
                        for p in &mut t.paragraphs {
                            for r in &mut p.runs {
                                r.bold = true;
                            }
                        }
                    }
                }
                if fill.is_some() || stroke.is_some() || tb.is_some() {
                    elements.push(Element::Shape(Shape {
                        kind: ShapeKind::Rect,
                        rect,
                        fill,
                        stroke,
                        radius: 0.0,
                        text: tb,
                    }));
                }
            }
            x += col_w;
        }
        y += heights[ri];
    }
    let _ = spans;
    if styled && from_deck {
        ctx.warnings.push(format!("kept: slide {}: the table's style (header, banding, borders) is applied from the style definition saved in the deck", ctx.slide_no));
    } else if styled {
        ctx.warnings.push(format!("approx: slide {}: the table uses a built-in PowerPoint style that is rebuilt from its known recipe; explicit cell fills, borders and text are exact", ctx.slide_no));
    } else if !style_id.is_empty() {
        ctx.warnings.push(format!("approx: slide {}: the table's style {style_id} is not defined in the deck and is not known here, so only explicit cell fills and borders show", ctx.slide_no));
    }
    ctx.warnings.push(format!(
        "kept: slide {}: a table is drawn as editable cells (merged cells, fills, borders, text)",
        ctx.slide_no
    ));
}

/// A chart part (`c:chartSpace`) read into its numbers. Only bar, column, line and pie charts.
fn parse_chart(xml: &str, theme: &Theme) -> Option<crate::chart::ChartData> {
    use crate::chart::*;
    let doc = Document::parse(xml).ok()?;
    let plot = desc(doc.root_element(), "plotArea")?;
    let (node, kind, stacked) = plot.children().filter(|c| c.is_element()).find_map(|c| {
        let name = c.tag_name().name();
        match name {
            "barChart" | "bar3DChart" => {
                let horizontal = child(c, "barDir").and_then(|d| d.attribute("val")) == Some("bar");
                let grouping = child(c, "grouping")
                    .and_then(|g| g.attribute("val"))
                    .unwrap_or("clustered");
                Some((
                    c,
                    if horizontal {
                        ChartKind::Bar
                    } else {
                        ChartKind::Column
                    },
                    grouping == "stacked" || grouping == "percentStacked",
                ))
            }
            "lineChart" | "line3DChart" => Some((c, ChartKind::Line, false)),
            "pieChart" | "pie3DChart" | "doughnutChart" => Some((c, ChartKind::Pie, false)),
            "areaChart" | "area3DChart" => {
                let grouping = child(c, "grouping")
                    .and_then(|g| g.attribute("val"))
                    .unwrap_or("standard");
                Some((
                    c,
                    ChartKind::Area,
                    grouping == "stacked" || grouping == "percentStacked",
                ))
            }
            "scatterChart" => Some((c, ChartKind::Scatter, false)),
            "bubbleChart" => Some((c, ChartKind::Bubble, false)),
            "radarChart" => Some((c, ChartKind::Radar, false)),
            "stockChart" => Some((c, ChartKind::Stock, false)),
            "surfaceChart" | "surface3DChart" => Some((c, ChartKind::Surface, false)),
            _ => None,
        }
    })?;
    let cache = |n: Node| -> Vec<String> {
        let Some(c) = desc(n, "strCache").or_else(|| desc(n, "numCache")) else {
            return Vec::new();
        };
        let count = child(c, "ptCount")
            .and_then(|p| num(p, "val"))
            .unwrap_or(0.0) as usize;
        let mut v = vec![String::new(); count];
        for pt in c
            .children()
            .filter(|p| p.is_element() && p.tag_name().name() == "pt")
        {
            let idx = num(pt, "idx").unwrap_or(0.0) as usize;
            let text = child(pt, "v")
                .and_then(|t| t.text())
                .unwrap_or("")
                .to_owned();
            if idx >= v.len() {
                v.resize(idx + 1, String::new());
            }
            v[idx] = text;
        }
        v
    };
    let read_series = |node: Node| -> (Vec<String>, Vec<Series>) {
        let mut categories = Vec::new();
        let mut series = Vec::new();
        for ser in node
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "ser")
        {
            if let Some(cat) = child(ser, "cat") {
                if categories.is_empty() {
                    categories = cache(cat);
                }
            }
            let xs: Vec<f64> = child(ser, "xVal")
                .map(|v| {
                    cache(v)
                        .iter()
                        .map(|s| s.parse::<f64>().unwrap_or(0.0))
                        .collect()
                })
                .unwrap_or_default();
            let values: Vec<f64> = child(ser, "val")
                .or_else(|| child(ser, "yVal"))
                .map(|v| {
                    cache(v)
                        .iter()
                        .map(|s| s.parse::<f64>().unwrap_or(0.0))
                        .collect()
                })
                .unwrap_or_default();
            let name = child(ser, "tx")
                .map(|t| cache(t).join(""))
                .unwrap_or_default();
            let color = child(ser, "spPr")
                .and_then(|p| child(p, "solidFill"))
                .and_then(|f| resolve_color(f, theme));
            let sizes: Vec<f64> = child(ser, "bubbleSize")
                .map(|v| {
                    cache(v)
                        .iter()
                        .map(|s| s.parse::<f64>().unwrap_or(0.0))
                        .collect()
                })
                .unwrap_or_default();
            series.push(Series {
                name,
                values,
                xs,
                sizes,
                color,
            });
        }
        (categories, series)
    };
    let (categories, series) = read_series(node);
    // a combo chart: line charts laid over the bars or areas
    let mut overlay = Vec::new();
    if matches!(kind, ChartKind::Column | ChartKind::Bar | ChartKind::Area) {
        for other in plot.children().filter(|c| {
            c.is_element()
                && matches!(c.tag_name().name(), "lineChart" | "line3DChart")
                && *c != node
        }) {
            overlay.extend(read_series(other).1);
        }
    }
    let secondary = plot
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "valAx")
        .count()
        >= 2;
    if series.is_empty() {
        return None;
    }
    let title = child(doc.root_element(), "chart")
        .and_then(|c| child(c, "title"))
        .map(|t| {
            t.descendants()
                .filter(|n| n.tag_name().name() == "t")
                .filter_map(|n| n.text())
                .collect::<String>()
        })
        .unwrap_or_default();
    let depth = node.tag_name().name().ends_with("3DChart");
    let lines = kind == ChartKind::Scatter
        && child(node, "scatterStyle")
            .and_then(|s| s.attribute("val"))
            .is_some_and(|v| v.contains("line") || v == "smooth")
        && !node
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "ser")
            .any(|s| {
                child(s, "spPr")
                    .and_then(|p| child(p, "ln"))
                    .is_some_and(|l| child(l, "noFill").is_some())
            });
    let filled = kind == ChartKind::Radar
        && child(node, "radarStyle").and_then(|s| s.attribute("val")) == Some("filled");
    Some(ChartData {
        kind,
        stacked,
        depth,
        lines,
        filled,
        overlay,
        secondary,
        title,
        categories,
        series,
    })
}

/// What the importer made of a deck's animations.
#[derive(Default)]
struct AnimStats {
    /// slides that have animation timing
    slides: usize,
    /// builds mapped to appear, fade, fly, wipe or zoom
    mapped: usize,
    /// entrance/exit effects shown as a fade because they have no direct counterpart
    as_fade: Vec<String>,
    /// emphasis, motion-path and other effects that are not played
    dropped: usize,
    /// a build on a paragraph or word that could not be placed: the whole box builds at once
    whole_box: usize,
    /// emphasis and motion-path builds (played)
    emphasis: usize,
    /// builds on a paragraph or run of characters (played as their own parts)
    text_parts: usize,
}

fn preset_name(id: u32) -> &'static str {
    match id {
        3 => "blinds",
        4 => "box",
        5 => "checkerboard",
        6 => "circle",
        7 => "crawl",
        8 => "diamond",
        9 => "dissolve",
        12 => "peek",
        13 => "plus",
        14 => "random bars",
        16 => "split",
        17 => "stretch",
        18 => "strips",
        21 => "wheel",
        _ => "other",
    }
}

/// `p:timing`: each effect cTn carries `presetClass` (entr/exit/emph/path), `presetID` and the shape it
/// targets (`p:spTgt spid`); `nodeType` says whether a click starts it or it follows the previous one.
fn parse_builds(
    doc: &Document,
    ids: &HashMap<u32, (usize, usize)>,
    elements_text: &[bool],
    theme: &Theme,
    stats: &mut AnimStats,
) -> Vec<Build> {
    let mut out = Vec::new();
    let Some(timing) = desc(doc.root_element(), "timing") else {
        return out;
    };
    stats.slides += 1;
    let mut click = 0u32;
    let delay_of = |n: Node| -> u32 {
        child(n, "stCondLst")
            .and_then(|l| child(l, "cond"))
            .and_then(|c| c.attribute("delay"))
            .and_then(|d| d.parse::<u32>().ok())
            .unwrap_or(0)
    };
    for ctn in timing.descendants().filter(|n| {
        n.is_element() && n.tag_name().name() == "cTn" && n.attribute("presetClass").is_some()
    }) {
        let class = ctn.attribute("presetClass").unwrap_or("");
        let preset: u32 = ctn
            .attribute("presetID")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let subtype: u32 = ctn
            .attribute("presetSubtype")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if ctn.attribute("nodeType") == Some("clickEffect") {
            click += 1;
        }
        if !matches!(class, "entr" | "exit" | "emph" | "path") {
            continue;
        }
        let emph = if class == "emph" || class == "path" {
            let e = emphasis_of(ctn, theme);
            if e.is_none() {
                stats.dropped += 1;
                continue;
            }
            e
        } else {
            None
        };
        let tgt = ctn
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "spTgt");
        let Some(spid) = tgt
            .and_then(|t| t.attribute("spid"))
            .and_then(|v| v.parse::<u32>().ok())
        else {
            stats.dropped += 1;
            continue;
        };
        let Some(&(a, b)) = ids.get(&spid) else {
            stats.dropped += 1;
            continue;
        };
        // a build on part of the text: paragraphs (`a:pRg`) or characters (`a:charRg`)
        let part = tgt.and_then(|t| child(t, "txEl")).and_then(|tx| {
            if let Some(p) = child(tx, "pRg") {
                Some(TextPart::Paragraphs {
                    from: num(p, "st")? as usize,
                    to: num(p, "end")? as usize,
                })
            } else {
                child(tx, "charRg").and_then(|c| {
                    Some(TextPart::Chars {
                        from: num(c, "st")? as usize,
                        to: num(c, "end")? as usize + 1,
                    })
                })
            }
        });
        if tgt.is_some_and(|t| child(t, "txEl").is_some()) && part.is_none() {
            stats.whole_box += 1;
        }
        let dur = ctn
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "cTn")
            .filter_map(|n| n.attribute("dur").and_then(|d| d.parse::<u32>().ok()))
            .max()
            .unwrap_or(500)
            .max(1);
        let delay = delay_of(ctn)
            + ctn
                .parent() // the p:par holding this effect
                .and_then(|par| par.parent()) // the childTnLst of the group
                .and_then(|l| l.parent()) // the group's own cTn: it carries the "after previous" delay
                .filter(|g| g.tag_name().name() == "cTn")
                .map(delay_of)
                .unwrap_or(0);
        let (effect, edge) = match preset {
            _ if emph.is_some() => (BuildEffect::Appear, Edge::default()),
            1 => (BuildEffect::Appear, Edge::default()),
            10 => (BuildEffect::Fade, Edge::default()),
            2 | 42 | 47 => (BuildEffect::Fly, edge_of(subtype, Edge::Bottom)),
            22 => (BuildEffect::Wipe, edge_of(subtype, Edge::Left)),
            23 | 53 => (BuildEffect::Zoom, Edge::default()),
            other => {
                let name = preset_name(other).to_owned();
                if !stats.as_fade.contains(&name) {
                    stats.as_fade.push(name);
                }
                (BuildEffect::Fade, Edge::default())
            }
        };
        // a text build belongs to the one element of the shape that carries text
        let range: Vec<usize> = if part.is_some() {
            (a..b)
                .find(|i| elements_text.get(*i).copied().unwrap_or(false))
                .into_iter()
                .collect()
        } else {
            (a..b).collect()
        };
        if part.is_some() {
            stats.text_parts += 1;
        }
        for element in range {
            stats.mapped += 1;
            if emph.is_some() {
                stats.emphasis += 1;
            }
            out.push(Build {
                emph: emph.clone(),
                part,
                element,
                effect,
                edge,
                exit: class == "exit",
                click,
                delay_ms: delay,
                ms: if effect == BuildEffect::Appear {
                    1
                } else {
                    dur
                },
            });
        }
    }
    out
}

/// What an emphasis or motion-path effect does, read from the behaviours inside it.
fn emphasis_of(ctn: Node, theme: &Theme) -> Option<Emphasis> {
    let find = |name: &str| {
        ctn.descendants()
            .find(|n| n.is_element() && n.tag_name().name() == name)
    };
    if let Some(m) = find("animMotion") {
        let pts = crate::anim::parse_motion_path(m.attribute("path")?);
        return (pts.len() >= 2).then_some(Emphasis::Path { points: pts });
    }
    if let Some(r) = find("animRot") {
        let by = num(r, "by")?;
        return Some(Emphasis::Spin {
            degrees: by / 60_000.0,
        });
    }
    if let Some(sc) = find("animScale") {
        let by = child(sc, "by")?;
        let reverse = ctn
            .descendants()
            .any(|n| n.is_element() && n.attribute("autoRev") == Some("1"));
        return Some(Emphasis::Grow {
            x: num(by, "x").unwrap_or(100_000.0) / 100_000.0,
            y: num(by, "y").unwrap_or(100_000.0) / 100_000.0,
            reverse,
        });
    }
    if let Some(c) = find("animClr") {
        let to = child(c, "to")?;
        return Some(Emphasis::Recolor {
            color: resolve_color(to, theme)?,
        });
    }
    None
}

/// PowerPoint's direction bits: 1 top, 2 right, 4 bottom, 8 left.
fn edge_of(subtype: u32, default: Edge) -> Edge {
    match subtype {
        1 => Edge::Top,
        2 => Edge::Right,
        4 => Edge::Bottom,
        8 => Edge::Left,
        _ => default,
    }
}

fn parse_sp<R: Read + Seek>(
    ctx: &mut Ctx<R>,
    sp: Node,
    map: GroupMap,
    elements: &mut Vec<Element>,
    dark_bg: bool,
) {
    let sp_pr = child(sp, "spPr");
    let ph_ident = ph_of(sp);
    // inherit from layout, then master
    let mut ph = Placeholder::default();
    if let Some((ty, idx)) = &ph_ident {
        ph.ty = ty.clone();
        ph.idx = idx.clone();
        let m = (ctx.master_doc_styles)(ty);
        let lay = ctx.layout_ph.iter().find(|p| same_ph(p, ty, idx)).cloned();
        let mas = ctx
            .master_ph
            .iter()
            .find(|p| same_ph(p, ty, &None))
            .cloned();
        for src in [Some(m), mas, lay].into_iter().flatten() {
            ph.xf = src.xf.or(ph.xf);
            ph.size_pt = src.size_pt.or(ph.size_pt);
            ph.color = src.color.or(ph.color);
            ph.bold = src.bold.or(ph.bold);
            ph.align = src.align.or(ph.align);
        }
    }
    let own = sp_pr.and_then(xfrm_of);
    let Some(raw) = own.or(ph.xf) else { return };
    let xf = map.apply(raw);
    let rect = rect_of(xf, ctx.slide_w, ctx.slide_h);

    let prst = sp_pr
        .and_then(|p| child(p, "prstGeom"))
        .and_then(|g| g.attribute("prst"))
        .unwrap_or("rect");
    let kind = geom_kind(prst);
    if kind.is_none()
        && !prst.is_empty()
        && sp_pr
            .map(|p| child(p, "prstGeom").is_some())
            .unwrap_or(false)
        && ph_ident.is_none()
    {
        // unusual geometry: drawn as its bounding rectangle, said so
        ctx.warnings.push(format!(
            "slide {}: shape '{prst}' is drawn as a rectangle",
            ctx.slide_no
        ));
    }
    let (fill, _no_fill) = sp_pr
        .map(|p| fill_of(p, ctx.theme))
        .unwrap_or((None, false));
    let stroke = sp_pr.and_then(|p| child(p, "ln")).and_then(|l| {
        let c = child(l, "solidFill").and_then(|f| resolve_color(f, ctx.theme))?;
        let w = num(l, "w").unwrap_or(12700.0);
        Some((c, w / ctx.slide_h))
    });
    let style_font = child(sp, "style")
        .and_then(|s| child(s, "fontRef"))
        .and_then(|f| resolve_color(f, ctx.theme));
    let text =
        child(sp, "txBody").and_then(|b| parse_text_body(ctx, b, &ph, style_font, rect, dark_bg));

    let is_textbox =
        ph_ident.is_some() || sp.descendants().any(|n| n.attribute("txBox") == Some("1"));
    if is_textbox && fill.is_none() && stroke.is_none() {
        if let Some(t) = text {
            elements.push(Element::Text(t));
        }
        return;
    }
    if fill.is_some() || stroke.is_some() {
        // text inside a drawn shape is centred unless the paragraphs say otherwise
        let text = text.map(|mut t| {
            if t.paragraphs.iter().all(|p| p.align.is_none()) {
                t.halign = HAlign::Center;
            }
            t
        });
        elements.push(Element::Shape(Shape {
            kind: kind.unwrap_or(ShapeKind::Rect),
            rect,
            fill,
            stroke,
            radius: if kind == Some(ShapeKind::RoundRect) {
                0.16
            } else {
                0.0
            },
            text,
        }));
    } else if let Some(t) = text {
        elements.push(Element::Text(t));
    }
}

fn parse_background<R: Read + Seek>(ctx: &mut Ctx<R>, doc: &Document) -> Option<Background> {
    let bg = desc(doc.root_element(), "bg")?;
    let pr = child(bg, "bgPr")?;
    if let Some(f) = child(pr, "solidFill") {
        return resolve_color(f, ctx.theme).map(|color| Background::Solid { color });
    }
    if let Some(g) = child(pr, "gradFill") {
        let stops: Vec<Color> = g
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "gs")
            .filter_map(|s| resolve_color(s, ctx.theme))
            .collect();
        if stops.len() >= 2 {
            let ang = desc(g, "lin")
                .and_then(|l| num(l, "ang"))
                .unwrap_or(5400000.0)
                / 60000.0;
            // OOXML 90 degrees = top to bottom; ours is 0 = top to bottom
            return Some(Background::Gradient {
                from: stops[0],
                to: stops[stops.len() - 1],
                angle: ang - 90.0,
            });
        }
    }
    if let Some(b) = child(pr, "blipFill") {
        let rid = desc(b, "blip").and_then(|n| {
            n.attributes()
                .find(|a| a.name() == "embed")
                .map(|a| a.value().to_owned())
        })?;
        let image = image_from(ctx, &rid)?;
        return Some(Background::Image {
            image,
            fit: ImageFit::Cover,
        });
    }
    None
}

fn is_dark(c: Color) -> bool {
    (c.0 as u32 * 299 + c.1 as u32 * 587 + c.2 as u32 * 114) / 1000 < 110
}

fn transition_of(doc: &Document) -> SlideTransition {
    let Some(t) = desc(doc.root_element(), "transition") else {
        return SlideTransition::default();
    };
    let ms = t
        .attributes()
        .find(|a| a.name() == "dur")
        .and_then(|a| a.value().parse().ok())
        .unwrap_or(match t.attribute("spd") {
            Some("fast") => 500,
            Some("slow") => 1000,
            _ => 750,
        });
    let kind = t
        .children()
        .filter(|c| c.is_element())
        .find_map(|c| match c.tag_name().name() {
            "fade" | "dissolve" => Some(TransitionKind::Fade),
            "push" | "cover" | "pull" => Some(TransitionKind::Push),
            "wipe" | "split" | "blinds" => Some(TransitionKind::Wipe),
            "cut" => Some(TransitionKind::Cut),
            _ => None,
        })
        .unwrap_or(TransitionKind::Cut);
    SlideTransition {
        kind,
        ms: if kind == TransitionKind::Cut { 0 } else { ms },
    }
}

/// Parse a .pptx. Never panics on bad input; returns an error or a deck with warnings.
pub fn import<R: Read + Seek>(reader: R, title: &str) -> Result<Deck, PptxError> {
    let zip = zip::ZipArchive::new(reader).map_err(|e| PptxError::NotPptx(e.to_string()))?;
    let mut pkg = Pkg { zip, read_total: 0 };
    let pres_xml = pkg
        .text("ppt/presentation.xml")
        .ok_or_else(|| PptxError::NotPptx("no ppt/presentation.xml".into()))?;
    let pres = Document::parse(&pres_xml).map_err(|e| PptxError::Damaged(e.to_string()))?;
    let sz = desc(pres.root_element(), "sldSz")
        .ok_or_else(|| PptxError::Damaged("no slide size".into()))?;
    let (slide_w, slide_h) = (
        num(sz, "cx").unwrap_or(9144000.0),
        num(sz, "cy").unwrap_or(6858000.0),
    );
    let pres_rels = rels_for(&mut pkg, "ppt/presentation.xml");
    let table_styles_xml: Option<String> = pres_rels
        .values()
        .find(|(t, _)| t == "tableStyles")
        .map(|(_, p)| p.clone())
        .and_then(|p| pkg.text(&p));
    let mut warnings = Vec::new();

    let order: Vec<String> = desc(pres.root_element(), "sldIdLst")
        .map(|l| {
            l.children()
                .filter(|c| c.is_element())
                .filter_map(|c| {
                    c.attributes()
                        .find(|a| {
                            a.name() == "id"
                                && a.namespace()
                                    .is_some_and(|ns| ns.ends_with("relationships"))
                        })
                        .map(|a| a.value().to_owned())
                })
                .collect()
        })
        .unwrap_or_default();
    if order.is_empty() {
        warnings.push("the file contains no slides".to_owned());
    }

    let mut slides = Vec::new();
    let mut gradient_shapes = 0usize;
    let mut anim = AnimStats::default();
    for (i, rid) in order.iter().enumerate() {
        let Some((_, slide_path)) = pres_rels.get(rid) else {
            warnings.push(format!("slide {}: missing from the package", i + 1));
            continue;
        };
        let Some(xml) = pkg.text(slide_path) else {
            warnings.push(format!("slide {}: part {slide_path} is missing", i + 1));
            continue;
        };
        let Ok(doc) = Document::parse(&xml) else {
            warnings.push(format!("slide {}: damaged XML", i + 1));
            continue;
        };
        gradient_shapes += xml
            .matches("<a:gradFill")
            .count()
            .saturating_sub(xml.matches("<p:bgPr><a:gradFill").count());
        let rels = rels_for(&mut pkg, slide_path);
        let layout_path = rels
            .values()
            .find(|(t, _)| t == "slideLayout")
            .map(|(_, p)| p.clone());
        let layout_xml = layout_path.as_ref().and_then(|p| pkg.text(p));
        let layout_rels = layout_path
            .as_ref()
            .map(|p| rels_for(&mut pkg, p))
            .unwrap_or_default();
        let master_path = layout_rels
            .values()
            .find(|(t, _)| t == "slideMaster")
            .map(|(_, p)| p.clone());
        let master_xml = master_path.as_ref().and_then(|p| pkg.text(p));
        let master_rels = master_path
            .as_ref()
            .map(|p| rels_for(&mut pkg, p))
            .unwrap_or_default();
        let theme_xml = master_rels
            .values()
            .find(|(t, _)| t == "theme")
            .and_then(|(_, p)| pkg.text(p));
        let theme = theme_xml.as_deref().map(parse_theme).unwrap_or_default();
        let table_styles = table_styles_xml
            .as_deref()
            .map(|x| parse_table_styles(x, &theme))
            .unwrap_or_default();
        let layout_doc = layout_xml.as_deref().and_then(|x| Document::parse(x).ok());
        let master_doc = master_xml.as_deref().and_then(|x| Document::parse(x).ok());
        let layout_ph = layout_doc
            .as_ref()
            .map(|d| collect_placeholders(d, &theme))
            .unwrap_or_default();
        let master_ph = master_doc
            .as_ref()
            .map(|d| collect_placeholders(d, &theme))
            .unwrap_or_default();
        let master_styles = |ty: &str| {
            master_doc
                .as_ref()
                .map(|d| master_style(d, ty, &theme))
                .unwrap_or_default()
        };

        let default_text = theme.colors.get("dk1").copied().unwrap_or(Color::BLACK);
        let mut ctx = Ctx {
            shape_ids: HashMap::new(),
            table_styles: &table_styles,
            pkg: &mut pkg,
            theme: &theme,
            rels: &rels,
            slide_w,
            slide_h,
            layout_ph,
            master_ph,
            master_doc_styles: &master_styles,
            warnings: Vec::new(),
            slide_no: i + 1,
            default_text,
        };
        // background: slide, else layout, else master, else the theme's light colour
        let mut background = parse_background(&mut ctx, &doc);
        if background.is_none() {
            if let Some(d) = &layout_doc {
                let lr = layout_rels.clone();
                let mut c2 = Ctx {
                    rels: &lr,
                    ..reborrow(&mut ctx)
                };
                background = parse_background(&mut c2, d);
            }
        }
        if background.is_none() {
            if let Some(d) = &master_doc {
                let mr = master_rels.clone();
                let mut c2 = Ctx {
                    rels: &mr,
                    ..reborrow(&mut ctx)
                };
                background = parse_background(&mut c2, d);
            }
        }
        let background = background.unwrap_or(Background::Solid {
            color: theme.colors.get("lt1").copied().unwrap_or(Color::WHITE),
        });
        let dark_bg = matches!(&background, Background::Solid { color } if is_dark(*color))
            || matches!(&background, Background::Gradient { from, .. } if is_dark(*from));

        let mut elements = Vec::new();
        // master and layout decoration (non-placeholder shapes) sit behind the slide's own
        if let (Some(d), Some(_)) = (&layout_doc, &layout_path) {
            if let Some(tree) = desc(d.root_element(), "spTree") {
                let lr = layout_rels.clone();
                let mut c2 = Ctx {
                    rels: &lr,
                    ..reborrow(&mut ctx)
                };
                let mut deco = Vec::new();
                walk_decoration(&mut c2, tree, &mut deco, dark_bg);
                elements.extend(deco);
            }
        }
        if let Some(tree) = desc(doc.root_element(), "spTree") {
            walk_tree(&mut ctx, tree, GroupMap::identity(), &mut elements, dark_bg);
        }

        let ids = std::mem::take(&mut ctx.shape_ids);
        let has_text: Vec<bool> = elements
            .iter()
            .map(|e| crate::anim::text_of(e).is_some())
            .collect();
        let builds = parse_builds(&doc, &ids, &has_text, &theme, &mut anim);
        let slide_warnings = std::mem::take(&mut ctx.warnings);
        warnings.extend(slide_warnings);
        let notes_path = rels
            .values()
            .find(|(t, _)| t == "notesSlide")
            .map(|(_, p)| p.clone());
        let notes = notes_path
            .and_then(|p| pkg.text(&p))
            .map(|x| notes_text(&x))
            .unwrap_or_default();

        let mut s = Slide::new(format!("s{}", i + 1));
        s.label = format!("Slide {}", i + 1);
        s.background = background;
        s.elements = elements;
        s.notes = notes;
        s.transition = transition_of(&doc);
        s.builds = builds;
        slides.push(s);
    }

    let (embedded_fonts, summary) = read_embedded_fonts(&mut pkg, &pres, &pres_rels);
    crate::render::register_fonts(&embedded_fonts);
    let report = build_report(&slides, &warnings, &anim, gradient_shapes, &summary);
    // notes about what was kept or approximated belong to the report; the warnings list is for what
    // could not be drawn at all
    let warnings: Vec<String> = warnings
        .into_iter()
        .filter(|w| !w.starts_with("kept: ") && !w.starts_with("approx: "))
        .collect();
    Ok(Deck {
        id: title.to_lowercase().replace(' ', "-"),
        title: title.to_owned(),
        aspect: slide_w / slide_h,
        slides,
        origin: "Imported from PowerPoint (editable)".into(),
        warnings,
        report,
        embedded_fonts,
    })
}

#[derive(Default)]
struct EmbeddedSummary {
    loaded: Vec<String>,
    unusable: usize,
}

/// `<p:embeddedFontLst>`: each `<p:embeddedFont>` names a family and points at up to four faces.
fn read_embedded_fonts<R: Read + Seek>(
    pkg: &mut Pkg<R>,
    pres: &Document,
    rels: &Rels,
) -> (Vec<EmbeddedFont>, EmbeddedSummary) {
    use super::fonts::{decode_fntdata, FontData};
    let mut out = Vec::new();
    let mut sum = EmbeddedSummary::default();
    let Some(list) = desc(pres.root_element(), "embeddedFontLst") else {
        return (out, sum);
    };
    for ef in list
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "embeddedFont")
    {
        let Some(family) = child(ef, "font").and_then(|f| f.attribute("typeface")) else {
            continue;
        };
        for (tag, bold, italic) in [
            ("regular", false, false),
            ("bold", true, false),
            ("italic", false, true),
            ("boldItalic", true, true),
        ] {
            let Some(rid) = child(ef, tag).and_then(|n| {
                n.attributes()
                    .find(|a| a.name() == "id")
                    .map(|a| a.value().to_owned())
            }) else {
                continue;
            };
            let Some((_, path)) = rels.get(&rid) else {
                continue;
            };
            match pkg.bytes(path).map(|b| decode_fntdata(&b)) {
                Some(FontData::Font(data)) => {
                    // the renderer has regular and bold faces; italic variants are kept in the deck
                    // but only used when nothing else of the family exists
                    if !sum.loaded.iter().any(|l| l == family) {
                        sum.loaded.push(family.to_owned());
                    }
                    out.push(EmbeddedFont {
                        family: family.to_owned(),
                        bold,
                        italic,
                        data,
                    });
                }
                _ => sum.unusable += 1,
            }
        }
    }
    (out, sum)
}

// A second Ctx over the same package with other rels, for layout and master parts.
fn reborrow<'a, 'b, R: Read + Seek>(c: &'a mut Ctx<'b, R>) -> Ctx<'a, R> {
    Ctx {
        shape_ids: HashMap::new(),
        table_styles: c.table_styles,
        pkg: &mut *c.pkg,
        theme: c.theme,
        rels: c.rels,
        slide_w: c.slide_w,
        slide_h: c.slide_h,
        layout_ph: Vec::new(),
        master_ph: Vec::new(),
        master_doc_styles: c.master_doc_styles,
        warnings: Vec::new(),
        slide_no: c.slide_no,
        default_text: c.default_text,
    }
}

/// Layout decoration: pictures and filled shapes that are not placeholders.
fn walk_decoration<R: Read + Seek>(
    ctx: &mut Ctx<R>,
    tree: Node,
    out: &mut Vec<Element>,
    dark_bg: bool,
) {
    for n in tree.children().filter(|c| c.is_element()) {
        match n.tag_name().name() {
            "sp" if ph_of(n).is_none() => parse_sp(ctx, n, GroupMap::identity(), out, dark_bg),
            "pic" => {
                let mut v = Vec::new();
                let holder = n.document().root_element();
                let _ = holder;
                walk_tree_single(ctx, n, &mut v, dark_bg);
                out.extend(v);
            }
            _ => {}
        }
    }
}

fn walk_tree_single<R: Read + Seek>(
    ctx: &mut Ctx<R>,
    pic: Node,
    out: &mut Vec<Element>,
    dark_bg: bool,
) {
    // reuse walk_tree by treating the picture's parent as the tree but only this child matters
    let Some(sp_pr) = child(pic, "spPr") else {
        return;
    };
    let Some(xf) = xfrm_of(sp_pr) else { return };
    let _ = dark_bg;
    let Some(rid) = desc(pic, "blip").and_then(|b| {
        b.attributes()
            .find(|a| a.name() == "embed")
            .map(|a| a.value().to_owned())
    }) else {
        return;
    };
    if let Some(image) = image_from(ctx, &rid) {
        out.push(Element::Picture(Picture {
            rect: rect_of(xf, ctx.slide_w, ctx.slide_h),
            image,
            fit: ImageFit::Stretch,
            opacity: 1.0,
            crop: crop_of(pic),
        }));
    }
}

/// `a:blipFill/a:srcRect`: the sides cut away, in thousandths of a percent of the picture.
fn crop_of(pic: Node) -> Option<Crop> {
    let r = desc(pic, "srcRect")?;
    let f = |k: &str| num(r, k).unwrap_or(0.0) / 100_000.0;
    let c = Crop {
        left: f("l"),
        top: f("t"),
        right: f("r"),
        bottom: f("b"),
    };
    (c != Crop::default()).then_some(c)
}

fn notes_text(xml: &str) -> String {
    let Ok(doc) = Document::parse(xml) else {
        return String::new();
    };
    let mut out = Vec::new();
    for sp in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "sp")
    {
        let is_body = desc(sp, "ph")
            .map(|p| p.attribute("type") == Some("body"))
            .unwrap_or(false);
        if !is_body {
            continue;
        }
        if let Some(tx) = child(sp, "txBody") {
            for p in tx
                .children()
                .filter(|c| c.is_element() && c.tag_name().name() == "p")
            {
                let t: String = p
                    .descendants()
                    .filter(|n| n.is_element() && n.tag_name().name() == "t")
                    .filter_map(|n| n.text())
                    .collect();
                out.push(t);
            }
        }
    }
    out.join("\n").trim().to_owned()
}

fn count_elements(slides: &[Slide]) -> (usize, usize, usize) {
    let (mut t, mut sh, mut p) = (0, 0, 0);
    for s in slides {
        for e in &s.elements {
            match e {
                Element::Text(_) => t += 1,
                Element::Shape(_) => sh += 1,
                Element::Picture(_) => p += 1,
            }
        }
    }
    (t, sh, p)
}

/// The fidelity report: what was kept as authored, approximated, or dropped.
fn build_report(
    slides: &[Slide],
    warnings: &[String],
    anim: &AnimStats,
    gradient_shapes: usize,
    embedded: &EmbeddedSummary,
) -> Vec<ReportItem> {
    let item = |status, area: &str, detail: String| ReportItem {
        status,
        area: area.into(),
        detail,
    };
    let (t, sh, p) = count_elements(slides);
    let mut r = vec![
        item(ReportStatus::Preserved, "Layout", format!("{t} text boxes, {sh} shapes and {p} pictures keep their authored positions and sizes ({} slides, in order)", slides.len())),
        item(ReportStatus::Preserved, "Text", "run styles (size, bold, italic, underline, colour from the deck or its theme), alignment, bullets and levels, notes".into()),
        item(ReportStatus::Preserved, "Text", "line spacing (multiple or exact), space before and after paragraphs, text outline and text shadow (per run)".into()),
        item(ReportStatus::Preserved, "Pictures", "crops (a:srcRect)".into()),
        item(ReportStatus::Preserved, "Backgrounds", "solid, two-stop gradient and picture backgrounds, inherited from layout and master".into()),
    ];
    let mut fonts: Vec<String> = Vec::new();
    for s in slides {
        for e in &s.elements {
            let boxes: Vec<&TextBox> = match e {
                Element::Text(t) => vec![t],
                Element::Shape(sh) => sh.text.iter().collect(),
                _ => vec![],
            };
            for tb in boxes {
                for pa in &tb.paragraphs {
                    for run in &pa.runs {
                        if let Some(f) = &run.font {
                            if !crate::render::font_available(f) && !fonts.contains(f) {
                                fonts.push(f.clone());
                            }
                        }
                    }
                }
            }
        }
    }
    for f in fonts {
        r.push(item(ReportStatus::Approximated, "Fonts", format!("\"{f}\" is not available here and is drawn in {} (the original metrics may differ, so line breaks can move)", crate::render::BUILTIN_FAMILY)));
    }
    if !embedded.loaded.is_empty() {
        r.push(item(
            ReportStatus::Preserved,
            "Fonts",
            format!(
                "the deck's embedded fonts are loaded and used: {}",
                embedded.loaded.join(", ")
            ),
        ));
    }
    if embedded.unusable > 0 {
        r.push(item(ReportStatus::Dropped, "Fonts", format!("{} embedded font file(s) are compressed or damaged and cannot be read here, so those faces are substituted", embedded.unusable)));
    }
    if gradient_shapes > 0 {
        r.push(item(
            ReportStatus::Approximated,
            "Shapes",
            format!("{gradient_shapes} gradient fills are drawn as their first colour"),
        ));
    }
    if slides
        .iter()
        .any(|s| s.transition.kind != TransitionKind::Cut)
    {
        r.push(item(
            ReportStatus::Approximated,
            "Transitions",
            "fade, push and wipe are kept; other transitions become the nearest of these".into(),
        ));
    }
    if anim.mapped > 0 {
        r.push(item(
            ReportStatus::Preserved,
            "Animations",
            format!(
                "{} entrance/exit builds on {} slides (appear, fade, fly, wipe, zoom) play on each click, in order",
                anim.mapped, anim.slides
            ),
        ));
    }
    if !anim.as_fade.is_empty() {
        r.push(item(
            ReportStatus::Approximated,
            "Animations",
            format!(
                "these effects have no counterpart and play as a fade: {}",
                anim.as_fade.join(", ")
            ),
        ));
    }
    if anim.text_parts > 0 {
        r.push(item(
            ReportStatus::Preserved,
            "Animations",
            format!(
                "{} builds by paragraph or word play on their part of the text",
                anim.text_parts
            ),
        ));
    }
    if anim.whole_box > 0 {
        r.push(item(
            ReportStatus::Approximated,
            "Animations",
            format!(
                "{} builds could not be placed on their text and play as the whole text box at once",
                anim.whole_box
            ),
        ));
    }
    if anim.emphasis > 0 {
        r.push(item(
            ReportStatus::Preserved,
            "Animations",
            format!("{} emphasis and motion-path effects (grow/shrink, pulse, spin, colour change, paths) play", anim.emphasis),
        ));
    }
    if anim.dropped > 0 {
        r.push(item(
            ReportStatus::Dropped,
            "Animations",
            format!("{} effects with no motion we can play (emphasis other than scale, spin or colour, or one that names nothing) are not played; the element simply shows", anim.dropped),
        ));
    }
    for w in warnings {
        if let Some(rest) = w.strip_prefix("kept: ") {
            r.push(item(ReportStatus::Preserved, "Content", rest.into()));
        } else if let Some(rest) = w.strip_prefix("approx: ") {
            r.push(item(ReportStatus::Approximated, "Content", rest.into()));
        } else if w.contains("drawn as a rectangle") {
            r.push(item(ReportStatus::Approximated, "Shapes", w.clone()));
        } else {
            r.push(item(ReportStatus::Dropped, "Content", w.clone()));
        }
    }
    r
}
