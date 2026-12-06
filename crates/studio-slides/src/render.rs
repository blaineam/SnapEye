//! The layout and text engine: turns a [`Slide`] into a [`Frame`] deterministically. The same
//! slide at the same size gives the same pixels on every platform (golden tests compare with a
//! small tolerance for floating-point differences between CPUs).

use std::sync::OnceLock;

use fontdue::{Font, FontSettings};

use crate::frame::Frame;
use crate::model::*;

const REGULAR: &[u8] = include_bytes!("../assets/NotoSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../assets/NotoSans-Bold.ttf");

/// The built-in font's family name; requests for anything else are reported as substituted.
pub const BUILTIN_FAMILY: &str = "Noto Sans";

struct Fonts {
    regular: Font,
    bold: Font,
}

fn fonts() -> &'static Fonts {
    static F: OnceLock<Fonts> = OnceLock::new();
    F.get_or_init(|| Fonts {
        regular: Font::from_bytes(REGULAR, FontSettings::default()).expect("bundled font"),
        bold: Font::from_bytes(BOLD, FontSettings::default()).expect("bundled font"),
    })
}

/// What happened while rendering that the user should know about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderReport {
    /// Requested font families that were not available and drawn in the built-in font.
    pub substituted_fonts: Vec<String>,
    /// Text boxes whose text did not fit even at the smallest size.
    pub overflowed: usize,
    /// The scale autofit chose for each text box, in drawing order.
    pub fit_scales: Vec<f32>,
}

#[derive(Clone)]
struct Word {
    /// Each glyph with its own style, so a word can span runs ("Hal" + bold "le" + "lujah").
    chars: Vec<(char, usize)>,
    space_after: bool,
}

struct StyleTable<'a> {
    runs: Vec<&'a Run>,
}

struct GlyphPos {
    ch: char,
    x: f32,
    px: f32,
    run: usize,
}

struct Line {
    glyphs: Vec<GlyphPos>,
    width: f32,
    ascent: f32,
    height: f32,
    align: HAlign,
    underline: Vec<(f32, f32, usize)>,
}

/// Fonts a deck brought with it, registered process-wide (deduplicated by content) so every render
/// of the same deck draws the same. Faces are leaked once each: a deck's fonts live as long as the app.
struct Registered {
    family: String,
    bold: bool,
    hash: u64,
    font: &'static Font,
}
static REGISTRY: std::sync::RwLock<Vec<Registered>> = std::sync::RwLock::new(Vec::new());
static ANY_REGISTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x100000001b3)
    })
}

/// Make a deck's embedded fonts available to the renderer. Returns how many faces were usable;
/// unparsable data is skipped. Registering the same bytes again changes nothing.
pub fn register_fonts(fonts: &[crate::model::EmbeddedFont]) -> usize {
    let mut ok = 0;
    for f in fonts {
        let hash = fnv(&f.data);
        let mut reg = REGISTRY.write().unwrap_or_else(|e| e.into_inner());
        if reg
            .iter()
            .any(|r| r.hash == hash && r.family.eq_ignore_ascii_case(&f.family) && r.bold == f.bold)
        {
            ok += 1;
            continue;
        }
        if let Ok(font) = Font::from_bytes(f.data.as_slice(), FontSettings::default()) {
            reg.push(Registered {
                family: f.family.clone(),
                bold: f.bold,
                hash,
                font: Box::leak(Box::new(font)),
            });
            ANY_REGISTERED.store(true, std::sync::atomic::Ordering::Release);
            ok += 1;
        }
    }
    ok
}

/// Is this family drawn as itself (built in, or registered from a deck)?
pub fn font_available(family: &str) -> bool {
    family.eq_ignore_ascii_case(BUILTIN_FAMILY)
        || REGISTRY
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|r| r.family.eq_ignore_ascii_case(family))
}

fn registered(family: &str, bold: bool) -> Option<&'static Font> {
    let reg = REGISTRY.read().unwrap_or_else(|e| e.into_inner());
    reg.iter()
        .find(|r| r.bold == bold && r.family.eq_ignore_ascii_case(family))
        .or_else(|| reg.iter().find(|r| r.family.eq_ignore_ascii_case(family)))
        .map(|r| r.font)
}

fn font_for(run: &Run) -> &'static Font {
    if ANY_REGISTERED.load(std::sync::atomic::Ordering::Acquire) {
        if let Some(f) = run.font.as_deref().and_then(|f| registered(f, run.bold)) {
            return f;
        }
    }
    if run.bold {
        &fonts().bold
    } else {
        &fonts().regular
    }
}

/// The font that draws this letter of a run: the run's own, then the bundled Noto Sans, then the
/// platform's (Chinese, Japanese, Korean and others), the same chain titles use.
fn face_for(run: &Run, ch: char) -> &'static Font {
    let own = font_for(run);
    if ch.is_ascii() || own.lookup_glyph_index(ch) != 0 {
        return own;
    }
    let builtin = if run.bold {
        &fonts().bold
    } else {
        &fonts().regular
    };
    if builtin.lookup_glyph_index(ch) != 0 {
        return builtin;
    }
    studio_sysfont::glyph_font(ch).unwrap_or(own)
}

fn advance(run: &Run, ch: char, px: f32) -> f32 {
    face_for(run, ch).metrics(ch, px).advance_width
}

/// Chinese characters, Japanese kana and full-width forms: lines break between them without a space.
/// (Korean is written with spaces and wraps at them.)
fn wide(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        | 0xFF00..=0xFF60 | 0x20000..=0x3FFFF)
}

/// May a line end between `a` and `b`? Closing marks never start a line, opening ones never end one.
fn may_break(a: char, b: char) -> bool {
    const NEVER_FIRST: &str =
        "、。，．・：；？！）〕］｝〉》」』】ー々ぁぃぅぇぉっゃゅょァィゥェォッャュョ,.:;?!)]}”’%";
    const NEVER_LAST: &str = "（〔［｛〈《「『【([{“‘";
    (wide(a) || wide(b)) && !NEVER_FIRST.contains(b) && !NEVER_LAST.contains(a)
}

/// One paragraph ready for layout.
struct ParaLayout {
    words: Vec<Word>,
    align: HAlign,
    bullet: bool,
    level: u8,
    line: f32,
    before: f32,
    after: f32,
}

/// Space before pushes the first line's baseline down; space after lengthens the last line.
fn space_paragraph(lines: &mut [Line], start: usize, before: f32, after: f32) {
    if start >= lines.len() {
        return;
    }
    if before > 0.0 {
        lines[start].ascent += before;
        lines[start].height += before;
    }
    if after > 0.0 {
        if let Some(l) = lines.last_mut() {
            l.height += after;
        }
    }
}

/// Lay a text box's paragraphs out at a scale. Returns lines and total height, in pixels.
fn layout_at(
    tb: &TextBox,
    styles: &StyleTable,
    para_words: &[ParaLayout],
    scale: f32,
    slide_h: f32,
    slide_w: f32,
    box_w: f32,
) -> (Vec<Line>, f32, bool) {
    let mut lines: Vec<Line> = Vec::new();
    let mut too_wide = false;
    for pl in para_words {
        let (words, palign, bullet, level) = (&pl.words, &pl.align, &pl.bullet, &pl.level);
        let lh = tb.line_height * pl.line;
        let para_start = lines.len();
        let before = pl.before * slide_h * scale;
        let after = pl.after * slide_h * scale;
        let indent = *level as f32 * 0.03 * slide_w + if *bullet { 0.02 * slide_w } else { 0.0 };
        let avail = (box_w - indent).max(1.0);
        let mut cur: Vec<(char, usize, f32)> = Vec::new(); // char, run, x
        let mut cur_w = 0.0f32;
        let mut first_in_para = true;
        let flush = |cur: &mut Vec<(char, usize, f32)>,
                     cur_w: &mut f32,
                     lines: &mut Vec<Line>,
                     first: &mut bool| {
            let mut asc = 0.0f32;
            let mut h = 0.0f32;
            let mut glyphs = Vec::new();
            let mut ul: Vec<(f32, f32, usize)> = Vec::new();
            for &(ch, run, x) in cur.iter() {
                let r = styles.runs[run];
                let px = r.size * slide_h * scale;
                let lm = face_for(r, ch).horizontal_line_metrics(px);
                let (a, d) = lm
                    .map(|m| (m.ascent, -m.descent))
                    .unwrap_or((px * 0.9, px * 0.25));
                asc = asc.max(a);
                h = h.max((a + d) * lh);
                glyphs.push(GlyphPos { ch, x, px, run });
                if r.underline {
                    let adv = advance(r, ch, px);
                    match ul.last_mut() {
                        Some(last) if last.2 == run && (last.1 - x).abs() < 0.5 => last.1 = x + adv,
                        _ => ul.push((x, x + adv, run)),
                    }
                }
            }
            if cur.is_empty() {
                // An empty paragraph still takes a line of the first run's size.
                let r = styles.runs.first().copied();
                let px = r.map(|r| r.size).unwrap_or(0.06) * slide_h * scale;
                h = px * lh;
                asc = px * 0.9;
            }
            let ind = indent;
            let a = *palign;
            let w = *cur_w;
            lines.push(Line {
                glyphs,
                width: w + ind,
                ascent: asc,
                height: h,
                align: a,
                underline: ul,
            });
            // bullets: a leading glyph is added by the caller via x offsets; mark indent in glyph x
            if let Some(l) = lines.last_mut() {
                for g in &mut l.glyphs {
                    g.x += ind;
                }
                for u in &mut l.underline {
                    u.0 += ind;
                    u.1 += ind;
                }
            }
            if *first && *bullet {
                // draw a bullet dot in front of the first line
                let run = cur.first().map(|c| c.1).unwrap_or(0);
                let l = lines.last_mut().expect("line");
                let px = l.glyphs.first().map(|g| g.px).unwrap_or(20.0);
                l.glyphs.insert(
                    0,
                    GlyphPos {
                        ch: '\u{2022}',
                        x: ind - 0.02 * slide_w,
                        px,
                        run,
                    },
                );
            }
            *first = false;
            cur.clear();
            *cur_w = 0.0;
        };
        if words.is_empty() {
            flush(&mut cur, &mut cur_w, &mut lines, &mut first_in_para);
            space_paragraph(&mut lines, para_start, before, after);
            continue;
        }
        for w in words {
            let mut ww = 0.0f32;
            for &(ch, run) in &w.chars {
                let r = styles.runs[run];
                ww += advance(r, ch, r.size * slide_h * scale);
            }
            let sp = w
                .chars
                .last()
                .map(|&(_, run)| {
                    let r = styles.runs[run];
                    advance(r, ' ', r.size * slide_h * scale)
                })
                .unwrap_or(0.0);
            if !cur.is_empty() && cur_w + ww > avail + 0.01 {
                // drop trailing space from width
                flush(&mut cur, &mut cur_w, &mut lines, &mut first_in_para);
            }
            if ww > avail {
                too_wide = true;
            }
            let mut x = cur_w;
            let mut prev: Option<(char, usize)> = None;
            for &(ch, run) in &w.chars {
                let r = styles.runs[run];
                let px = r.size * slide_h * scale;
                if let Some((pc, pr)) = prev {
                    if pr == run && std::ptr::eq(face_for(r, pc), face_for(r, ch)) {
                        if let Some(k) = face_for(r, ch).horizontal_kern(pc, ch, px) {
                            x += k;
                        }
                    }
                }
                cur.push((ch, run, x));
                x += advance(r, ch, px);
                prev = Some((ch, run));
            }
            cur_w = x;
            if w.space_after {
                cur_w += sp;
            }
        }
        // the trailing space of the last word must not count in the line width
        if let Some(last) = words.last() {
            if last.space_after {
                if let Some(&(_, run)) = last.chars.last() {
                    let r = styles.runs[run];
                    cur_w -= advance(r, ' ', r.size * slide_h * scale);
                }
            }
        }
        flush(&mut cur, &mut cur_w, &mut lines, &mut first_in_para);
        space_paragraph(&mut lines, para_start, before, after);
    }
    let total: f32 = lines.iter().map(|l| l.height).sum();
    (lines, total, too_wide)
}

fn split_words(p: &Paragraph, styles_idx: &mut Vec<Run>) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut cur = Word {
        chars: Vec::new(),
        space_after: false,
    };
    for r in &p.runs {
        let idx = styles_idx.len();
        styles_idx.push(Run {
            text: String::new(),
            ..r.clone()
        });
        for ch in r.text.chars() {
            if ch == '\n' {
                // a soft line break inside a paragraph is handled by the caller splitting paragraphs
                continue;
            }
            if ch == ' ' || ch == '\t' {
                if !cur.chars.is_empty() {
                    cur.space_after = true;
                    words.push(std::mem::replace(
                        &mut cur,
                        Word {
                            chars: Vec::new(),
                            space_after: false,
                        },
                    ));
                }
            } else {
                if cur.chars.last().is_some_and(|&(p, _)| may_break(p, ch)) {
                    words.push(std::mem::replace(
                        &mut cur,
                        Word {
                            chars: Vec::new(),
                            space_after: false,
                        },
                    ));
                }
                cur.chars.push((ch, idx));
            }
        }
    }
    if !cur.chars.is_empty() {
        words.push(cur);
    }
    words
}

/// Split paragraphs on embedded newlines so each line break becomes its own paragraph.
fn normalise(tb: &TextBox) -> Vec<Paragraph> {
    let mut out = Vec::new();
    for p in &tb.paragraphs {
        let mut cur = Paragraph {
            runs: Vec::new(),
            ..p.clone()
        };
        for r in &p.runs {
            let mut parts = r.text.split('\n');
            if let Some(first) = parts.next() {
                cur.runs.push(Run {
                    text: first.into(),
                    ..r.clone()
                });
            }
            for rest in parts {
                out.push(std::mem::replace(
                    &mut cur,
                    Paragraph {
                        runs: Vec::new(),
                        bullet: false,
                        ..p.clone()
                    },
                ));
                cur.runs.push(Run {
                    text: rest.into(),
                    ..r.clone()
                });
            }
        }
        out.push(cur);
    }
    out
}

fn mask_blur(mask: &mut [f32], w: usize, h: usize, r: usize) {
    if r == 0 {
        return;
    }
    let mut tmp = vec![0.0f32; mask.len()];
    let k = (2 * r + 1) as f32;
    for y in 0..h {
        let mut acc = 0.0;
        for x in 0..=r.min(w - 1) {
            acc += mask[y * w + x];
        }
        for x in 0..w {
            tmp[y * w + x] = acc / k;
            let add = x + r + 1;
            if add < w {
                acc += mask[y * w + add];
            }
            if x >= r {
                acc -= mask[y * w + x - r];
            }
        }
    }
    for x in 0..w {
        let mut acc = 0.0;
        for y in 0..=r.min(h - 1) {
            acc += tmp[y * w + x];
        }
        for y in 0..h {
            mask[y * w + x] = acc / k;
            let add = y + r + 1;
            if add < h {
                acc += tmp[add * w + x];
            }
            if y >= r {
                acc -= tmp[(y - r) * w + x];
            }
        }
    }
}

fn draw_text_box(frame: &mut Frame, tb: &TextBox, report: &mut RenderReport) {
    let (fw, fh) = (frame.width as f32, frame.height as f32);
    let bx = tb.rect.x * fw;
    let by = tb.rect.y * fh;
    let bw = tb.rect.w * fw;
    let bh = tb.rect.h * fh;
    let pad = tb.padding * bw;
    let (ix, iy, iw, ih) = (
        bx + pad,
        by + pad,
        (bw - 2.0 * pad).max(1.0),
        (bh - 2.0 * pad).max(1.0),
    );

    let paras = normalise(tb);
    let mut run_store: Vec<Run> = Vec::new();
    let mut pw: Vec<ParaLayout> = Vec::new();
    for p in &paras {
        let words = split_words(p, &mut run_store);
        pw.push(ParaLayout {
            words,
            align: p.align.unwrap_or(tb.halign),
            bullet: p.bullet,
            level: p.level,
            line: p.line_spacing.max(0.1),
            before: p.space_before,
            after: p.space_after,
        });
    }
    // the alignment Option is folded into the tuple; Line.align uses palign.unwrap_or, so wrap it
    let pw2: Vec<ParaLayout> = pw;
    for r in &run_store {
        if let Some(f) = &r.font {
            if !font_available(f)
                && !report
                    .substituted_fonts
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(f))
            {
                report.substituted_fonts.push(f.clone());
            }
        }
    }
    let styles = StyleTable {
        runs: run_store.iter().collect(),
    };
    if styles.runs.is_empty() {
        return;
    }
    // wrap Option<HAlign> semantics: layout_at expects Option, so adapt
    let para_words: Vec<ParaLayout> = pw2;

    let fits = |scale: f32| {
        let (lines, total, wide) = layout_at_adapt(tb, &styles, &para_words, scale, fh, fw, iw);
        (lines, total <= ih && !wide, total)
    };
    let mut scale = 1.0f32;
    match tb.autofit {
        AutoFit::None => {}
        AutoFit::Shrink | AutoFit::Fill => {
            let (mut lo, mut hi) = (
                0.05f32,
                if tb.autofit == AutoFit::Fill {
                    6.0
                } else {
                    1.0
                },
            );
            if tb.autofit == AutoFit::Shrink && fits(1.0).1 {
                lo = 1.0;
                hi = 1.0;
            }
            for _ in 0..14 {
                if (hi - lo).abs() < 0.002 {
                    break;
                }
                let mid = (lo + hi) / 2.0;
                if fits(mid).1 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            scale = lo;
        }
    }
    let (lines, ok, total) = fits(scale);
    if !ok && tb.autofit != AutoFit::None {
        report.overflowed += 1;
    }
    report.fit_scales.push(scale);

    let mut y = match tb.valign {
        VAlign::Top => iy,
        VAlign::Middle => iy + (ih - total) / 2.0,
        VAlign::Bottom => iy + ih - total,
    };
    let mut placed: Vec<(f32, f32, &Line)> = Vec::new(); // line origin x, baseline y
    for l in &lines {
        let x0 = match l.align {
            HAlign::Left => ix,
            HAlign::Center => ix + (iw - l.width) / 2.0,
            HAlign::Right => ix + iw - l.width,
        };
        placed.push((x0, y + l.ascent + (l.height - l.ascent * 1.0) * 0.0, l));
        y += l.height;
    }

    // Build the coverage layers: one pass per decoration, then the fill.
    let (w, h) = (frame.width as usize, frame.height as usize);
    let blit = |mask: &mut [f32], dx: f32, dy: f32, only: &dyn Fn(&Run) -> bool| {
        for (x0, base, l) in &placed {
            for g in &l.glyphs {
                let r = styles.runs[g.run];
                if r.color.3 == 0 || !only(r) {
                    continue;
                }
                let (m, bmp) = face_for(r, g.ch).rasterize(g.ch, g.px);
                if m.width == 0 {
                    continue;
                }
                let gx = (x0 + g.x + dx).round() as i32 + m.xmin;
                let gy = (base + dy).round() as i32 - m.height as i32 - m.ymin;
                for row in 0..m.height {
                    let shear = if r.italic {
                        ((m.height - row) as f32 * 0.2) as i32
                    } else {
                        0
                    };
                    for col in 0..m.width {
                        let c = bmp[row * m.width + col] as f32 / 255.0;
                        if c == 0.0 {
                            continue;
                        }
                        let px = gx + col as i32 + shear;
                        let py = gy + row as i32;
                        if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                            continue;
                        }
                        let i = py as usize * w + px as usize;
                        mask[i] = mask[i].max(c);
                    }
                }
            }
        }
    };
    let composite = |frame: &mut Frame, mask: &[f32], c: Color| {
        for (i, &m) in mask.iter().enumerate() {
            if m > 0.0 {
                frame.blend((i % w) as i32, (i / w) as i32, c, m);
            }
        }
    };
    // each distinct shadow and outline is its own pass over the runs that have it (a run's own, else the box's)
    let mut shadows: Vec<Shadow> = Vec::new();
    let mut outlines: Vec<Outline> = Vec::new();
    for r in &styles.runs {
        if let Some(s) = r.shadow.or(tb.shadow) {
            if !shadows.contains(&s) {
                shadows.push(s);
            }
        }
        if let Some(o) = r.outline.or(tb.outline) {
            if !outlines.contains(&o) {
                outlines.push(o);
            }
        }
    }
    for s in shadows {
        let mut mask = vec![0.0f32; w * h];
        blit(&mut mask, s.dx * fh, s.dy * fh, &|r: &Run| {
            r.shadow.or(tb.shadow) == Some(s)
        });
        mask_blur(&mut mask, w, h, (s.blur * fh).round() as usize);
        composite(frame, &mask, s.color);
    }
    for o in outlines {
        let rad = (o.width * fh).max(1.0);
        let mut mask = vec![0.0f32; w * h];
        for k in 0..16 {
            let a = k as f32 * std::f32::consts::TAU / 16.0;
            blit(&mut mask, a.cos() * rad, a.sin() * rad, &|r: &Run| {
                r.outline.or(tb.outline) == Some(o)
            });
        }
        composite(frame, &mask, o.color);
    }
    // Fill: each run has its own colour, so draw run by run.
    let mut by_run: Vec<usize> = Vec::new();
    for (_, _, l) in &placed {
        for g in &l.glyphs {
            if !by_run.contains(&g.run) {
                by_run.push(g.run);
            }
        }
    }
    for run in by_run {
        let mut mask = vec![0.0f32; w * h];
        for (x0, base, l) in &placed {
            for g in l.glyphs.iter().filter(|g| g.run == run) {
                let r = styles.runs[g.run];
                let (m, bmp) = face_for(r, g.ch).rasterize(g.ch, g.px);
                if m.width == 0 {
                    continue;
                }
                let gx = (x0 + g.x).round() as i32 + m.xmin;
                let gy = base.round() as i32 - m.height as i32 - m.ymin;
                for row in 0..m.height {
                    let shear = if r.italic {
                        ((m.height - row) as f32 * 0.2) as i32
                    } else {
                        0
                    };
                    for col in 0..m.width {
                        let c = bmp[row * m.width + col] as f32 / 255.0;
                        let px = gx + col as i32 + shear;
                        let py = gy + row as i32;
                        if c > 0.0 && px >= 0 && py >= 0 && px < w as i32 && py < h as i32 {
                            let i = py as usize * w + px as usize;
                            mask[i] = mask[i].max(c);
                        }
                    }
                }
            }
            for &(a, b, r) in l.underline.iter().filter(|u| u.2 == run) {
                let px = styles.runs[r].size * fh * scale;
                let t = (px * 0.06).max(1.0).round() as i32;
                let uy = base.round() as i32 + (px * 0.1).round() as i32;
                for yy in uy..uy + t {
                    for xx in (x0 + a).round() as i32..(x0 + b).round() as i32 {
                        if xx >= 0 && yy >= 0 && xx < w as i32 && yy < h as i32 {
                            mask[yy as usize * w + xx as usize] = 1.0;
                        }
                    }
                }
            }
        }
        composite(frame, &mask, styles.runs[run].color);
    }
}

// layout_at takes paragraph alignment as a plain HAlign (already resolved against the box).
fn layout_at_adapt(
    tb: &TextBox,
    styles: &StyleTable,
    para_words: &[ParaLayout],
    scale: f32,
    fh: f32,
    fw: f32,
    iw: f32,
) -> (Vec<Line>, f32, bool) {
    layout_at(tb, styles, para_words, scale, fh, fw, iw)
}

fn sdf_shape(kind: ShapeKind, rect: (f32, f32, f32, f32), radius: f32, px: f32, py: f32) -> f32 {
    let (x, y, w, h) = rect;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let (qx, qy) = (px - cx, py - cy);
    match kind {
        ShapeKind::Rect => {
            let dx = qx.abs() - w / 2.0;
            let dy = qy.abs() - h / 2.0;
            dx.max(dy)
        }
        ShapeKind::RoundRect => {
            let r = radius * w.min(h);
            let dx = qx.abs() - (w / 2.0 - r);
            let dy = qy.abs() - (h / 2.0 - r);
            (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - r
        }
        ShapeKind::Ellipse => {
            let (a, b) = (w / 2.0, h / 2.0);
            let k = ((qx / a).powi(2) + (qy / b).powi(2)).sqrt();
            (k - 1.0) * a.min(b)
        }
        ShapeKind::Triangle => {
            // apex top centre, base along the bottom
            let (ax, ay) = (cx, y);
            let (bx, by_) = (x, y + h);
            let (ccx, ccy) = (x + w, y + h);
            let edge = |x0: f32, y0: f32, x1: f32, y1: f32| {
                let (ex, ey) = (x1 - x0, y1 - y0);
                let len = (ex * ex + ey * ey).sqrt();
                ((px - x0) * ey - (py - y0) * ex) / len
            };
            edge(ax, ay, ccx, ccy)
                .max(edge(ccx, ccy, bx, by_))
                .max(edge(bx, by_, ax, ay))
        }
        ShapeKind::Quad(q) => {
            let p = |i: usize| (x + q[2 * i] * w, y + q[2 * i + 1] * h);
            let mut d = f32::MIN;
            for i in 0..4 {
                let (a, b) = (p(i), p((i + 1) % 4));
                let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                let len = (ex * ex + ey * ey).sqrt();
                if len < 1e-4 {
                    continue; // two corners coincide: a triangle
                }
                d = d.max(((px - a.0) * ey - (py - a.1) * ex) / len);
            }
            d
        }
        ShapeKind::Wedge { start, end } => {
            let r = (w.min(h)) / 2.0;
            let circle = (qx * qx + qy * qy).sqrt() - r;
            let ang = qx.atan2(-qy).to_degrees().rem_euclid(360.0);
            let (s0, s1) = (
                start.rem_euclid(360.0),
                end - start + start.rem_euclid(360.0),
            );
            let inside = (ang >= s0 && ang <= s1) || (ang + 360.0 >= s0 && ang + 360.0 <= s1);
            let ray = |deg: f32| {
                let (dx, dy) = (deg.to_radians().sin() * r, -deg.to_radians().cos() * r);
                let l2 = (dx * dx + dy * dy).max(1e-6);
                let t = ((qx * dx + qy * dy) / l2).clamp(0.0, 1.0);
                ((qx - t * dx).powi(2) + (qy - t * dy).powi(2)).sqrt()
            };
            let e = ray(start).min(ray(end));
            circle.max(if inside { -e } else { e })
        }
        ShapeKind::Line | ShapeKind::LineUp => {
            // a diagonal; distance to the segment
            let (x0, y0, x1, y1) = if kind == ShapeKind::LineUp {
                (x, y + h, x + w, y)
            } else {
                (x, y, x + w, y + h)
            };
            let (dx, dy) = (x1 - x0, y1 - y0);
            let l2 = (dx * dx + dy * dy).max(1e-6);
            let t = (((px - x0) * dx + (py - y0) * dy) / l2).clamp(0.0, 1.0);
            let (qx, qy) = (x0 + t * dx, y0 + t * dy);
            ((px - qx).powi(2) + (py - qy).powi(2)).sqrt()
        }
    }
}

fn draw_shape(frame: &mut Frame, s: &Shape, report: &mut RenderReport) {
    let (fw, fh) = (frame.width as f32, frame.height as f32);
    let r = (s.rect.x * fw, s.rect.y * fh, s.rect.w * fw, s.rect.h * fh);
    let x0 = (r.0 - 2.0).floor().max(0.0) as i32;
    let y0 = (r.1 - 2.0).floor().max(0.0) as i32;
    let x1 = ((r.0 + r.2 + 2.0).ceil() as i32).min(frame.width as i32);
    let y1 = ((r.1 + r.3 + 2.0).ceil() as i32).min(frame.height as i32);
    let stroke_w = s.stroke.map(|(_, w)| (w * fh).max(1.0)).unwrap_or(0.0);
    for y in y0..y1 {
        for x in x0..x1 {
            let d = sdf_shape(s.kind, r, s.radius, x as f32 + 0.5, y as f32 + 0.5);
            if matches!(s.kind, ShapeKind::Line | ShapeKind::LineUp) {
                if let Some((c, _)) = s.stroke {
                    frame.blend(x, y, c, (0.5 + stroke_w / 2.0 - d).clamp(0.0, 1.0));
                }
                continue;
            }
            if let Some(c) = s.fill {
                frame.blend(x, y, c, (0.5 - d).clamp(0.0, 1.0));
            }
            if let Some((c, _)) = s.stroke {
                let ring = (stroke_w / 2.0 - (d + stroke_w / 2.0).abs() + 0.5).clamp(0.0, 1.0);
                frame.blend(x, y, c, ring);
            }
        }
    }
    if let Some(t) = &s.text {
        draw_text_box(frame, t, report);
    }
}

fn draw_image(
    frame: &mut Frame,
    img: &ImageData,
    rect: Rect,
    fit: ImageFit,
    opacity: f32,
    crop: Option<Crop>,
) {
    let Ok(dec) = image::load_from_memory(&img.bytes) else {
        return;
    };
    let mut src = dec.to_rgba8();
    if let Some(c) = crop {
        let (w, h) = (src.width() as f32, src.height() as f32);
        let x0 = (c.left.clamp(0.0, 0.95) * w).round() as u32;
        let y0 = (c.top.clamp(0.0, 0.95) * h).round() as u32;
        let x1 = (w - c.right.clamp(0.0, 0.95) * w)
            .round()
            .max(x0 as f32 + 1.0) as u32;
        let y1 = (h - c.bottom.clamp(0.0, 0.95) * h)
            .round()
            .max(y0 as f32 + 1.0) as u32;
        src = image::imageops::crop_imm(
            &src,
            x0,
            y0,
            x1.min(src.width()) - x0,
            y1.min(src.height()) - y0,
        )
        .to_image();
    }
    let (fw, fh) = (frame.width as f32, frame.height as f32);
    let (bx, by, bw, bh) = (rect.x * fw, rect.y * fh, rect.w * fw, rect.h * fh);
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    let (dw, dh, crop) = match fit {
        ImageFit::Stretch => (bw, bh, None),
        ImageFit::Contain => {
            let k = (bw / sw).min(bh / sh);
            (sw * k, sh * k, None)
        }
        ImageFit::Cover => {
            let k = (bw / sw).max(bh / sh);
            (sw * k, sh * k, Some(()))
        }
    };
    let (dw_i, dh_i) = (dw.round().max(1.0) as u32, dh.round().max(1.0) as u32);
    let scaled = image::imageops::resize(&src, dw_i, dh_i, image::imageops::FilterType::Triangle);
    let ox = bx + (bw - dw) / 2.0;
    let oy = by + (bh - dh) / 2.0;
    for y in 0..dh_i {
        for x in 0..dw_i {
            let (px, py) = (ox.round() as i32 + x as i32, oy.round() as i32 + y as i32);
            if crop.is_some()
                && ((px as f32) < bx
                    || (py as f32) < by
                    || (px as f32) >= bx + bw
                    || (py as f32) >= by + bh)
            {
                continue;
            }
            let p = scaled.get_pixel(x, y).0;
            frame.blend(px, py, Color(p[0], p[1], p[2], p[3]), opacity);
        }
    }
}

fn draw_background(frame: &mut Frame, bg: &Background) {
    match bg {
        Background::Solid { color } => *frame = Frame::solid(frame.width, frame.height, *color),
        Background::Motion { fallback, .. } => {
            *frame = Frame::solid(frame.width, frame.height, *fallback)
        }
        Background::Gradient { from, to, angle } => {
            let a = angle.to_radians();
            let (dx, dy) = (a.sin(), a.cos());
            let (w, h) = (frame.width as f32, frame.height as f32);
            let span = (w * dx.abs() + h * dy.abs()).max(1.0);
            for y in 0..frame.height {
                for x in 0..frame.width {
                    let t = (((x as f32 - w / 2.0) * dx + (y as f32 - h / 2.0) * dy) / span + 0.5)
                        .clamp(0.0, 1.0);
                    let l = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
                    let i = (y as usize * frame.width as usize + x as usize) * 4;
                    frame.rgba[i..i + 4].copy_from_slice(&[
                        l(from.0, to.0),
                        l(from.1, to.1),
                        l(from.2, to.2),
                        l(from.3, to.3),
                    ]);
                }
            }
        }
        Background::Image { image, fit } => {
            *frame = Frame::solid(frame.width, frame.height, Color::BLACK);
            draw_image(frame, image, Rect::FULL, *fit, 1.0, None);
        }
    }
}

/// Render a slide at a size. The background is drawn first (use [`render_overlay`] for a
/// transparent result: text only, for lyrics over camera and the key output).
pub fn render_slide(slide: &Slide, width: u32, height: u32) -> (Frame, RenderReport) {
    let mut frame = Frame::solid(width, height, Color::BLACK);
    let mut report = RenderReport::default();
    draw_background(&mut frame, &slide.background);
    if let (Background::Motion { .. }, Some(b)) = (&slide.background, &slide.backdrop) {
        draw_backdrop(&mut frame, b);
    }
    draw_elements(&mut frame, slide, &mut report);
    (frame, report)
}

/// A motion background's current picture, scaled to cover the slide.
fn draw_backdrop(frame: &mut Frame, b: &Frame) {
    let Some(src) = image::RgbaImage::from_raw(b.width, b.height, b.rgba.clone()) else {
        return;
    };
    let (fw, fh) = (frame.width as f32, frame.height as f32);
    let k = (fw / b.width as f32).max(fh / b.height as f32);
    let (dw, dh) = (
        (b.width as f32 * k).round().max(1.0) as u32,
        (b.height as f32 * k).round().max(1.0) as u32,
    );
    let scaled = if (dw, dh) == (b.width, b.height) {
        src
    } else {
        image::imageops::resize(&src, dw, dh, image::imageops::FilterType::Triangle)
    };
    let (ox, oy) = (
        (dw as i32 - frame.width as i32) / 2,
        (dh as i32 - frame.height as i32) / 2,
    );
    for y in 0..frame.height {
        for x in 0..frame.width {
            let (sx, sy) = (x as i32 + ox, y as i32 + oy);
            if sx < 0 || sy < 0 || sx >= dw as i32 || sy >= dh as i32 {
                continue;
            }
            let p = scaled.get_pixel(sx as u32, sy as u32).0;
            frame.blend(x as i32, y as i32, Color(p[0], p[1], p[2], p[3]), 1.0);
        }
    }
}

/// Render only the slide's elements on a transparent canvas: the layer composited over camera,
/// and the source of the key/alpha output.
pub fn render_overlay(slide: &Slide, width: u32, height: u32) -> (Frame, RenderReport) {
    let mut frame = Frame::solid(width, height, Color::CLEAR);
    let mut report = RenderReport::default();
    draw_elements(&mut frame, slide, &mut report);
    (frame, report)
}

fn draw_element_with(
    frame: &mut Frame,
    e: &Element,
    text_alpha: &[(usize, usize, f32)],
    report: &mut RenderReport,
) {
    if !text_alpha.is_empty() {
        match e {
            Element::Text(t) => {
                draw_text_box(frame, &crate::anim::with_text_alpha(t, text_alpha), report);
                return;
            }
            Element::Shape(s) if s.text.is_some() => {
                let mut s2 = s.clone();
                s2.text = s
                    .text
                    .as_ref()
                    .map(|t| crate::anim::with_text_alpha(t, text_alpha));
                draw_shape(frame, &s2, report);
                return;
            }
            _ => {}
        }
    }
    match e {
        Element::Text(t) => draw_text_box(frame, t, report),
        Element::Shape(s) => draw_shape(frame, s, report),
        Element::Picture(p) => draw_image(frame, &p.image, p.rect, p.fit, p.opacity, p.crop),
    }
}

fn draw_elements(frame: &mut Frame, slide: &Slide, report: &mut RenderReport) {
    for (i, e) in slide.elements.iter().enumerate() {
        let view = slide.view.get(i).cloned().unwrap_or_default();
        if !view.visible {
            continue;
        }
        let recolored;
        let e = match view.tint {
            Some((c, a)) if a > 0.0 => {
                recolored = crate::anim::recolor(e, c, a);
                &recolored
            }
            _ => e,
        };
        if view.geometry_plain() {
            draw_element_with(frame, e, &view.text_alpha, report);
            draw_text_moves(frame, e, &view, report);
            continue;
        }
        // an element mid-animation is drawn alone on a clear layer, then moved, scaled, turned, clipped
        // and faded onto the slide
        let mut layer = Frame::solid(frame.width, frame.height, Color::CLEAR);
        draw_element_with(&mut layer, e, &view.text_alpha, report);
        composite_view(frame, &layer, e.rect(), &view);
        draw_text_moves(frame, e, &view, report);
    }
}

/// Words that are flying, wiping or zooming in: each range alone on its own layer, then moved.
fn draw_text_moves(
    frame: &mut Frame,
    e: &Element,
    view: &crate::anim::ElementView,
    report: &mut RenderReport,
) {
    for (from, to, mv) in &view.text_moves {
        let only = [(0usize, *from, 0.0f32), (*to, usize::MAX, 0.0)];
        let mut layer = Frame::solid(frame.width, frame.height, Color::CLEAR);
        draw_element_with(&mut layer, e, &only, report);
        composite_view(frame, &layer, e.rect(), mv);
    }
}

fn composite_view(frame: &mut Frame, layer: &Frame, rect: Rect, v: &crate::anim::ElementView) {
    let (w, h) = (frame.width as i32, frame.height as i32);
    let (fw, fh) = (w as f32, h as f32);
    let (cx, cy) = ((rect.x + rect.w / 2.0) * fw, (rect.y + rect.h / 2.0) * fh);
    let (dx, dy) = (v.dx * fw, v.dy * fh);
    let clip = v
        .clip
        .map(|c| (c.x * fw, c.y * fh, (c.x + c.w) * fw, (c.y + c.h) * fh));
    let (kx, ky) = (
        (v.scale * v.stretch.0).max(0.001),
        (v.scale * v.stretch.1).max(0.001),
    );
    let (sin, cos) = (-v.rotation).to_radians().sin_cos();
    for y in 0..h {
        for x in 0..w {
            // where this destination pixel comes from in the layer (inverse of scale, turn, then offset)
            let (px, py) = (x as f32 + 0.5 - dx - cx, y as f32 + 0.5 - dy - cy);
            let (rx, ry) = (px * cos - py * sin, px * sin + py * cos);
            let sx = rx / kx + cx;
            let sy = ry / ky + cy;
            if sx < 0.0 || sy < 0.0 || sx >= fw || sy >= fh {
                continue;
            }
            if let Some((x0, y0, x1, y1)) = clip {
                // a wipe clips in the element's own place (before any offset)
                if sx < x0 || sx >= x1 || sy < y0 || sy >= y1 {
                    continue;
                }
            }
            let p = layer.px(sx as u32, sy as u32);
            if p[3] > 0 {
                frame.blend(x, y, Color(p[0], p[1], p[2], p[3]), v.opacity);
            }
        }
    }
}
