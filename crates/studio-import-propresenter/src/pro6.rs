//! ProPresenter 6 documents (`.pro6`, XML) into the intermediate model.
//!
//! The format is self-describing XML; element and attribute names below are the ones visible in
//! such files. Text is stored as base64 RTF, positions as `{x y z w h}` and colours as
//! `"r g b a"` floats. Anything not recognised is listed in the report.

use crate::ir::*;
use crate::media::{MediaBuilder, MediaSource};
use crate::report::ImportReport;
use crate::rtf;
use crate::ImportError;
use base64::Engine;
use roxmltree::{Document, Node, ParsingOptions};

fn attr<'a>(n: Node<'a, '_>, k: &str) -> &'a str {
    n.attribute(k).unwrap_or("")
}

fn floats(s: &str) -> Vec<f64> {
    s.split(|c: char| {
        !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e' || c == 'E' || c == '+')
    })
    .filter(|t| !t.is_empty())
    .filter_map(|t| t.parse::<f64>().ok())
    .collect()
}

fn color(s: &str) -> Option<Rgba> {
    let v = floats(s);
    if v.len() < 3 {
        return None;
    }
    let f = |x: f64| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    Some([
        f(v[0]),
        f(v[1]),
        f(v[2]),
        v.get(3).map(|a| f(*a)).unwrap_or(255),
    ])
}

fn child_by_ivar<'a, 'b>(n: Node<'a, 'b>, ivar: &str) -> Option<Node<'a, 'b>> {
    n.children()
        .find(|c| c.is_element() && c.attribute("rvXMLIvarName") == Some(ivar))
}

fn b64_text(n: Node<'_, '_>) -> Vec<u8> {
    let t: String = n
        .text()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(t.as_bytes())
        .unwrap_or_default()
}

struct Ctx<'a> {
    src: &'a str,
    w: f64,
    h: f64,
    media: MediaBuilder<'a>,
    rep: &'a mut ImportReport,
}

/// Cheap nesting check before handing text to the XML parser, so a hostile file cannot blow the
/// stack. Real documents nest a dozen levels.
pub fn xml_depth_ok(b: &[u8]) -> bool {
    let (mut depth, mut max) = (0i64, 0i64);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            match b.get(i + 1) {
                Some(b'/') => depth -= 1,
                Some(b'?') | Some(b'!') => {}
                _ => {
                    depth += 1;
                    max = max.max(depth);
                    if max > 128 {
                        return false;
                    }
                }
            }
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'>') {
            depth -= 1;
        }
        i += 1;
    }
    true
}

pub fn parse(
    bytes: &[u8],
    src: &str,
    source: &MediaSource,
    rep: &mut ImportReport,
) -> Result<Presentation, ImportError> {
    if !xml_depth_ok(bytes) {
        return Err(ImportError::Corrupt(format!(
            "{src}: XML is nested too deeply"
        )));
    }
    let text = std::str::from_utf8(bytes)
        .map(str::to_owned)
        .unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned());
    let doc = Document::parse_with_options(
        &text,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 5_000_000,
            entity_resolver: None,
        },
    )
    .map_err(|e| ImportError::Corrupt(format!("{src}: not valid ProPresenter 6 XML ({e})")))?;
    let root = doc.root_element();
    if !root.tag_name().name().starts_with("RV") {
        return Err(ImportError::Corrupt(format!(
            "{src}: not a ProPresenter 6 document"
        )));
    }
    let w = attr(root, "width")
        .parse::<f64>()
        .ok()
        .filter(|v| *v > 1.0)
        .unwrap_or(1920.0);
    let h = attr(root, "height")
        .parse::<f64>()
        .ok()
        .filter(|v| *v > 1.0)
        .unwrap_or(1080.0);
    let mut ctx = Ctx {
        src,
        w,
        h,
        media: MediaBuilder::new(source),
        rep,
    };

    let mut groups = Vec::new();
    if let Some(arr) = child_by_ivar(root, "groups") {
        for g in arr.children().filter(|c| c.is_element()) {
            let mut group = Group {
                id: attr(g, "uuid").to_owned(),
                name: attr(g, "name").to_owned(),
                color: color(attr(g, "color")),
                slides: Vec::new(),
            };
            if let Some(slides) = child_by_ivar(g, "slides") {
                for s in slides.children().filter(|c| c.is_element()) {
                    group.slides.push(slide(&mut ctx, s));
                }
            }
            groups.push(group);
        }
    } else {
        ctx.rep
            .approximated(src, "slides", "no slide groups found in the document");
    }

    let mut arrangements = Vec::new();
    if let Some(arr) = child_by_ivar(root, "arrangements") {
        for a in arr.children().filter(|c| c.is_element()) {
            let ids = child_by_ivar(a, "groupIDs")
                .map(|g| {
                    g.children()
                        .filter(|c| c.is_element())
                        .map(|c| c.text().unwrap_or("").trim().to_owned())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            arrangements.push(Arrangement {
                id: attr(a, "uuid").to_owned(),
                name: attr(a, "name").to_owned(),
                group_ids: ids,
            });
        }
        if !arrangements.is_empty() {
            ctx.rep
                .preserved(src, "arrangements", "arrangements (group order)");
        }
    }

    let ccli = Ccli {
        author: attr(root, "CCLIAuthor").into(),
        artist: attr(root, "CCLIArtistCredits").into(),
        title: attr(root, "CCLISongTitle").into(),
        publisher: attr(root, "CCLIPublisher").into(),
        copyright_year: attr(root, "CCLICopyrightYear").parse().unwrap_or(0),
        song_number: attr(root, "CCLISongNumber").trim_matches('0').to_owned(),
        album: String::new(),
    };
    if !ccli.is_empty() {
        ctx.rep.preserved(src, "ccli", "CCLI / song metadata");
    }
    if root
        .children()
        .any(|c| c.is_element() && c.tag_name().name() == "RVTimeline")
    {
        // An empty timeline is common; only report when it has cues.
        if root
            .descendants()
            .any(|d| d.is_element() && d.tag_name().name().ends_with("TimelineCue"))
        {
            ctx.rep.dropped(src, "timeline", "timeline cues");
        }
    }
    let media = ctx.media.items;
    for m in &media {
        if m.bytes.is_none() {
            ctx.rep.approximated(
                src,
                "media",
                format!(
                    "'{}' was not in the import (kept as a reference, not copied)",
                    m.file_name
                ),
            );
        }
    }
    let bg = color(attr(root, "backgroundColor")).map(|c| Background::Solid { color: c });
    Ok(Presentation {
        id: attr(root, "uuid").to_owned(),
        name: {
            let t = attr(root, "CCLISongTitle");
            if t.is_empty() {
                src.trim_end_matches(".pro6").to_owned()
            } else {
                t.to_owned()
            }
        },
        category: attr(root, "category").into(),
        notes: attr(root, "notes").into(),
        aspect: (w / h) as f32,
        background: bg.unwrap_or(Background::None),
        groups,
        arrangements,
        selected_arrangement: Some(attr(root, "selectedArrangementID").to_owned())
            .filter(|s| !s.is_empty()),
        ccli,
        music_key: String::new(),
        media,
        source: format!("pro6:{src}"),
    })
}

fn slide(ctx: &mut Ctx<'_>, s: Node<'_, '_>) -> Slide {
    let mut out = Slide {
        id: attr(s, "UUID").to_owned(),
        label: attr(s, "label").to_owned(),
        notes: attr(s, "notes").to_owned(),
        ..Default::default()
    };
    if !out.notes.trim().is_empty() {
        ctx.rep.preserved(ctx.src, "notes", "slide notes");
    }
    if attr(s, "drawingBackgroundColor") == "1" {
        if let Some(c) = color(attr(s, "backgroundColor")) {
            out.background = Background::Solid { color: c };
        }
    }
    if let Some(cues) = child_by_ivar(s, "cues") {
        for c in cues.children().filter(|c| c.is_element()) {
            let tag = c.tag_name().name();
            let src = c.descendants().filter(|d| d.is_element()).find_map(|d| {
                d.attribute("source")
                    .or(d.attribute("filePath"))
                    .filter(|v| !v.is_empty())
            });
            match src {
                Some(p)
                    if tag.contains("Media") || tag.contains("Image") || tag.contains("Video") =>
                {
                    let (idx, _) = ctx.media.add(p);
                    match ctx.media.items[idx].kind {
                        MediaKind::Image | MediaKind::Video => {
                            out.background = Background::Media { media: idx };
                            ctx.rep
                                .preserved(ctx.src, "background", "image/video background");
                        }
                        MediaKind::Audio => {
                            ctx.rep.dropped(ctx.src, "audio", "audio cue on a slide")
                        }
                        MediaKind::Other => ctx.rep.dropped(
                            ctx.src,
                            "media",
                            format!("media of unknown type ({})", crate::media::basename(p)),
                        ),
                    }
                }
                _ => ctx.rep.dropped(
                    ctx.src,
                    "cues and actions",
                    format!(
                        "{} on a slide (no Studio equivalent)",
                        tag.trim_start_matches("RV")
                    ),
                ),
            }
        }
    }
    if let Some(els) = child_by_ivar(s, "displayElements") {
        for e in els.children().filter(|c| c.is_element()) {
            element(ctx, e, &mut out);
        }
    }
    out
}

fn rect(ctx: &Ctx<'_>, e: Node<'_, '_>) -> Rect {
    let v = child_by_ivar(e, "position")
        .map(|p| floats(p.text().unwrap_or("")))
        .unwrap_or_default();
    let (x, y, w, h) = match v.len() {
        5 => (v[0], v[1], v[3], v[4]),
        4 => (v[0], v[1], v[2], v[3]),
        _ => (0.0, 0.0, ctx.w, ctx.h),
    };
    [
        (x / ctx.w) as f32,
        (y / ctx.h) as f32,
        (w / ctx.w) as f32,
        (h / ctx.h) as f32,
    ]
}

fn element(ctx: &mut Ctx<'_>, e: Node<'_, '_>, slide: &mut Slide) {
    let tag = e.tag_name().name();
    let r = rect(ctx, e);
    if attr(e, "rotation")
        .parse::<f64>()
        .is_ok_and(|v| v.abs() > 0.01)
    {
        ctx.rep
            .approximated(ctx.src, "layout", "rotated element drawn unrotated");
    }
    match tag {
        "RVTextElement" => {
            let rtf_bytes = child_by_ivar(e, "RTFData")
                .map(b64_text)
                .unwrap_or_default();
            let paras: Vec<rtf::RtfPara> = if !rtf_bytes.is_empty() {
                rtf::parse(&rtf_bytes)
            } else if let Some(p) = child_by_ivar(e, "PlainText") {
                let t = b64_text(p);
                rtf::parse(&t)
            } else {
                Vec::new()
            };
            if paras.iter().all(|p| p.text().trim().is_empty()) {
                return;
            }
            let h = ctx.h;
            let mut fonts: Vec<String> = Vec::new();
            let out_paras: Vec<Paragraph> = paras
                .iter()
                .map(|p| Paragraph {
                    align: p.align,
                    runs: p
                        .runs
                        .iter()
                        .map(|r| {
                            if let Some(f) = &r.font {
                                if !fonts.contains(f) {
                                    fonts.push(f.clone());
                                }
                            }
                            Run {
                                text: r.text.clone(),
                                size: (r.size_pt.map(f64::from).unwrap_or(60.0) / h) as f32,
                                bold: r.bold,
                                italic: r.italic,
                                underline: r.underline,
                                color: r.color.unwrap_or([255, 255, 255, 255]),
                                font: r.font.clone(),
                            }
                        })
                        .collect(),
                })
                .collect();
            for f in fonts {
                ctx.rep.preserved(
                    ctx.src,
                    "fonts",
                    format!("font '{f}' requested (substituted at render time if missing)"),
                );
            }
            // shadow="blur|r g b a|{x, y}"
            let shadow = if attr(e, "drawingShadow") == "1" {
                child_by_ivar(e, "shadow").and_then(|s| {
                    let t = s.text().unwrap_or("");
                    let parts: Vec<&str> = t.split('|').collect();
                    let blur = parts.first().and_then(|p| p.trim().parse::<f64>().ok())?;
                    let c = parts
                        .get(1)
                        .and_then(|p| color(p))
                        .unwrap_or([0, 0, 0, 255]);
                    let o = parts.get(2).map(|p| floats(p)).unwrap_or_default();
                    Some(Shadow {
                        color: c,
                        dx: (o.first().copied().unwrap_or(0.0) / h) as f32,
                        // Cocoa shadow offsets point up for positive y.
                        dy: (-o.get(1).copied().unwrap_or(0.0) / h) as f32,
                        blur: (blur / h) as f32,
                    })
                })
            } else {
                None
            };
            if shadow.is_some() {
                ctx.rep.preserved(ctx.src, "text styling", "text shadow");
            }
            let outline = if attr(e, "drawingStroke") == "1" {
                child_by_ivar(e, "stroke").and_then(|d| {
                    let mut col = None;
                    let mut width = None;
                    for c in d.children().filter(|c| c.is_element()) {
                        let key = c.attribute("rvXMLDictionaryKey").unwrap_or("");
                        if key.contains("Color") {
                            col = color(c.text().unwrap_or(""));
                        } else if key.contains("Width") {
                            width = c.text().and_then(|t| t.trim().parse::<f64>().ok());
                        }
                    }
                    Some(Outline {
                        color: col.unwrap_or([0, 0, 0, 255]),
                        width: (width? / h) as f32,
                    })
                })
            } else {
                None
            };
            if outline.is_some() {
                ctx.rep.preserved(ctx.src, "text styling", "text outline");
            }
            ctx.rep.preserved(
                ctx.src,
                "text",
                "positioned text with fonts, sizes, colours and alignment",
            );
            let autofit = if attr(e, "adjustsHeightToFit") == "1" {
                ctx.rep.approximated(
                    ctx.src,
                    "text",
                    "'adjust box height to text' drawn at the box size",
                );
                AutoFit::None
            } else {
                AutoFit::Shrink
            };
            slide.elements.push(Element::Text(TextBox {
                name: attr(e, "displayName").to_owned(),
                rect: r,
                paragraphs: out_paras,
                valign: match attr(e, "verticalAlignment") {
                    "1" => VAlign::Middle,
                    "2" => VAlign::Bottom,
                    _ => VAlign::Top,
                },
                autofit,
                outline,
                shadow,
                line_height: 1.2,
                padding: 0.0,
                rotation_deg: attr(e, "rotation").parse().unwrap_or(0.0),
                opacity: 1.0,
            }));
        }
        "RVShapeElement" => {
            let fill = if attr(e, "drawingFill") == "1" {
                color(attr(e, "fillColor"))
            } else {
                None
            };
            slide.elements.push(Element::Shape(Shape {
                kind: ShapeKind::Rect,
                rect: r,
                fill,
                stroke: None,
                radius: 0.0,
                opacity: 1.0,
            }));
            ctx.rep.preserved(ctx.src, "shapes", "filled shape");
        }
        "RVImageElement" => {
            let p = attr(e, "source");
            if p.is_empty() {
                return;
            }
            let (idx, _) = ctx.media.add(p);
            slide.elements.push(Element::Picture(Picture {
                rect: r,
                media: idx,
                opacity: 1.0,
            }));
            ctx.rep
                .preserved(ctx.src, "pictures", "picture element with position");
        }
        other => ctx.rep.dropped(
            ctx.src,
            "elements",
            format!(
                "{} element (no Studio equivalent)",
                other.trim_start_matches("RV")
            ),
        ),
    }
}
