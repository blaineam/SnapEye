//! Conversion of an imported [`Presentation`] into `studio-slides` decks and songs.

use crate::ir::{self, Background as IrBg, Element as IrEl, MediaKind, Presentation};
use crate::report::{ImportReport, Severity};
use studio_slides as ss;

fn col(c: ir::Rgba) -> ss::Color {
    ss::Color(c[0], c[1], c[2], c[3])
}

fn rect(r: ir::Rect) -> ss::Rect {
    ss::Rect::new(r[0], r[1], r[2], r[3])
}

fn halign(a: Option<ir::Align>) -> Option<ss::HAlign> {
    a.map(|a| match a {
        ir::Align::Left | ir::Align::Justified => ss::HAlign::Left,
        ir::Align::Center => ss::HAlign::Center,
        ir::Align::Right => ss::HAlign::Right,
    })
}

/// The folder (inside the project) imported media is expected under.
pub const MEDIA_DIR: &str = "media";

fn background(p: &Presentation, b: &IrBg, src: &str, rep: &mut ImportReport) -> ss::Background {
    match b {
        IrBg::None => ss::Background::default(),
        IrBg::Solid { color } => ss::Background::Solid { color: col(*color) },
        IrBg::Gradient { from, to, angle } => ss::Background::Gradient {
            from: col(*from),
            to: col(*to),
            angle: *angle,
        },
        IrBg::Media { media } => {
            let Some(m) = p.media.get(*media) else {
                return ss::Background::default();
            };
            match m.kind {
                MediaKind::Video => ss::Background::Motion {
                    source: format!("{MEDIA_DIR}/{}", m.file_name),
                    fallback: ss::Color::BLACK,
                },
                _ => match &m.bytes {
                    Some(bytes) => ss::Background::Image {
                        image: ss::ImageData {
                            name: m.file_name.clone(),
                            bytes: bytes.clone(),
                        },
                        fit: ss::ImageFit::Cover,
                    },
                    None => {
                        rep.approximated(
                            src,
                            "background",
                            format!(
                                "'{}' is missing, so the slide has a black background",
                                m.file_name
                            ),
                        );
                        ss::Background::default()
                    }
                },
            }
        }
    }
}

fn slide(
    p: &Presentation,
    g: &ir::Group,
    s: &ir::Slide,
    id: String,
    rep: &mut ImportReport,
) -> ss::Slide {
    let src = p.source.as_str();
    let mut out = ss::Slide::new(id);
    out.label = s.label.clone();
    out.group = g.name.clone();
    out.notes = s.notes.clone();
    out.background = background(p, &s.background, src, rep);
    if let Some(t) = &s.transition {
        out.transition = ss::SlideTransition {
            kind: match t.name.as_str() {
                "fade" => ss::TransitionKind::Fade,
                "push" => ss::TransitionKind::Push,
                "wipe" => ss::TransitionKind::Wipe,
                _ => ss::TransitionKind::Cut,
            },
            ms: t.ms,
        };
    }
    for e in &s.elements {
        match e {
            IrEl::Text(t) => {
                let paragraphs: Vec<ss::Paragraph> = t
                    .paragraphs
                    .iter()
                    .map(|p| ss::Paragraph {
                        align: halign(p.align),
                        runs: p
                            .runs
                            .iter()
                            .map(|r| ss::Run {
                                text: r.text.clone(),
                                size: r.size,
                                bold: r.bold,
                                italic: r.italic,
                                underline: r.underline,
                                color: col(r.color),
                                font: r.font.clone(),
                                outline: None,
                                shadow: None,
                            })
                            .collect(),
                        ..Default::default()
                    })
                    .collect();
                let mut tb = ss::TextBox::new(rect(t.rect), paragraphs);
                tb.halign = halign(t.paragraphs.first().and_then(|p| p.align))
                    .unwrap_or(ss::HAlign::Center);
                tb.valign = match t.valign {
                    ir::VAlign::Top => ss::VAlign::Top,
                    ir::VAlign::Middle => ss::VAlign::Middle,
                    ir::VAlign::Bottom => ss::VAlign::Bottom,
                };
                tb.autofit = match t.autofit {
                    ir::AutoFit::None => ss::AutoFit::None,
                    ir::AutoFit::Shrink => ss::AutoFit::Shrink,
                    ir::AutoFit::Fill => ss::AutoFit::Fill,
                };
                tb.outline = t.outline.map(|o| ss::Outline {
                    color: col(o.color),
                    width: o.width,
                });
                tb.shadow = t.shadow.map(|s| ss::Shadow {
                    color: col(s.color),
                    dx: s.dx,
                    dy: s.dy,
                    blur: s.blur,
                });
                tb.line_height = t.line_height;
                tb.padding = t.padding;
                out.elements.push(ss::Element::Text(tb));
            }
            IrEl::Shape(sh) => out.elements.push(ss::Element::Shape(ss::Shape {
                kind: match sh.kind {
                    ir::ShapeKind::Rect => ss::ShapeKind::Rect,
                    ir::ShapeKind::RoundRect => ss::ShapeKind::RoundRect,
                    ir::ShapeKind::Ellipse => ss::ShapeKind::Ellipse,
                    ir::ShapeKind::Triangle => ss::ShapeKind::Triangle,
                },
                rect: rect(sh.rect),
                fill: sh.fill.map(col),
                stroke: sh.stroke.map(|(c, w)| (col(c), w)),
                radius: sh.radius,
                text: None,
            })),
            IrEl::Picture(pic) => {
                let m = p.media.get(pic.media);
                match m.and_then(|m| m.bytes.as_ref().map(|b| (m, b))) {
                    Some((m, bytes)) => out.elements.push(ss::Element::Picture(ss::Picture {
                        rect: rect(pic.rect),
                        image: ss::ImageData {
                            name: m.file_name.clone(),
                            bytes: bytes.clone(),
                        },
                        fit: ss::ImageFit::Stretch,
                        opacity: pic.opacity,
                        crop: None,
                    })),
                    None => rep.approximated(
                        src,
                        "pictures",
                        "a picture element was left out because its file is missing",
                    ),
                }
            }
        }
    }
    out
}

fn unique_id(taken: &mut Vec<String>, base: &str, fallback: usize) -> String {
    let base = if base.is_empty() {
        format!("slide-{fallback}")
    } else {
        base.to_owned()
    };
    let mut id = base.clone();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}#{n}");
        n += 1;
    }
    taken.push(id.clone());
    id
}

/// The slide model's own report entries for one presentation, from the importer's report.
fn deck_report(p: &Presentation, rep: &ImportReport) -> Vec<ss::ReportItem> {
    let name = p
        .source
        .split_once(':')
        .map_or(p.source.as_str(), |(_, n)| n);
    rep.items
        .iter()
        .filter(|i| i.source == name)
        .map(|i| ss::ReportItem {
            status: match i.severity {
                Severity::Preserved => ss::ReportStatus::Preserved,
                Severity::Approximated => ss::ReportStatus::Approximated,
                _ => ss::ReportStatus::Dropped,
            },
            area: i.area.clone(),
            detail: if i.count > 1 {
                format!("{} (x{})", i.detail, i.count)
            } else {
                i.detail.clone()
            },
        })
        .collect()
}

fn describe(p: &Presentation) -> String {
    match p.source.split(':').next().unwrap_or("") {
        "pro6" => "Imported from ProPresenter 6".into(),
        _ => "Imported from ProPresenter 7".into(),
    }
}

/// Every slide in file order, each tagged with its group name.
pub fn deck(p: &Presentation, rep: &mut ImportReport) -> ss::Deck {
    let mut ids = Vec::new();
    let mut slides = Vec::new();
    for g in &p.groups {
        for s in &g.slides {
            let id = unique_id(&mut ids, &s.id, slides.len());
            slides.push(slide(p, g, s, id, rep));
        }
    }
    ss::Deck {
        id: if p.id.is_empty() {
            p.name.clone()
        } else {
            p.id.clone()
        },
        title: p.name.clone(),
        aspect: if p.aspect > 0.1 { p.aspect } else { 16.0 / 9.0 },
        slides,
        origin: describe(p),
        warnings: Vec::new(),
        report: deck_report(p, rep),
        ..Default::default()
    }
}

/// The deck with its slides in the order of arrangement `index` (`None` means the selected one, or
/// file order when the presentation has none). A repeated group repeats its slides with fresh ids.
pub fn arranged_deck(p: &Presentation, index: Option<usize>, rep: &mut ImportReport) -> ss::Deck {
    let arr = index
        .and_then(|i| p.arrangements.get(i))
        .or_else(|| {
            p.selected_arrangement
                .as_ref()
                .and_then(|id| p.arrangements.iter().find(|a| &a.id == id))
        })
        .or_else(|| p.arrangements.first());
    let Some(a) = arr.filter(|a| !a.group_ids.is_empty()) else {
        return deck(p, rep);
    };
    let mut ids = Vec::new();
    let mut slides = Vec::new();
    for gid in &a.group_ids {
        let Some(g) = p.groups.iter().find(|g| &g.id == gid) else {
            continue;
        };
        for s in &g.slides {
            let id = unique_id(&mut ids, &s.id, slides.len());
            slides.push(slide(p, g, s, id, rep));
        }
    }
    ss::Deck {
        id: if p.id.is_empty() {
            p.name.clone()
        } else {
            p.id.clone()
        },
        title: format!("{} ({})", p.name, a.name),
        aspect: if p.aspect > 0.1 { p.aspect } else { 16.0 / 9.0 },
        slides,
        origin: describe(p),
        warnings: Vec::new(),
        report: deck_report(p, rep),
        ..Default::default()
    }
}

fn slide_lines(s: &ir::Slide) -> Vec<String> {
    s.elements
        .iter()
        .find_map(|e| match e {
            IrEl::Text(t) => Some(
                t.paragraphs
                    .iter()
                    .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                    .filter(|l| !l.trim().is_empty())
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

/// A lyrics song (sections, arrangement, CCLI data) when the presentation has text in every group.
/// The deck keeps the formatting; the song is for the song library and for restyling.
pub fn song(p: &Presentation) -> Option<ss::Song> {
    if p.groups.is_empty()
        || p.groups
            .iter()
            .all(|g| g.slides.iter().all(|s| slide_lines(s).is_empty()))
    {
        return None;
    }
    let mut keys: Vec<(String, String)> = Vec::new(); // (group id, key)
    let mut sections = Vec::new();
    for g in &p.groups {
        let lower = g.name.to_lowercase();
        let base = if lower.starts_with("verse") {
            "v"
        } else if lower.starts_with("chorus") {
            "c"
        } else if lower.starts_with("bridge") {
            "b"
        } else if lower.starts_with("intro") {
            "i"
        } else if lower.starts_with("tag")
            || lower.starts_with("outro")
            || lower.starts_with("ending")
        {
            "e"
        } else if lower.starts_with("pre") {
            "p"
        } else {
            "x"
        };
        let mut n = 1;
        let mut key = format!("{base}{n}");
        while keys.iter().any(|(_, k)| *k == key) {
            n += 1;
            key = format!("{base}{n}");
        }
        keys.push((g.id.clone(), key.clone()));
        let parts: Vec<Vec<String>> = g
            .slides
            .iter()
            .map(slide_lines)
            .filter(|l| !l.is_empty())
            .collect();
        sections.push(ss::Section {
            key,
            name: g.name.clone(),
            parts,
        });
    }
    let arr = p
        .selected_arrangement
        .as_ref()
        .and_then(|id| p.arrangements.iter().find(|a| &a.id == id))
        .or_else(|| p.arrangements.first());
    let arrangement = arr
        .map(|a| {
            a.group_ids
                .iter()
                .filter_map(|gid| keys.iter().find(|(g, _)| g == gid).map(|(_, k)| k.clone()))
                .collect()
        })
        .unwrap_or_default();
    let c = &p.ccli;
    let title = if c.title.is_empty() {
        p.name.clone()
    } else {
        c.title.clone()
    };
    let mut copyright = c.publisher.clone();
    if c.copyright_year > 0 {
        copyright = format!("{} {}", c.copyright_year, copyright)
            .trim()
            .to_owned();
    }
    Some(ss::Song {
        id: if p.id.is_empty() {
            p.name.clone()
        } else {
            p.id.clone()
        },
        title,
        authors: [c.author.clone()]
            .into_iter()
            .filter(|a| !a.is_empty())
            .collect(),
        ccli_number: Some(c.song_number.clone()).filter(|n| !n.is_empty()),
        copyright,
        sections,
        arrangement,
        key: p.music_key.clone(),
    })
}
