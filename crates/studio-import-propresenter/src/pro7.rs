//! ProPresenter 7 documents (`.pro`, protobuf `rv.data.Presentation`) into the intermediate model.

use crate::ir::*;
use crate::media::{clean_path, MediaBuilder, MediaSource};
use crate::pb;
use crate::report::ImportReport;
use crate::rtf;
use crate::wire;
use crate::ImportError;
use prost::Message;
use std::collections::HashMap;

/// Slide size ProPresenter documents assume when a slide does not state one.
const DEFAULT_W: f64 = 1920.0;
const DEFAULT_H: f64 = 1080.0;

/// Field numbers of `Presentation` the typed definition decodes.
const KNOWN_PRESENTATION_FIELDS: [u32; 13] = [2, 3, 6, 7, 8, 10, 11, 12, 13, 14, 17, 18, 22];

fn color(c: &pb::Color) -> Rgba {
    let f = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [f(c.red), f(c.green), f(c.blue), f(c.alpha)]
}

fn id(u: &Option<pb::Uuid>) -> String {
    u.as_ref().map(|u| u.string.clone()).unwrap_or_default()
}

pub fn url_string(u: &pb::Url) -> String {
    if let Some(pb::url::Relative::Local(l)) = &u.relative {
        if !l.path.is_empty() {
            return l.path.clone();
        }
    }
    if let Some(pb::url::Relative::External(e)) = &u.relative {
        if !e.path.is_empty() {
            return e.path.clone();
        }
    }
    match &u.storage {
        Some(pb::url::Storage::AbsoluteString(s)) | Some(pb::url::Storage::RelativePath(s)) => {
            clean_path(s)
        }
        None => String::new(),
    }
}

fn action_name(t: i32) -> &'static str {
    match t {
        1 => "stage layout",
        2 => "media",
        3 => "timer",
        4 => "communication (MIDI/serial/network) command",
        5 => "clear",
        6 => "prop",
        7 => "mask",
        8 => "message",
        9 => "social media",
        10 => "multiscreen",
        11 => "slide",
        12 => "foreground media",
        13 => "background media",
        14 => "presentation document",
        15 => "prop slide",
        17 => "external presentation",
        18 => "audience look",
        19 => "audio input",
        20 => "audio bin playlist",
        21 => "media bin playlist",
        22 => "slide destination",
        23 => "macro",
        24 => "clear group",
        25 => "capture",
        26 => "library playlist",
        _ => "action of an unknown type",
    }
}

/// Map a ProPresenter transition effect name onto the nearest Studio transition word.
pub fn transition_word(name: &str) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    if n.contains("fade") || n.contains("dissolve") || n.contains("cross") {
        Some("fade")
    } else if n.contains("push")
        || n.contains("slide")
        || n.contains("move")
        || n.contains("reveal")
    {
        Some("push")
    } else if n.contains("wipe") {
        Some("wipe")
    } else if n.is_empty() || n.contains("cut") || n.contains("none") {
        Some("cut")
    } else {
        None
    }
}

struct Ctx<'a> {
    src_name: &'a str,
    w: f64,
    h: f64,
    media: MediaBuilder<'a>,
    rep: &'a mut ImportReport,
}

pub fn parse(
    bytes: &[u8],
    src_name: &str,
    source: &MediaSource,
    rep: &mut ImportReport,
) -> Result<Presentation, ImportError> {
    let doc = pb::Presentation::decode(bytes).map_err(|e| {
        ImportError::Corrupt(format!("{src_name}: not a ProPresenter 7 document ({e})"))
    })?;
    let mut ctx = Ctx {
        src_name,
        w: DEFAULT_W,
        h: DEFAULT_H,
        media: MediaBuilder::new(source),
        rep,
    };
    for u in wire::unknown_fields(bytes, &KNOWN_PRESENTATION_FIELDS) {
        match u.number {
            1 | 4 | 5 | 20 | 21 | 23 => {} // application info, dates, slideshow timing, licensing, music scale
            9 => ctx
                .rep
                .dropped(src_name, "chord chart", "a linked chord chart file"),
            15 => ctx.rep.dropped(
                src_name,
                "bible reference",
                "the presentation's Bible reference tag",
            ),
            19 => ctx.rep.dropped(
                src_name,
                "content destination",
                "the layer the presentation targets",
            ),
            n => ctx.rep.unknown(
                src_name,
                "document",
                format!(
                    "field {n} ({} bytes, wire type {}) is not known to this importer",
                    u.len, u.wire_type
                ),
            ),
        }
    }
    if doc.timeline.as_ref().is_some_and(|t| !t.cues.is_empty()) {
        ctx.rep
            .dropped(src_name, "timeline", "timeline cues and timecode triggers");
    }

    // Cues by id, in file order.
    let cues: HashMap<String, &pb::Cue> = doc
        .cues
        .iter()
        .filter_map(|c| c.uuid.as_ref().map(|u| (u.string.clone(), c)))
        .collect();
    let mut used: Vec<&str> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut aspect_set = false;
    let mut aspect = 16.0 / 9.0;

    for cg in &doc.cue_groups {
        let g = cg.group.clone().unwrap_or_default();
        let mut group = Group {
            id: id(&g.uuid),
            name: g.name.clone(),
            color: g.color.as_ref().map(color),
            slides: Vec::new(),
        };
        for cid in &cg.cue_identifiers {
            let Some(cue) = cues.get(&cid.string) else {
                ctx.rep.approximated(
                    src_name,
                    "slides",
                    "a group lists a slide that is not in the file; skipped",
                );
                continue;
            };
            used.push(cid.string.as_str());
            if let Some(s) = cue_to_slide(&mut ctx, cue, &doc, &mut aspect_set, &mut aspect) {
                group.slides.push(s);
            }
        }
        groups.push(group);
    }
    // Cues that no group lists would vanish; keep them in a group of their own.
    let orphans: Vec<&pb::Cue> = doc
        .cues
        .iter()
        .filter(|c| {
            c.uuid
                .as_ref()
                .is_none_or(|u| !used.contains(&u.string.as_str()))
        })
        .collect();
    if !orphans.is_empty() {
        let mut group = Group {
            id: "ungrouped".into(),
            name: "Ungrouped".into(),
            color: None,
            slides: Vec::new(),
        };
        for cue in orphans {
            if let Some(s) = cue_to_slide(&mut ctx, cue, &doc, &mut aspect_set, &mut aspect) {
                group.slides.push(s);
            }
        }
        if !group.slides.is_empty() {
            ctx.rep.approximated(
                src_name,
                "groups",
                "slides that belong to no group were collected into 'Ungrouped'",
            );
            groups.push(group);
        }
    }

    let arrangements: Vec<Arrangement> = doc
        .arrangements
        .iter()
        .map(|a| Arrangement {
            id: id(&a.uuid),
            name: a.name.clone(),
            group_ids: a
                .group_identifiers
                .iter()
                .map(|u| u.string.clone())
                .collect(),
        })
        .collect();
    for a in &arrangements {
        if a.group_ids
            .iter()
            .any(|g| !groups.iter().any(|x| &x.id == g))
        {
            ctx.rep.approximated(
                src_name,
                "arrangements",
                format!(
                    "arrangement '{}' names a group that is not in the file; that entry is skipped",
                    a.name
                ),
            );
        }
    }
    if !arrangements.is_empty() {
        ctx.rep
            .preserved(src_name, "arrangements", "arrangements (group order)");
    }
    let sel = doc
        .selected_arrangement
        .as_ref()
        .map(|u| u.string.clone())
        .filter(|s| !s.is_empty());

    let ccli = doc
        .ccli
        .as_ref()
        .map(|c| Ccli {
            author: c.author.clone(),
            artist: c.artist_credits.clone(),
            title: c.song_title.clone(),
            publisher: c.publisher.clone(),
            copyright_year: c.copyright_year,
            song_number: if c.song_number == 0 {
                String::new()
            } else {
                c.song_number.to_string()
            },
            album: c.album.clone(),
        })
        .unwrap_or_default();
    if !ccli.is_empty() {
        ctx.rep.preserved(src_name, "ccli", "CCLI / song metadata");
    }

    let mut background = match &doc.background {
        Some(b) if b.is_enabled => bg_from(b),
        _ => Background::None,
    };
    if matches!(background, Background::None) {
        // Presentations without their own background use the slide backgrounds.
        background = Background::None;
    }
    // Slides without a background of their own take the document's.
    if !matches!(background, Background::None) {
        for g in &mut groups {
            for s in &mut g.slides {
                if matches!(s.background, Background::None) {
                    s.background = background.clone();
                }
            }
        }
    }
    let media = ctx.media.items;
    for m in &media {
        if m.bytes.is_none() {
            ctx.rep.approximated(
                src_name,
                "media",
                format!(
                    "'{}' was not in the import (kept as a reference, not copied)",
                    m.file_name
                ),
            );
        }
    }
    Ok(Presentation {
        id: id(&doc.uuid),
        name: doc.name.clone(),
        category: doc.category.clone(),
        notes: doc.notes.clone(),
        aspect: aspect as f32,
        background,
        groups,
        arrangements,
        selected_arrangement: sel,
        ccli,
        music_key: doc.music_key.clone(),
        media,
        source: format!("pro7:{src_name}"),
    })
}

fn bg_from(b: &pb::Background) -> Background {
    if let Some(c) = &b.color {
        return Background::Solid { color: color(c) };
    }
    if let Some(g) = &b.gradient {
        return gradient(g);
    }
    Background::None
}

fn gradient(g: &pb::Gradient) -> Background {
    let from = g
        .stops
        .first()
        .and_then(|s| s.color.as_ref())
        .map(color)
        .unwrap_or([0, 0, 0, 255]);
    let to = g
        .stops
        .last()
        .and_then(|s| s.color.as_ref())
        .map(color)
        .unwrap_or(from);
    Background::Gradient {
        from,
        to,
        angle: g.angle as f32,
    }
}

fn cue_to_slide(
    ctx: &mut Ctx<'_>,
    cue: &pb::Cue,
    doc: &pb::Presentation,
    aspect_set: &mut bool,
    aspect: &mut f64,
) -> Option<Slide> {
    let mut slide = Slide {
        id: id(&cue.uuid),
        label: cue.name.clone(),
        ..Default::default()
    };
    let mut have_slide = false;
    for a in &cue.actions {
        match &a.data {
            Some(pb::action::Data::Slide(st)) if st.presentation.is_some() => {
                let ps = st.presentation.as_ref().unwrap();
                have_slide = true;
                if let Some(base) = &ps.base_slide {
                    if let Some(sz) = &base.size {
                        if sz.width > 1.0 && sz.height > 1.0 {
                            ctx.w = sz.width;
                            ctx.h = sz.height;
                            if !*aspect_set {
                                *aspect = sz.width / sz.height;
                                *aspect_set = true;
                            }
                        }
                    }
                    slide_content(ctx, base, &mut slide);
                }
                if let Some(n) = &ps.notes {
                    let t: Vec<String> = rtf::parse(&n.rtf_data).iter().map(|p| p.text()).collect();
                    slide.notes = t.join("\n");
                    if !slide.notes.trim().is_empty() {
                        ctx.rep.preserved(ctx.src_name, "notes", "slide notes");
                    }
                }
                let tr = ps.transition.as_ref().or(doc.transition.as_ref());
                if let Some(t) = tr {
                    let name = t
                        .effect
                        .as_ref()
                        .map(|e| e.name.clone())
                        .unwrap_or_default();
                    if t.duration > 0.0 || !name.is_empty() {
                        match transition_word(&name) {
                            Some(_) if name.is_empty() => {}
                            Some(w) => {
                                slide.transition = Some(Transition {
                                    name: w.into(),
                                    ms: (t.duration * 1000.0) as u32,
                                });
                                if !name.eq_ignore_ascii_case(w) {
                                    ctx.rep.approximated(
                                        ctx.src_name,
                                        "transitions",
                                        format!("'{name}' becomes a {w}"),
                                    );
                                } else {
                                    ctx.rep.preserved(ctx.src_name, "transitions", name);
                                }
                            }
                            None => ctx.rep.dropped(
                                ctx.src_name,
                                "transitions",
                                format!("'{name}' has no Studio equivalent (cut instead)"),
                            ),
                        }
                    }
                }
            }
            Some(pb::action::Data::Media(m)) => {
                if let Some(media) = &m.element {
                    media_background(ctx, media, &mut slide);
                }
            }
            Some(pb::action::Data::Background(b)) => {
                if let Some(bg) = &b.element {
                    slide.background = bg_from(bg);
                    ctx.rep
                        .preserved(ctx.src_name, "background", "background fill");
                }
            }
            _ => {
                if a.r#type != 11 {
                    ctx.rep.dropped(
                        ctx.src_name,
                        "cues and actions",
                        format!(
                            "{} action on a slide (no Studio equivalent)",
                            action_name(a.r#type)
                        ),
                    );
                }
            }
        }
    }
    if slide.label.is_empty() {
        if let Some(l) = cue
            .actions
            .iter()
            .find_map(|a| a.label.as_ref())
            .map(|l| l.text.clone())
        {
            slide.label = l;
        }
    }
    // A cue with no slide (only media / actions) still becomes a slide so a background-only cue
    // keeps its place in the group.
    let _ = have_slide;
    Some(slide)
}

fn media_background(ctx: &mut Ctx<'_>, media: &pb::Media, slide: &mut Slide) {
    let Some(url) = &media.url else { return };
    let original = url_string(url);
    if original.is_empty() {
        return;
    }
    let (idx, _found) = ctx.media.add(&original);
    let kind = ctx.media.items[idx].kind;
    match (&media.kind, kind) {
        (Some(pb::media::Kind::Audio(_)), _) | (_, MediaKind::Audio) => {
            ctx.rep.dropped(
                ctx.src_name,
                "audio",
                format!(
                    "audio cue '{}' on a slide (not carried over)",
                    ctx.media.items[idx].file_name
                ),
            );
        }
        (Some(pb::media::Kind::LiveVideo(_)), _) => {
            ctx.rep
                .dropped(ctx.src_name, "live video", "live video input on a slide")
        }
        (Some(pb::media::Kind::WebContent(_)), _) => {
            ctx.rep
                .dropped(ctx.src_name, "web content", "web content on a slide")
        }
        _ => {
            slide.background = Background::Media { media: idx };
            ctx.rep
                .preserved(ctx.src_name, "background", "image/video background");
        }
    }
}

fn slide_content(ctx: &mut Ctx<'_>, base: &pb::Slide, slide: &mut Slide) {
    if base.draws_background_color {
        if let Some(c) = &base.background_color {
            slide.background = Background::Solid { color: color(c) };
        }
    }
    for se in &base.elements {
        if !se.data_links.is_empty() {
            ctx.rep.dropped(
                ctx.src_name,
                "data links",
                "live-linked text (timers, clocks, feeds); the fixed text is kept",
            );
        }
        if se.build_in.is_some() || se.build_out.is_some() {
            ctx.rep.dropped(
                ctx.src_name,
                "build animations",
                "element build-in / build-out animations",
            );
        }
        let Some(el) = &se.element else { continue };
        if el.hidden {
            ctx.rep
                .dropped(ctx.src_name, "elements", "a hidden element");
            continue;
        }
        let rect = rect_of(ctx, el);
        if el.rotation.abs() > 0.01 {
            ctx.rep
                .approximated(ctx.src_name, "layout", "rotated element drawn unrotated");
        }
        if let Some(t) = &el.text {
            if !t.rtf_data.is_empty() {
                if let Some(tb) = text_box(ctx, el, t, rect) {
                    slide.elements.push(Element::Text(tb));
                    continue;
                }
            }
        }
        // Non-text element: media fill, or a coloured shape.
        let opacity = if el.opacity == 0.0 {
            1.0
        } else {
            el.opacity as f32
        };
        let fill = el.fill.as_ref().filter(|f| f.enable);
        match fill.and_then(|f| f.kind.as_ref()) {
            Some(pb::fill::Kind::Media(m)) => {
                if let Some(u) = &m.url {
                    let original = url_string(u);
                    let (idx, _) = ctx.media.add(&original);
                    match ctx.media.items[idx].kind {
                        MediaKind::Image => {
                            slide.elements.push(Element::Picture(Picture { rect, media: idx, opacity }));
                            ctx.rep.preserved(ctx.src_name, "pictures", "picture element with position");
                        }
                        MediaKind::Video if rect[2] > 0.9 && rect[3] > 0.9 => {
                            slide.background = Background::Media { media: idx };
                            ctx.rep.approximated(ctx.src_name, "pictures", "full-slide video element used as the slide background");
                        }
                        _ => ctx.rep.dropped(ctx.src_name, "pictures", "video or audio inside a slide element (only full-slide video backgrounds are carried over)"),
                    }
                }
            }
            Some(pb::fill::Kind::Color(c)) => {
                push_shape(ctx, el, rect, Some(color(c)), opacity, slide)
            }
            Some(pb::fill::Kind::Gradient(g)) => {
                let first = g.stops.first().and_then(|s| s.color.as_ref()).map(color);
                ctx.rep.approximated(
                    ctx.src_name,
                    "shapes",
                    "gradient fill drawn as its first colour",
                );
                push_shape(ctx, el, rect, first, opacity, slide);
            }
            None => {
                if el.stroke.as_ref().is_some_and(|s| s.enable) {
                    push_shape(ctx, el, rect, None, opacity, slide);
                }
            }
        }
    }
}

fn push_shape(
    ctx: &mut Ctx<'_>,
    el: &pb::GraphicsElement,
    rect: Rect,
    fill: Option<Rgba>,
    opacity: f32,
    slide: &mut Slide,
) {
    let (kind, radius) = match el.path.as_ref().and_then(|p| p.shape.as_ref()) {
        Some(s) => match s.r#type {
            2 => (ShapeKind::Ellipse, 0.0),
            3 | 4 => (ShapeKind::Triangle, 0.0),
            11 => (
                ShapeKind::RoundRect,
                s.rounded_rectangle
                    .as_ref()
                    .map(|r| r.roundness as f32)
                    .unwrap_or(0.1)
                    .clamp(0.0, 0.5),
            ),
            1 | 0 => (ShapeKind::Rect, 0.0),
            _ => {
                ctx.rep
                    .approximated(ctx.src_name, "shapes", "custom shape drawn as a rectangle");
                (ShapeKind::Rect, 0.0)
            }
        },
        None => (ShapeKind::Rect, 0.0),
    };
    let stroke = el
        .stroke
        .as_ref()
        .filter(|s| s.enable && s.width > 0.0)
        .and_then(|s| {
            s.color
                .as_ref()
                .map(|c| (color(c), (s.width / ctx.h) as f32))
        });
    slide.elements.push(Element::Shape(Shape {
        kind,
        rect,
        fill,
        stroke,
        radius,
        opacity,
    }));
    ctx.rep.preserved(ctx.src_name, "shapes", "filled shape");
}

fn rect_of(ctx: &Ctx<'_>, el: &pb::GraphicsElement) -> Rect {
    let b = el.bounds.clone().unwrap_or_default();
    let o = b.origin.unwrap_or_default();
    let s = b.size.unwrap_or(pb::Size {
        width: ctx.w,
        height: ctx.h,
    });
    [
        (o.x / ctx.w) as f32,
        (o.y / ctx.h) as f32,
        (s.width / ctx.w) as f32,
        (s.height / ctx.h) as f32,
    ]
}

fn text_box(
    ctx: &mut Ctx<'_>,
    el: &pb::GraphicsElement,
    t: &pb::Text,
    rect: Rect,
) -> Option<TextBox> {
    let paras = rtf::parse(&t.rtf_data);
    if paras.iter().all(|p| p.text().trim().is_empty()) {
        return None;
    }
    let attrs = t.attributes.clone().unwrap_or_default();
    let default_size = attrs
        .font
        .as_ref()
        .map(|f| f.size)
        .filter(|s| *s > 0.0)
        .unwrap_or(60.0);
    let default_color = attrs
        .text_solid_fill
        .as_ref()
        .map(color)
        .unwrap_or([255, 255, 255, 255]);
    let caps = attrs.capitalization;
    if caps == 2 || caps == 3 || caps == 4 {
        ctx.rep.approximated(
            ctx.src_name,
            "text",
            "small-caps / title-case capitalization drawn as typed",
        );
    }
    let mut fonts_seen: Vec<String> = Vec::new();
    let mut out_paras = Vec::new();
    for p in &paras {
        let mut runs = Vec::new();
        for r in &p.runs {
            let mut text = r.text.clone();
            if caps == 1 {
                text = text.to_uppercase();
            }
            let font = r.font.clone().or_else(|| {
                attrs
                    .font
                    .as_ref()
                    .map(|f| f.name.clone())
                    .filter(|n| !n.is_empty())
            });
            if let Some(f) = &font {
                if !fonts_seen.contains(f) {
                    fonts_seen.push(f.clone());
                }
            }
            runs.push(Run {
                text,
                size: (r.size_pt.map(f64::from).unwrap_or(default_size) / ctx.h) as f32,
                bold: r.bold || attrs.font.as_ref().is_some_and(|f| f.bold),
                italic: r.italic || attrs.font.as_ref().is_some_and(|f| f.italic),
                underline: r.underline
                    || attrs.underline_style.as_ref().is_some_and(|u| u.style != 0),
                color: r.color.unwrap_or(default_color),
                font,
            });
        }
        out_paras.push(Paragraph {
            runs,
            align: p.align,
        });
    }
    for f in fonts_seen {
        ctx.rep.preserved(
            ctx.src_name,
            "fonts",
            format!("font '{f}' requested (substituted at render time if missing)"),
        );
    }
    // Paragraph alignment from the attributes when the RTF carried none.
    let attr_align = attrs.paragraph_style.as_ref().map(|p| match p.alignment {
        1 => Align::Right,
        2 => Align::Center,
        3 => Align::Justified,
        _ => Align::Left,
    });
    for p in &mut out_paras {
        if p.align.is_none() {
            p.align = attr_align;
        }
    }
    let outline = (attrs.stroke_width > 0.0).then(|| Outline {
        color: attrs
            .stroke_color
            .as_ref()
            .map(color)
            .unwrap_or([0, 0, 0, 255]),
        width: (attrs.stroke_width / ctx.h) as f32,
    });
    let shadow = t
        .shadow
        .as_ref()
        .filter(|s| s.enable)
        .or(el.shadow.as_ref().filter(|s| s.enable))
        .map(|s| {
            let a = s.angle.to_radians();
            let mut c = s.color.as_ref().map(color).unwrap_or([0, 0, 0, 255]);
            if s.opacity > 0.0 && s.opacity < 1.0 {
                c[3] = (f64::from(c[3]) * s.opacity) as u8;
            }
            Shadow {
                color: c,
                dx: (s.offset * a.cos() / ctx.h) as f32,
                dy: (-s.offset * a.sin() / ctx.h) as f32,
                blur: (s.radius / ctx.h) as f32,
            }
        });
    if outline.is_some() {
        ctx.rep
            .preserved(ctx.src_name, "text styling", "text outline");
    }
    if shadow.is_some() {
        ctx.rep
            .preserved(ctx.src_name, "text styling", "text shadow");
    }
    ctx.rep.preserved(
        ctx.src_name,
        "text",
        "positioned text with fonts, sizes, colours and alignment",
    );
    let autofit = match t.scale_behavior {
        2 => AutoFit::Shrink,
        3 | 4 => AutoFit::Fill,
        1 => {
            ctx.rep.approximated(
                ctx.src_name,
                "text",
                "'adjust box height to text' drawn at the box size",
            );
            AutoFit::None
        }
        _ => AutoFit::None,
    };
    if t.transform != 0 {
        ctx.rep.approximated(
            ctx.src_name,
            "text",
            "text transform (single line / one word per line) not applied",
        );
    }
    if matches!(attrs.stroke_width, w if w < 0.0) {
        ctx.rep
            .unknown(ctx.src_name, "text styling", "negative stroke width");
    }
    let margins = t.margins.clone().unwrap_or_default();
    let w = (rect[2] as f64 * ctx.w).max(1.0);
    let line_height = attrs
        .paragraph_style
        .as_ref()
        .map(|p| p.line_height_multiple)
        .filter(|v| *v > 0.0)
        .map(|v| (v * 1.2) as f32)
        .unwrap_or(1.2);
    Some(TextBox {
        name: el.name.clone(),
        rect,
        paragraphs: out_paras,
        valign: match t.vertical_alignment {
            1 => VAlign::Middle,
            2 => VAlign::Bottom,
            _ => VAlign::Top,
        },
        autofit,
        outline,
        shadow,
        line_height,
        padding: (margins.left / w) as f32,
        rotation_deg: el.rotation as f32,
        opacity: if el.opacity == 0.0 {
            1.0
        } else {
            el.opacity as f32
        },
    })
}
