//! Titles from HTML and CSS: a bounded subset drawn by SnapEye itself (no web view), the same on
//! every platform. Text is set in the bundled Noto Sans (regular and bold; italic is a shear) or
//! in a font the HTML brings with `@font-face`.
//!
//! Supported
//! - Elements: `div p span b strong i em u h1 h2 h3 br img body section header footer ul li`;
//!   anything else is a plain box or run.
//! - Selectors: `tag`, `.class`, `#id`, compounds of those (`div.lt`), lists with commas, `*`.
//!   `style="..."` attributes and `<style>` blocks; inline beats id beats class beats tag.
//! - Boxes: `color background(-color/-image/-size) opacity font-size font-weight font-style
//!   font-family text-align text-decoration(underline) line-height letter-spacing width height
//!   max-width padding(-*) margin(-*) border(-width/-color) border-radius position(absolute)
//!   left right top bottom display(none|inline-block|flex|grid) transform transform-origin`.
//! - Flexbox: `flex-direction flex-wrap flex-flow justify-content align-items align-self gap flex
//!   flex-grow flex-shrink flex-basis`.
//! - Grid: `grid-template-columns/rows` (lengths, `%`, `fr`, `auto`, `repeat(n, ...)`), `gap`,
//!   `grid-column: span n`; items flow into rows.
//! - Backgrounds: `linear-gradient` (angle or `to ...`, stops with `%`), `radial-gradient`
//!   (circle, centred), `url(...)` pictures with `background-size: cover|contain|100% 100%`.
//! - Pictures: PNG, JPEG, WebP and SVG, as a `data:` URL or a file (relative names are looked up in
//!   [`RenderOptions::base_dir`]). `<img>` keeps its proportions when one side is set.
//! - Transforms: `translate rotate scale skew` (and the X/Y forms), in order, about
//!   `transform-origin` (default the centre); text and children go with their box.
//! - Fonts: `@font-face { font-family; src: url(file or data:); font-weight }` with TTF, OTF,
//!   WOFF or WOFF2.
//! - Animations: `@keyframes` with `from/to/%` frames for opacity, lengths (px or %), colours
//!   and `transform`; `animation: name duration timing delay count direction` with `linear`,
//!   `ease`, `ease-in`, `ease-out`, `ease-in-out`, `cubic-bezier()`, `infinite`, `alternate`;
//!   and the built-ins `fade`, `slide-up`, `slide-left`, `typewriter`.
//! - Lengths: `px %`, `em rem vw vh`. Colours: `#rgb #rgba #rrggbb #rrggbbaa rgb() rgba()` and
//!   a few names (white, black, red, green, blue, gray, transparent, ...).
//!
//! Also: `calc()` in lengths (`+ - * /`, mixing px, %, em, rem, vw, vh), `box-shadow` and
//! `text-shadow` (offset, blur, spread, colour; not `inset`), `flex-wrap`, JPEG, WebP and SVG
//! pictures (SVG is drawn at the size it is shown at), and WOFF and WOFF2 fonts.
//!
//! Not supported (reported by [`unsupported`], never silently): floats, `filter`, `@media`,
//! descendant/child selectors and pseudo-classes or elements, `inset` shadows, and font families
//! that are neither built in nor loaded by `@font-face`. Opacity multiplies down to children
//! rather than grouping. Unknown elements and properties are ignored.

use std::sync::OnceLock;

use fontdue::{Font, FontSettings};
use studio_core::scene::Rect;
use studio_core::time::Micros;
use studio_sysfont::Face;

use crate::frame::Frame;
use crate::titleraster::{RenderedTitle, TitleRasterizer};

const REGULAR: &[u8] = include_bytes!("../../studio-slides/assets/NotoSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../studio-slides/assets/NotoSans-Bold.ttf");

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

// ---- the document -----------------------------------------------------------------------------

#[derive(Debug)]
enum Node {
    Text(String),
    El(El),
}

#[derive(Debug, Default)]
struct El {
    tag: String,
    id: String,
    classes: Vec<String>,
    style: String,
    src: String,
    children: Vec<Node>,
}

const VOID: [&str; 7] = ["br", "hr", "img", "meta", "link", "input", "source"];

fn decode(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

struct Parsed {
    root: El,
    css: String,
    seen: Vec<String>,
}

fn parse_html(html: &str) -> Parsed {
    let mut css = String::new();
    let mut seen = Vec::new();
    let mut stack: Vec<El> = vec![El {
        tag: "#root".into(),
        ..El::default()
    }];
    let b = html.as_bytes();
    let mut i = 0;
    let mut text = String::new();
    let flush = |text: &mut String, stack: &mut Vec<El>| {
        if !text.is_empty() {
            let t = decode(text);
            stack.last_mut().expect("root").children.push(Node::Text(t));
            text.clear();
        }
    };
    while i < b.len() {
        if b[i] != b'<' {
            let ch = html[i..].chars().next().expect("char");
            text.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if html[i..].starts_with("<!--") {
            i = html[i..].find("-->").map_or(b.len(), |e| i + e + 3);
            continue;
        }
        let Some(end) = html[i..].find('>').map(|e| i + e) else {
            break;
        };
        let inner = &html[i + 1..end];
        i = end + 1;
        if let Some(name) = inner.strip_prefix('/') {
            flush(&mut text, &mut stack);
            let name = name.trim().to_ascii_lowercase();
            if let Some(pos) = stack.iter().rposition(|e| e.tag == name) {
                if pos > 0 {
                    while stack.len() > pos {
                        let el = stack.pop().expect("el");
                        stack.last_mut().expect("root").children.push(Node::El(el));
                    }
                }
            }
            continue;
        }
        flush(&mut text, &mut stack);
        let self_closing = inner.ends_with('/');
        let inner = inner.trim_end_matches('/').trim();
        let (name, attrs) = inner
            .split_once(|c: char| c.is_whitespace())
            .unwrap_or((inner, ""));
        let name = name.to_ascii_lowercase();
        if name == "style" || name == "script" {
            let close = format!("</{name}");
            let stop = html[i..]
                .to_ascii_lowercase()
                .find(&close)
                .map_or(b.len(), |e| i + e);
            if name == "style" {
                css.push_str(&html[i..stop]);
                css.push('\n');
            } else {
                seen.push("script".to_string());
            }
            i = html[stop..].find('>').map_or(b.len(), |e| stop + e + 1);
            continue;
        }
        let mut el = El {
            tag: name.clone(),
            ..El::default()
        };
        for (k, v) in parse_attrs(attrs) {
            match k.as_str() {
                "id" => el.id = v,
                "class" => el.classes = v.split_whitespace().map(String::from).collect(),
                "style" => el.style = v,
                "src" => el.src = v,
                _ => {}
            }
        }
        if self_closing || VOID.contains(&name.as_str()) {
            stack.last_mut().expect("root").children.push(Node::El(el));
        } else {
            stack.push(el);
        }
    }
    flush(&mut text, &mut stack);
    while stack.len() > 1 {
        let el = stack.pop().expect("el");
        stack.last_mut().expect("root").children.push(Node::El(el));
    }
    Parsed {
        root: stack.pop().expect("root"),
        css,
        seen,
    }
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let name_end = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start();
        let mut val = String::new();
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            if let Some(q) = r.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let body = &r[1..];
                let e = body.find(q).unwrap_or(body.len());
                val = decode(&body[..e]);
                rest = body[(e + 1).min(body.len())..].trim_start();
            } else {
                let e = r.find(char::is_whitespace).unwrap_or(r.len());
                val = decode(&r[..e]);
                rest = r[e..].trim_start();
            }
        }
        if !name.is_empty() {
            out.push((name, val));
        }
    }
    out
}

// ---- CSS --------------------------------------------------------------------------------------

#[derive(Debug)]
struct Rule {
    selector: Selector,
    decls: Vec<(String, String)>,
    order: usize,
}

#[derive(Debug, Default, Clone)]
struct Selector {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

impl Selector {
    fn parse(s: &str) -> Option<Selector> {
        let s = s.trim();
        if s.is_empty() || s.contains([' ', '>', '+', '~', ':', '[']) {
            return None;
        }
        let mut sel = Selector::default();
        let mut cur = String::new();
        let mut kind = 't';
        let finish = |kind: char, cur: &mut String, sel: &mut Selector| {
            if cur.is_empty() {
                return;
            }
            let v = std::mem::take(cur);
            match kind {
                '.' => sel.classes.push(v),
                '#' => sel.id = Some(v),
                _ if v == "*" => {}
                _ => sel.tag = Some(v.to_ascii_lowercase()),
            }
        };
        for c in s.chars() {
            if c == '.' || c == '#' {
                finish(kind, &mut cur, &mut sel);
                kind = c;
            } else {
                cur.push(c);
            }
        }
        finish(kind, &mut cur, &mut sel);
        Some(sel)
    }

    fn matches(&self, e: &El) -> bool {
        self.tag.as_ref().is_none_or(|t| *t == e.tag)
            && self.id.as_ref().is_none_or(|i| *i == e.id)
            && self.classes.iter().all(|c| e.classes.contains(c))
    }

    fn specificity(&self) -> u32 {
        u32::from(self.tag.is_some())
            + 10 * self.classes.len() as u32
            + 100 * u32::from(self.id.is_some())
    }
}

/// The `selector { body }` blocks at the top level of `s`.
fn css_blocks(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s.trim();
    while let Some(open) = rest.find('{') {
        let head = rest[..open].trim().to_string();
        let mut depth = 0;
        let mut close = rest.len();
        for (i, c) in rest[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = open + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        out.push((head, rest[open + 1..close.min(rest.len())].to_string()));
        rest = rest[(close + 1).min(rest.len())..].trim();
    }
    out
}

fn parse_decls(s: &str) -> Vec<(String, String)> {
    // Split at semicolons outside parentheses (a `data:` URL has one inside `url(...)`).
    let (mut depth, mut start) = (0i32, 0usize);
    let mut parts: Vec<&str> = Vec::new();
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ';' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
        .into_iter()
        .filter_map(|d| {
            let (k, v) = d.split_once(':')?;
            Some((
                k.trim().to_ascii_lowercase(),
                v.trim().trim_end_matches("!important").trim().to_string(),
            ))
        })
        .collect()
}

/// One `@keyframes` rule: frames by offset (0..1), each with its declarations.
type Keyframes = Vec<(f32, Vec<(String, String)>)>;

/// `@font-face` and `@keyframes` blocks, which the renderer understands.
#[derive(Default)]
struct AtRules {
    faces: Vec<FontFace>,
    keyframes: std::collections::HashMap<String, Keyframes>,
}

#[derive(Clone, Debug)]
struct FontFace {
    family: String,
    src: String,
    bold: bool,
}

fn parse_css(css: &str, notes: &mut Vec<String>, at: &mut AtRules) -> Vec<Rule> {
    let mut clean = String::new();
    let mut rest = css;
    while let Some(a) = rest.find("/*") {
        clean.push_str(&rest[..a]);
        rest = rest[a..].find("*/").map_or("", |e| &rest[a + e + 2..]);
    }
    clean.push_str(rest);
    let mut rules = Vec::new();
    let mut s = clean.trim();
    while !s.is_empty() {
        let Some(open) = s.find('{') else { break };
        let head = s[..open].trim();
        // Find the matching close, counting nested braces (for @media and @keyframes).
        let mut depth = 0;
        let mut close = s.len();
        for (i, c) in s[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = open + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = &s[open + 1..close.min(s.len())];
        s = s[(close + 1).min(s.len())..].trim();
        if head.starts_with("@font-face") {
            let d = parse_decls(body);
            let get = |k: &str| d.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
            let src = get("src").and_then(|v| {
                let i = v.find("url(")?;
                let rest = &v[i + 4..];
                Some(
                    rest[..rest.find(')')?]
                        .trim()
                        .trim_matches(['"', '\''])
                        .to_string(),
                )
            });
            if let (Some(family), Some(src)) = (get("font-family"), src) {
                let w = get("font-weight").unwrap_or_default();
                at.faces.push(FontFace {
                    family: family.trim().trim_matches(['"', '\'']).to_ascii_lowercase(),
                    src,
                    bold: w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600),
                });
            } else {
                notes.push("@font-face without a family and a url(...) source".into());
            }
            continue;
        }
        if let Some(name) = head.strip_prefix("@keyframes") {
            let frames: Vec<(f32, Vec<(String, String)>)> = css_blocks(body)
                .into_iter()
                .flat_map(|(sel, decls)| {
                    sel.split(',')
                        .filter_map(|p| match p.trim() {
                            "from" => Some(0.0),
                            "to" => Some(1.0),
                            t => t
                                .strip_suffix('%')?
                                .trim()
                                .parse::<f32>()
                                .ok()
                                .map(|v| v / 100.0),
                        })
                        .map(move |off| (off, parse_decls(&decls)))
                        .collect::<Vec<_>>()
                })
                .collect();
            let mut frames = frames;
            frames.sort_by(|a, b| a.0.total_cmp(&b.0));
            at.keyframes.insert(name.trim().to_string(), frames);
            continue;
        }
        if head.starts_with('@') {
            notes.push(head.split_whitespace().next().unwrap_or("@").to_string());
            continue;
        }
        for sel in head.split(',') {
            match Selector::parse(sel) {
                Some(selector) => rules.push(Rule {
                    selector,
                    decls: parse_decls(body),
                    order: rules.len(),
                }),
                None => notes.push(format!("selector `{}`", sel.trim())),
            }
        }
    }
    rules
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Len {
    Auto,
    Px(f32),
    Pct(f32),
    /// `calc()` of pixels and a percentage: px + pct % of the basis.
    Mix(f32, f32),
}

/// A `calc()` value: pixels, a percentage, and a plain number (for scaling).
#[derive(Clone, Copy, Debug)]
struct Lin {
    px: f32,
    pct: f32,
    scalar: bool,
}

/// Evaluate the inside of `calc(...)`: `+ - * /`, parentheses, lengths and numbers.
fn calc_eval(s: &str, font: f32, cw: f32, ch: f32) -> Option<Lin> {
    struct P<'a> {
        s: &'a [u8],
        i: usize,
        font: f32,
        cw: f32,
        ch: f32,
    }
    impl P<'_> {
        fn ws(&mut self) {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
        }
        fn expr(&mut self) -> Option<Lin> {
            let mut a = self.term()?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'+') => {
                        self.i += 1;
                        let b = self.term()?;
                        if a.scalar != b.scalar {
                            return None;
                        }
                        a = Lin {
                            px: a.px + b.px,
                            pct: a.pct + b.pct,
                            scalar: a.scalar,
                        };
                    }
                    Some(b'-') => {
                        self.i += 1;
                        let b = self.term()?;
                        if a.scalar != b.scalar {
                            return None;
                        }
                        a = Lin {
                            px: a.px - b.px,
                            pct: a.pct - b.pct,
                            scalar: a.scalar,
                        };
                    }
                    _ => return Some(a),
                }
            }
        }
        fn term(&mut self) -> Option<Lin> {
            let mut a = self.atom()?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'*') => {
                        self.i += 1;
                        let b = self.atom()?;
                        a = match (a.scalar, b.scalar) {
                            (_, true) => Lin {
                                px: a.px * b.px,
                                pct: a.pct * b.px,
                                scalar: a.scalar,
                            },
                            (true, false) => Lin {
                                px: b.px * a.px,
                                pct: b.pct * a.px,
                                scalar: false,
                            },
                            _ => return None,
                        };
                    }
                    Some(b'/') => {
                        self.i += 1;
                        let b = self.atom()?;
                        if !b.scalar || b.px == 0.0 {
                            return None;
                        }
                        a = Lin {
                            px: a.px / b.px,
                            pct: a.pct / b.px,
                            scalar: a.scalar,
                        };
                    }
                    _ => return Some(a),
                }
            }
        }
        fn atom(&mut self) -> Option<Lin> {
            self.ws();
            if self.s.get(self.i) == Some(&b'(') {
                self.i += 1;
                let v = self.expr()?;
                self.ws();
                if self.s.get(self.i) != Some(&b')') {
                    return None;
                }
                self.i += 1;
                return Some(v);
            }
            let start = self.i;
            if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
                self.i += 1;
            }
            while self.i < self.s.len()
                && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.')
            {
                self.i += 1;
            }
            let num: f32 = std::str::from_utf8(&self.s[start..self.i])
                .ok()?
                .parse()
                .ok()?;
            let ustart = self.i;
            while self.i < self.s.len()
                && (self.s[self.i].is_ascii_alphabetic() || self.s[self.i] == b'%')
            {
                self.i += 1;
            }
            let unit = std::str::from_utf8(&self.s[ustart..self.i]).ok()?;
            Some(match unit {
                "" => Lin {
                    px: num,
                    pct: 0.0,
                    scalar: true,
                },
                "px" => Lin {
                    px: num,
                    pct: 0.0,
                    scalar: false,
                },
                "%" => Lin {
                    px: 0.0,
                    pct: num,
                    scalar: false,
                },
                "em" => Lin {
                    px: num * self.font,
                    pct: 0.0,
                    scalar: false,
                },
                "rem" => Lin {
                    px: num * 16.0,
                    pct: 0.0,
                    scalar: false,
                },
                "vw" => Lin {
                    px: num * self.cw / 100.0,
                    pct: 0.0,
                    scalar: false,
                },
                "vh" => Lin {
                    px: num * self.ch / 100.0,
                    pct: 0.0,
                    scalar: false,
                },
                _ => return None,
            })
        }
    }
    let mut p = P {
        s: s.as_bytes(),
        i: 0,
        font,
        cw,
        ch,
    };
    let v = p.expr()?;
    p.ws();
    (p.i == s.len()).then_some(v)
}

fn parse_len(v: &str, font: f32, cw: f32, ch: f32) -> Option<Len> {
    let v = v.trim();
    if v == "auto" || v.is_empty() {
        return Some(Len::Auto);
    }
    if let Some(inner) = v.strip_prefix("calc(").and_then(|r| r.strip_suffix(')')) {
        let l = calc_eval(inner, font, cw, ch)?;
        if l.scalar {
            return None;
        }
        return Some(if l.pct == 0.0 {
            Len::Px(l.px)
        } else if l.px == 0.0 {
            Len::Pct(l.pct)
        } else {
            Len::Mix(l.px, l.pct)
        });
    }
    let num = |suffix: &str| v.strip_suffix(suffix)?.trim().parse::<f32>().ok();
    if let Some(n) = num("px") {
        return Some(Len::Px(n));
    }
    if let Some(n) = num("%") {
        return Some(Len::Pct(n));
    }
    if let Some(n) = num("rem") {
        return Some(Len::Px(n * 16.0));
    }
    if let Some(n) = num("em") {
        return Some(Len::Px(n * font));
    }
    if let Some(n) = num("vw") {
        return Some(Len::Px(n * cw / 100.0));
    }
    if let Some(n) = num("vh") {
        return Some(Len::Px(n * ch / 100.0));
    }
    v.parse::<f32>().ok().map(Len::Px)
}

fn parse_color(v: &str) -> Option<[u8; 4]> {
    let v = v.trim().to_ascii_lowercase();
    if let Some(h) = v.strip_prefix('#') {
        let d: Vec<u8> = h
            .chars()
            .map(|c| c.to_digit(16).map(|d| d as u8))
            .collect::<Option<_>>()?;
        return match d.len() {
            3 => Some([d[0] * 17, d[1] * 17, d[2] * 17, 255]),
            4 => Some([d[0] * 17, d[1] * 17, d[2] * 17, d[3] * 17]),
            6 => Some([d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5], 255]),
            8 => Some([
                d[0] * 16 + d[1],
                d[2] * 16 + d[3],
                d[4] * 16 + d[5],
                d[6] * 16 + d[7],
            ]),
            _ => None,
        };
    }
    if let Some(args) = v
        .strip_prefix("rgba(")
        .or_else(|| v.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let p: Vec<&str> = args
            .split([',', ' ', '/'])
            .filter(|s| !s.is_empty())
            .collect();
        if p.len() < 3 {
            return None;
        }
        let ch = |s: &str| -> Option<u8> {
            Some(if let Some(pc) = s.strip_suffix('%') {
                (pc.parse::<f32>().ok()? * 2.55).round() as u8
            } else {
                s.parse::<f32>().ok()?.round().clamp(0.0, 255.0) as u8
            })
        };
        let a = match p.get(3) {
            None => 255,
            Some(s) => {
                let f = if let Some(pc) = s.strip_suffix('%') {
                    pc.parse::<f32>().ok()? / 100.0
                } else {
                    s.parse::<f32>().ok()?
                };
                (f.clamp(0.0, 1.0) * 255.0).round() as u8
            }
        };
        return Some([ch(p[0])?, ch(p[1])?, ch(p[2])?, a]);
    }
    Some(match v.as_str() {
        "transparent" => [0, 0, 0, 0],
        "white" => [255, 255, 255, 255],
        "black" => [0, 0, 0, 255],
        "red" => [255, 0, 0, 255],
        "green" => [0, 128, 0, 255],
        "blue" => [0, 0, 255, 255],
        "gray" | "grey" => [128, 128, 128, 255],
        "silver" => [192, 192, 192, 255],
        "orange" => [255, 165, 0, 255],
        "purple" => [128, 0, 128, 255],
        "teal" => [0, 128, 128, 255],
        "navy" => [0, 0, 128, 255],
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Anim {
    Fade,
    SlideUp,
    SlideLeft,
    Typewriter,
}

#[derive(Clone, Debug)]
struct Style {
    // inherited
    text_shadow: Option<Shadow>,
    families: Vec<String>,
    color: [u8; 4],
    size: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    align: Align,
    line_height: f32,
    spacing: f32,
    opacity: f32,
    // not inherited
    box_shadow: Vec<Shadow>,
    background: [u8; 4],
    padding: [f32; 4], // top right bottom left
    margin: [f32; 4],
    border_w: f32,
    border_color: [u8; 4],
    radius: f32,
    width: Len,
    height: Len,
    max_width: Len,
    absolute: bool,
    inline_block: bool,
    offs: [Len; 4], // top right bottom left
    hidden: bool,
    anim: Option<Anim>,
    anim_us: Micros,
    /// The `@keyframes` animation named, with its timing.
    anim_name: Option<String>,
    anim_delay_us: i64,
    anim_iter: f32,
    anim_alternate: bool,
    anim_ease: [f32; 4],
    gradient: Option<Gradient>,
    bg_image: Option<String>,
    bg_size: BgSize,
    display: Display,
    flex_column: bool,
    flex_wrap: bool,
    justify: Justify,
    align_items: AlignItems,
    align_self: Option<AlignItems>,
    gap: (f32, f32), // row gap, column gap
    flex_grow: f32,
    flex_shrink: f32,
    flex_basis: Len,
    grid_cols: Vec<Track>,
    grid_rows: Vec<Track>,
    grid_span: usize,
    transform: Vec<TOp>,
    /// transform-origin as fractions of the box (0.5, 0.5 is the centre).
    origin: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Display {
    Block,
    Flex,
    Grid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Justify {
    Start,
    Center,
    End,
    Between,
    Around,
    Evenly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AlignItems {
    Start,
    Center,
    End,
    Stretch,
}

/// A grid track: a length, a share of what is left (`fr`), or as much as its content needs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Track {
    Px(f32),
    Pct(f32),
    Fr(f32),
    Auto,
}

fn parse_tracks(v: &str, font: f32, c: &Ctx) -> Vec<Track> {
    let mut out = Vec::new();
    let mut rest = v.trim();
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("repeat(") {
            let Some(close) = r.rfind(')') else { break };
            let (n, what) = r[..close].split_once(',').unwrap_or(("1", &r[..close]));
            let n: usize = n.trim().parse().unwrap_or(1);
            let inner = parse_tracks(what, font, c);
            for _ in 0..n.min(64) {
                out.extend(inner.iter().copied());
            }
            rest = r[close + 1..].trim_start();
            continue;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let t = &rest[..end];
        rest = rest[end..].trim_start();
        if let Some(f) = t.strip_suffix("fr") {
            out.push(Track::Fr(f.parse().unwrap_or(1.0)));
        } else if t == "auto" || t == "min-content" || t == "max-content" {
            out.push(Track::Auto);
        } else {
            match parse_len(t, font, c.cw, c.ch) {
                Some(Len::Px(n)) => out.push(Track::Px(n)),
                Some(Len::Pct(n)) => out.push(Track::Pct(n)),
                _ => {}
            }
        }
    }
    out
}

fn parse_justify(v: &str) -> Option<Justify> {
    Some(match v {
        "flex-start" | "start" | "left" | "normal" => Justify::Start,
        "center" => Justify::Center,
        "flex-end" | "end" | "right" => Justify::End,
        "space-between" => Justify::Between,
        "space-around" => Justify::Around,
        "space-evenly" => Justify::Evenly,
        _ => return None,
    })
}

fn parse_align(v: &str) -> Option<AlignItems> {
    Some(match v {
        "flex-start" | "start" => AlignItems::Start,
        "center" => AlignItems::Center,
        "flex-end" | "end" => AlignItems::End,
        "stretch" | "normal" => AlignItems::Stretch,
        _ => return None,
    })
}

/// One function of a `transform` list.
#[derive(Clone, Debug, PartialEq)]
enum TOp {
    Translate(Len, Len),
    Rotate(f32),
    Scale(f32, f32),
    Skew(f32, f32),
}

/// How a background picture fills its box.
#[derive(Clone, Copy, Debug, PartialEq)]
enum BgSize {
    /// Natural size, top left, not repeated.
    Auto,
    Cover,
    Contain,
    Fill,
}

impl Style {
    fn root() -> Style {
        Style {
            text_shadow: None,
            box_shadow: Vec::new(),
            families: Vec::new(),
            color: [255, 255, 255, 255],
            size: 16.0,
            bold: false,
            italic: false,
            underline: false,
            align: Align::Left,
            line_height: 1.25,
            spacing: 0.0,
            opacity: 1.0,
            background: [0; 4],
            padding: [0.0; 4],
            margin: [0.0; 4],
            border_w: 0.0,
            border_color: [0; 4],
            radius: 0.0,
            width: Len::Auto,
            height: Len::Auto,
            max_width: Len::Auto,
            absolute: false,
            inline_block: false,
            offs: [Len::Auto; 4],
            hidden: false,
            anim: None,
            anim_us: 500_000,
            anim_name: None,
            anim_delay_us: 0,
            anim_iter: 1.0,
            anim_alternate: false,
            anim_ease: EASE,
            gradient: None,
            bg_image: None,
            bg_size: BgSize::Auto,
            display: Display::Block,
            flex_column: false,
            flex_wrap: false,
            justify: Justify::Start,
            align_items: AlignItems::Stretch,
            align_self: None,
            gap: (0.0, 0.0),
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Len::Auto,
            grid_cols: Vec::new(),
            grid_rows: Vec::new(),
            grid_span: 1,
            transform: Vec::new(),
            origin: (0.5, 0.5),
        }
    }

    fn child_of(p: &Style) -> Style {
        Style {
            text_shadow: p.text_shadow,
            families: p.families.clone(),
            color: p.color,
            size: p.size,
            bold: p.bold,
            italic: p.italic,
            underline: p.underline,
            align: p.align,
            line_height: p.line_height,
            spacing: p.spacing,
            opacity: p.opacity,
            ..Style::root()
        }
    }
}

struct Ctx {
    cw: f32,
    ch: f32,
    /// Where relative file names (images, fonts) are looked up.
    base: Option<std::path::PathBuf>,
    keyframes: std::collections::HashMap<String, Keyframes>,
    t: Option<Micros>,
    images: std::cell::RefCell<std::collections::HashMap<String, Option<std::sync::Arc<Img>>>>,
}

impl Ctx {
    fn new(cw: f32, ch: f32, base: Option<std::path::PathBuf>) -> Ctx {
        Ctx {
            cw,
            ch,
            base,
            keyframes: Default::default(),
            t: None,
            images: Default::default(),
        }
    }

    /// The picture a `src` or `url(...)` names (a PNG as a `data:` URL or a file), loaded once.
    fn image(&self, src: &str) -> Option<std::sync::Arc<Img>> {
        self.image_sized(src, None)
    }

    /// As [`Ctx::image`]; an SVG is drawn at `size` pixels (other pictures ignore it), so it is
    /// sharp at the size it is shown.
    fn image_sized(&self, src: &str, size: Option<(u32, u32)>) -> Option<std::sync::Arc<Img>> {
        let src = src.trim().trim_matches(['"', '\'']);
        let key = format!("{src}|{size:?}");
        if let Some(hit) = self.images.borrow().get(&key) {
            return hit.clone();
        }
        let img = load_image(src, self.base.as_deref(), size).map(std::sync::Arc::new);
        self.images.borrow_mut().insert(key, img.clone());
        img
    }
}

/// A decoded picture: straight RGBA.
#[derive(Debug)]
pub(crate) struct Img {
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) rgba: Vec<u8>,
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The bytes a `src`, `url(...)` or font `src` names: a `data:` URL or a file.
fn source_bytes(src: &str, base: Option<&std::path::Path>) -> Option<Vec<u8>> {
    if let Some(rest) = src.strip_prefix("data:") {
        let (head, data) = rest.split_once(',')?;
        Some(if head.contains(";base64") {
            base64_decode(data)?
        } else {
            data.as_bytes().to_vec()
        })
    } else {
        let p = std::path::Path::new(src);
        let path = if p.is_absolute() {
            p.to_path_buf()
        } else {
            base?.join(p)
        };
        std::fs::read(path).ok()
    }
}

/// What a picture file is, from its first bytes.
#[derive(Debug, PartialEq, Eq)]
enum Format {
    Png,
    Jpeg,
    Webp,
    Gif,
    Svg,
    Unknown,
}

fn sniff(b: &[u8]) -> Format {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        Format::Png
    } else if b.starts_with(&[0xFF, 0xD8]) {
        Format::Jpeg
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Format::Webp
    } else if b.starts_with(b"GIF8") {
        Format::Gif
    } else if String::from_utf8_lossy(&b[..b.len().min(512)]).contains("<svg") {
        Format::Svg
    } else {
        Format::Unknown
    }
}

/// A picture, at its own size (an SVG at the size it declares, or `size` when given).
pub(crate) fn load_image(
    src: &str,
    base: Option<&std::path::Path>,
    size: Option<(u32, u32)>,
) -> Option<Img> {
    let bytes = source_bytes(src, base)?;
    match sniff(&bytes) {
        Format::Png => decode_png(bytes),
        Format::Jpeg | Format::Webp | Format::Gif => {
            let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
            Some(Img {
                w: img.width(),
                h: img.height(),
                rgba: img.into_raw(),
            })
        }
        Format::Svg => rasterize_svg(&bytes, size),
        Format::Unknown => None,
    }
}

/// An SVG drawn at `size` (or the size it declares, at most 4096 on a side).
pub(crate) fn rasterize_svg(bytes: &[u8], size: Option<(u32, u32)>) -> Option<Img> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(
        bytes,
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )
    .ok()?;
    let nat = tree.size();
    let (w, h) = match size {
        Some((w, h)) => (w.max(1), h.max(1)),
        None => (nat.width().ceil() as u32, nat.height().ceil() as u32),
    };
    let (w, h) = (w.clamp(1, 4096), h.clamp(1, 4096));
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(w as f32 / nat.width(), h as f32 / nat.height()),
        &mut pixmap.as_mut(),
    );
    // tiny-skia holds premultiplied alpha.
    let mut rgba = pixmap.take();
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(Img { w, h, rgba })
}

fn decode_png(bytes: Vec<u8>) -> Option<Img> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let n = (w * h) as usize;
    let mut rgba = Vec::with_capacity(n * 4);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(&buf[..n * 4]),
        png::ColorType::Rgb => {
            for p in buf[..n * 3].chunks(3) {
                rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for p in buf[..n * 2].chunks(2) {
                rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for p in &buf[..n] {
                rgba.extend_from_slice(&[*p, *p, *p, 255]);
            }
        }
        png::ColorType::Indexed => return None,
    }
    Some(Img { w, h, rgba })
}

/// A WOFF 1.0 font as the plain font file it wraps (each table is stored deflated).
fn woff1_to_sfnt(b: &[u8]) -> Option<Vec<u8>> {
    let u32at =
        |i: usize| -> Option<u32> { Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?)) };
    let u16at =
        |i: usize| -> Option<u16> { Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?)) };
    if b.get(..4)? != b"wOFF" {
        return None;
    }
    let flavor = u32at(4)?;
    let n = usize::from(u16at(12)?);
    struct Table {
        tag: [u8; 4],
        checksum: u32,
        data: Vec<u8>,
    }
    let mut tables = Vec::with_capacity(n);
    for i in 0..n {
        let e = 44 + i * 20;
        let tag: [u8; 4] = b.get(e..e + 4)?.try_into().ok()?;
        let (off, comp, orig, checksum) = (
            u32at(e + 4)? as usize,
            u32at(e + 8)? as usize,
            u32at(e + 12)? as usize,
            u32at(e + 16)?,
        );
        let raw = b.get(off..off.checked_add(comp)?)?;
        let data = if comp < orig {
            miniz_oxide::inflate::decompress_to_vec_zlib(raw).ok()?
        } else {
            raw.to_vec()
        };
        if data.len() != orig {
            return None;
        }
        tables.push(Table {
            tag,
            checksum,
            data,
        });
    }
    tables.sort_by_key(|t| t.tag);
    let mut out = Vec::new();
    out.extend_from_slice(&flavor.to_be_bytes());
    out.extend_from_slice(&(n as u16).to_be_bytes());
    let mut entry_selector = 0u16;
    while (1usize << (entry_selector + 1)) <= n {
        entry_selector += 1;
    }
    let search_range = (1u16 << entry_selector) * 16;
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&((n as u16) * 16 - search_range).to_be_bytes());
    let mut offset = 12 + n * 16;
    for t in &tables {
        out.extend_from_slice(&t.tag);
        out.extend_from_slice(&t.checksum.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(t.data.len() as u32).to_be_bytes());
        offset += t.data.len().div_ceil(4) * 4;
    }
    for t in &tables {
        out.extend_from_slice(&t.data);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    Some(out)
}

/// The plain font file inside whatever a font `src` holds (TTF, OTF, WOFF or WOFF2).
pub(crate) fn font_file(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if bytes.starts_with(b"wOFF") {
        woff1_to_sfnt(&bytes)
    } else if bytes.starts_with(b"wOF2") {
        woff2::decode::convert_woff2_to_ttf(&mut &bytes[..]).ok()
    } else {
        Some(bytes)
    }
}

/// A shadow: offset, blur radius, spread and colour.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shadow {
    dx: f32,
    dy: f32,
    blur: f32,
    spread: f32,
    color: [u8; 4],
}

/// The shadows of a `box-shadow` or `text-shadow` value (`inset` ones are left out).
fn parse_shadows(v: &str, font: f32, c: &Ctx) -> Vec<Shadow> {
    let mut out = Vec::new();
    for one in split_commas(v) {
        let mut nums = Vec::new();
        let mut color = [0, 0, 0, 255];
        let mut inset = false;
        for t in split_top_level(one) {
            if t == "inset" {
                inset = true;
            } else if let Some(Len::Px(n)) = parse_len(&t, font, c.cw, c.ch) {
                nums.push(n);
            } else if let Some(col) = parse_color(&t) {
                color = col;
            }
        }
        if inset || nums.len() < 2 {
            continue;
        }
        out.push(Shadow {
            dx: nums[0],
            dy: nums[1],
            blur: nums.get(2).copied().unwrap_or(0.0).max(0.0),
            spread: nums.get(3).copied().unwrap_or(0.0),
            color,
        });
    }
    out
}

/// The error function (Abramowitz and Stegun 7.1.26, good to 1e-7).
fn erf(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let y = 1.0
        - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_7) * t - 0.284_496_72) * t
            + 0.254_829_6)
            * t
            * (-x * x).exp();
    y.copysign(x)
}

/// A blurred shadow of a rounded rectangle: its edge is a Gaussian ramp of the blur radius's half.
fn paint_box_shadow(
    c: &mut Canvas,
    (x, y, w, h): (f32, f32, f32, f32),
    radius: f32,
    sh: &Shadow,
    op: f32,
) {
    let sigma = (sh.blur / 2.0).max(0.01);
    let (sx, sy, sw, sh_h) = (
        x + sh.dx - sh.spread,
        y + sh.dy - sh.spread,
        w + 2.0 * sh.spread,
        h + 2.0 * sh.spread,
    );
    let reach = sigma * 3.0 + 1.0;
    let (x0, x1) = (
        ((sx - reach).floor() as i32).max(0),
        ((sx + sw + reach).ceil() as i32).min(c.w as i32),
    );
    let (y0, y1) = (
        ((sy - reach).floor() as i32).max(0),
        ((sy + sh_h + reach).ceil() as i32).min(c.h as i32),
    );
    for py in y0..y1 {
        for px in x0..x1 {
            let d = rrect_sd(
                px as f32 + 0.5,
                py as f32 + 0.5,
                sx,
                sy,
                sw,
                sh_h,
                (radius + sh.spread).max(0.0),
            );
            // Inside is 1, far outside 0, and the edge is half.
            let cov = if sh.blur <= 0.0 {
                (0.5 - d).clamp(0.0, 1.0)
            } else {
                0.5 * (1.0 - erf(d / (sigma * std::f32::consts::SQRT_2)))
            };
            if cov > 0.002 {
                c.blend(
                    px,
                    py,
                    [sh.color[0], sh.color[1], sh.color[2]],
                    cov * f32::from(sh.color[3]) / 255.0 * op,
                );
            }
        }
    }
}

/// A separable Gaussian blur of a single-channel plane.
fn blur_plane(plane: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma < 0.3 {
        return;
    }
    let r = (sigma * 3.0).ceil() as i32;
    let k: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|v| v / sum).collect();
    let mut tmp = vec![0.0f32; plane.len()];
    for y in 0..h {
        for x in 0..w {
            let mut a = 0.0;
            for (i, kv) in k.iter().enumerate() {
                let xx = x as i32 + i as i32 - r;
                if xx >= 0 && (xx as usize) < w {
                    a += plane[y * w + xx as usize] * kv;
                }
            }
            tmp[y * w + x] = a;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut a = 0.0;
            for (i, kv) in k.iter().enumerate() {
                let yy = y as i32 + i as i32 - r;
                if yy >= 0 && (yy as usize) < h {
                    a += tmp[yy as usize * w + x] * kv;
                }
            }
            plane[y * w + x] = a;
        }
    }
}

/// The shadow of one word of text: its glyphs drawn alone, blurred, tinted and offset.
fn paint_text_shadow(c: &mut Canvas, w: &Word, x: f32, baseline: f32, sh: &Shadow) {
    let sigma = sh.blur / 2.0;
    let m = (sigma * 3.0).ceil() + 2.0;
    let adv = text_w(&w.text, &w.style);
    let (bx, by) = (x - m, baseline - w.style.size * 1.1 - m);
    let (bw, bh) = (
        (adv + 2.0 * m + w.style.size * 0.3).ceil() as usize,
        (w.style.size * 1.6 + 2.0 * m).ceil() as usize,
    );
    let mut tmp = Canvas {
        w: bw,
        h: bh,
        px: vec![0.0; bw * bh * 4],
    };
    let mut plain = w.clone();
    plain.style.color = [0, 0, 0, 255];
    plain.style.opacity = 1.0;
    plain.style.underline = false;
    plain.style.text_shadow = None;
    draw_word(&mut tmp, &plain, x - bx, baseline - by);
    let mut alpha: Vec<f32> = tmp.px.chunks(4).map(|p| p[3]).collect();
    blur_plane(&mut alpha, bw, bh, sigma);
    for yy in 0..bh {
        for xx in 0..bw {
            let a = alpha[yy * bw + xx];
            if a > 0.002 {
                c.blend(
                    (bx + sh.dx).round() as i32 + xx as i32,
                    (by + sh.dy).round() as i32 + yy as i32,
                    [sh.color[0], sh.color[1], sh.color[2]],
                    a * f32::from(sh.color[3]) / 255.0 * w.style.opacity,
                );
            }
        }
    }
}

/// CSS `ease`, as the control points of a cubic Bézier.
const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.0];

/// A gradient background: a line at `angle` degrees (CSS: 0 is up, 90 is right) or a circle.
#[derive(Clone, Debug)]
struct Gradient {
    radial: bool,
    angle: f32,
    stops: Vec<(f32, [u8; 4])>,
}

impl Gradient {
    fn colour_at(&self, t: f32) -> [f32; 4] {
        let t = t.clamp(0.0, 1.0);
        let st = &self.stops;
        let f = |c: [u8; 4]| {
            [
                f32::from(c[0]),
                f32::from(c[1]),
                f32::from(c[2]),
                f32::from(c[3]),
            ]
        };
        if t <= st[0].0 {
            return f(st[0].1);
        }
        for w in st.windows(2) {
            if t <= w[1].0 {
                let span = (w[1].0 - w[0].0).max(1e-6);
                let k = (t - w[0].0) / span;
                let (a, b) = (f(w[0].1), f(w[1].1));
                return [
                    a[0] + (b[0] - a[0]) * k,
                    a[1] + (b[1] - a[1]) * k,
                    a[2] + (b[2] - a[2]) * k,
                    a[3] + (b[3] - a[3]) * k,
                ];
            }
        }
        f(st[st.len() - 1].1)
    }
}

/// Split at top-level commas (not inside parentheses).
fn split_commas(s: &str) -> Vec<&str> {
    let (mut depth, mut start) = (0i32, 0usize);
    let mut out = Vec::new();
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

fn parse_gradient(v: &str) -> Option<Gradient> {
    let (radial, inner) = match v.find("linear-gradient(") {
        Some(i) => (false, &v[i + 16..]),
        None => (true, &v[v.find("radial-gradient(")? + 16..]),
    };
    let end = inner.rfind(')')?;
    let parts = split_commas(&inner[..end]);
    let mut angle = 180.0f32;
    let mut first = 0;
    if let Some(head) = parts.first() {
        let h = head.to_ascii_lowercase();
        if let Some(d) = h.strip_suffix("deg") {
            angle = d.trim().parse().ok()?;
            first = 1;
        } else if let Some(dir) = h.strip_prefix("to ") {
            angle = match dir.trim() {
                "top" => 0.0,
                "right" => 90.0,
                "bottom" => 180.0,
                "left" => 270.0,
                "top right" | "right top" => 45.0,
                "bottom right" | "right bottom" => 135.0,
                "bottom left" | "left bottom" => 225.0,
                "top left" | "left top" => 315.0,
                _ => return None,
            };
            first = 1;
        } else if h.starts_with("circle")
            || h.starts_with("ellipse")
            || h.starts_with("closest")
            || h.starts_with("farthest")
        {
            first = 1;
        }
    }
    let mut stops: Vec<(Option<f32>, [u8; 4])> = Vec::new();
    for part in &parts[first..] {
        let mut toks = part.rsplitn(2, char::is_whitespace);
        let last = toks.next()?;
        let (col, pos) = match (last.strip_suffix('%'), toks.next()) {
            (Some(p), Some(c)) if p.parse::<f32>().is_ok() => {
                (parse_color(c.trim())?, Some(p.parse::<f32>().ok()? / 100.0))
            }
            _ => (parse_color(part)?, None),
        };
        stops.push((pos, col));
    }
    if stops.len() < 2 {
        return None;
    }
    let n = stops.len();
    let mut resolved: Vec<(f32, [u8; 4])> = Vec::with_capacity(n);
    for (i, (p, c)) in stops.iter().enumerate() {
        let pos = p.unwrap_or(i as f32 / (n - 1) as f32);
        let pos = resolved.last().map_or(pos, |(prev, _)| pos.max(*prev));
        resolved.push((pos, *c));
    }
    Some(Gradient {
        radial,
        angle,
        stops: resolved,
    })
}

fn box4(v: &str, font: f32, c: &Ctx) -> Option<[f32; 4]> {
    let p: Vec<f32> = v
        .split_whitespace()
        .map(|t| match parse_len(t, font, c.cw, c.ch)? {
            Len::Px(n) => Some(n),
            _ => Some(0.0),
        })
        .collect::<Option<_>>()?;
    Some(match p.len() {
        1 => [p[0]; 4],
        2 => [p[0], p[1], p[0], p[1]],
        3 => [p[0], p[1], p[2], p[1]],
        4 => [p[0], p[1], p[2], p[3]],
        _ => return None,
    })
}

fn apply(s: &mut Style, k: &str, v: &str, c: &Ctx, notes: &mut Vec<String>) {
    let px = |v: &str, s: &Style| parse_len(v, s.size, c.cw, c.ch);
    match k {
        "color" => {
            if let Some(col) = parse_color(v) {
                s.color = col;
            }
        }
        "background" | "background-color" => {
            if v.contains("gradient(") {
                match parse_gradient(v) {
                    Some(g) => s.gradient = Some(g),
                    None => notes.push("a gradient this renderer cannot read".into()),
                }
            } else if let Some(i) = v.find("url(") {
                let rest = &v[i + 4..];
                if let Some(e) = rest.find(')') {
                    s.bg_image = Some(rest[..e].trim().trim_matches(['"', '\'']).to_string());
                }
            } else if let Some(col) =
                parse_color(v).or_else(|| parse_color(v.split_whitespace().next().unwrap_or("")))
            {
                s.background = col;
            }
        }
        "background-image" => {
            if v.contains("gradient(") {
                s.gradient = parse_gradient(v);
            } else if let Some(i) = v.find("url(") {
                let rest = &v[i + 4..];
                if let Some(e) = rest.find(')') {
                    s.bg_image = Some(rest[..e].trim().trim_matches(['"', '\'']).to_string());
                }
            }
        }
        "background-size" => {
            s.bg_size = match v {
                "cover" => BgSize::Cover,
                "contain" => BgSize::Contain,
                "100% 100%" | "100%" => BgSize::Fill,
                _ => BgSize::Auto,
            }
        }
        "opacity" => {
            if let Ok(o) = v.parse::<f32>() {
                s.opacity *= o.clamp(0.0, 1.0);
            }
        }
        "font-size" => {
            if let Some(Len::Px(n)) = parse_len(v, s.size, c.cw, c.ch) {
                s.size = n.max(1.0);
            } else if let Some(Len::Pct(n)) = parse_len(v, s.size, c.cw, c.ch) {
                s.size = (s.size * n / 100.0).max(1.0);
            }
        }
        "font-weight" => s.bold = v == "bold" || v.parse::<u32>().is_ok_and(|n| n >= 600),
        "font-style" => s.italic = v == "italic" || v == "oblique",
        "text-decoration" | "text-decoration-line" => s.underline = v.contains("underline"),
        "font-family" => {
            s.families = v
                .split(',')
                .map(|f| f.trim().trim_matches(['"', '\'']).to_ascii_lowercase())
                .filter(|f| !f.is_empty())
                .collect();
        }
        "text-align" => {
            s.align = match v {
                "center" => Align::Center,
                "right" | "end" => Align::Right,
                _ => Align::Left,
            }
        }
        "line-height" => {
            if let Ok(f) = v.parse::<f32>() {
                s.line_height = f;
            } else if let Some(Len::Px(n)) = parse_len(v, s.size, c.cw, c.ch) {
                s.line_height = n / s.size;
            }
        }
        "letter-spacing" => {
            if let Some(Len::Px(n)) = px(v, s) {
                s.spacing = n;
            }
        }
        "width" => s.width = px(v, s).unwrap_or(Len::Auto),
        "height" => s.height = px(v, s).unwrap_or(Len::Auto),
        "max-width" => s.max_width = px(v, s).unwrap_or(Len::Auto),
        "padding" => {
            if let Some(b) = box4(v, s.size, c) {
                s.padding = b;
            }
        }
        "margin" => {
            if let Some(b) = box4(v, s.size, c) {
                s.margin = b;
            }
        }
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" | "margin-top"
        | "margin-right" | "margin-bottom" | "margin-left" => {
            if let Some(Len::Px(n)) = px(v, s) {
                let side = ["top", "right", "bottom", "left"]
                    .iter()
                    .position(|n| k.ends_with(n))
                    .unwrap_or(0);
                if k.starts_with("padding") {
                    s.padding[side] = n;
                } else {
                    s.margin[side] = n;
                }
            }
        }
        "border" => {
            let (mut depth, mut start) = (0i32, 0usize);
            let mut toks = Vec::new();
            for (i, ch) in v.char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    c if c.is_whitespace() && depth == 0 => {
                        toks.push(&v[start..i]);
                        start = i + 1;
                    }
                    _ => {}
                }
            }
            toks.push(&v[start..]);
            for t in toks.into_iter().filter(|t| !t.is_empty()) {
                if let Some(Len::Px(n)) = parse_len(t, s.size, c.cw, c.ch) {
                    s.border_w = n;
                } else if let Some(col) = parse_color(t) {
                    s.border_color = col;
                }
            }
        }
        "border-width" => {
            if let Some(Len::Px(n)) = px(v, s) {
                s.border_w = n;
            }
        }
        "border-color" => {
            if let Some(col) = parse_color(v) {
                s.border_color = col;
            }
        }
        "border-radius" => {
            if let Some(Len::Px(n)) = px(v.split_whitespace().next().unwrap_or(""), s) {
                s.radius = n;
            }
        }
        "position" => s.absolute = v == "absolute" || v == "fixed",
        "top" => s.offs[0] = px(v, s).unwrap_or(Len::Auto),
        "right" => s.offs[1] = px(v, s).unwrap_or(Len::Auto),
        "bottom" => s.offs[2] = px(v, s).unwrap_or(Len::Auto),
        "left" => s.offs[3] = px(v, s).unwrap_or(Len::Auto),
        "display" => match v {
            "none" => s.hidden = true,
            "inline-block" => s.inline_block = true,
            "flex" | "inline-flex" => s.display = Display::Flex,
            "grid" | "inline-grid" => s.display = Display::Grid,
            _ => {}
        },
        "flex-direction" => s.flex_column = v.starts_with("column"),
        "flex-wrap" => s.flex_wrap = v.starts_with("wrap"),
        "flex-flow" => {
            s.flex_column = v.contains("column");
            s.flex_wrap = v.contains("wrap") && !v.contains("nowrap");
        }
        "justify-content" => {
            if let Some(j) = parse_justify(v) {
                s.justify = j;
            }
        }
        "align-items" => {
            if let Some(a) = parse_align(v) {
                s.align_items = a;
            }
        }
        "align-self" => s.align_self = parse_align(v),
        "gap" | "grid-gap" => {
            let p: Vec<f32> = v
                .split_whitespace()
                .filter_map(|t| match parse_len(t, s.size, c.cw, c.ch) {
                    Some(Len::Px(n)) => Some(n),
                    _ => None,
                })
                .collect();
            match p.as_slice() {
                [a] => s.gap = (*a, *a),
                [a, b] => s.gap = (*a, *b),
                _ => {}
            }
        }
        "row-gap" => {
            if let Some(Len::Px(n)) = px(v, s) {
                s.gap.0 = n;
            }
        }
        "column-gap" => {
            if let Some(Len::Px(n)) = px(v, s) {
                s.gap.1 = n;
            }
        }
        "flex-grow" => s.flex_grow = v.parse().unwrap_or(0.0),
        "flex-shrink" => s.flex_shrink = v.parse().unwrap_or(1.0),
        "flex-basis" => s.flex_basis = px(v, s).unwrap_or(Len::Auto),
        "flex" => {
            let t: Vec<&str> = v.split_whitespace().collect();
            match t.as_slice() {
                ["none"] => {
                    s.flex_grow = 0.0;
                    s.flex_shrink = 0.0;
                }
                ["auto"] => {
                    s.flex_grow = 1.0;
                    s.flex_shrink = 1.0;
                }
                [g] if g.parse::<f32>().is_ok() => {
                    s.flex_grow = g.parse().unwrap_or(0.0);
                    s.flex_basis = Len::Px(0.0);
                }
                [g, sh, b] => {
                    s.flex_grow = g.parse().unwrap_or(0.0);
                    s.flex_shrink = sh.parse().unwrap_or(1.0);
                    s.flex_basis = px(b, s).unwrap_or(Len::Auto);
                }
                [g, sh] if sh.parse::<f32>().is_ok() => {
                    s.flex_grow = g.parse().unwrap_or(0.0);
                    s.flex_shrink = sh.parse().unwrap_or(1.0);
                    s.flex_basis = Len::Px(0.0);
                }
                _ => {}
            }
        }
        "grid-template-columns" => s.grid_cols = parse_tracks(v, s.size, c),
        "grid-template-rows" => s.grid_rows = parse_tracks(v, s.size, c),
        "grid-column" | "grid-column-end" | "grid-column-start" => {
            if let Some(i) = v.find("span") {
                s.grid_span = v[i + 4..]
                    .split_whitespace()
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(1);
            }
        }
        "animation" => {
            // name, duration, delay, timing function, iteration count, direction, in any order
            let mut times = 0;
            for t in split_top_level(v) {
                let low = t.to_ascii_lowercase().replace('_', "-");
                let secs = |x: &str| -> Option<f32> {
                    if let Some(n) = x.strip_suffix("ms") {
                        n.parse::<f32>().ok().map(|n| n / 1000.0)
                    } else {
                        x.strip_suffix('s')?.parse::<f32>().ok()
                    }
                };
                if let Some(sec) = secs(&low) {
                    if times == 0 {
                        s.anim_us = (sec * 1_000_000.0) as Micros;
                    } else {
                        s.anim_delay_us = (sec * 1_000_000.0) as i64;
                    }
                    times += 1;
                } else if low == "infinite" {
                    s.anim_iter = f32::INFINITY;
                } else if let Ok(n) = low.parse::<f32>() {
                    s.anim_iter = n;
                } else if let Some(e) = parse_ease(&low) {
                    s.anim_ease = e;
                } else if low == "alternate" || low == "alternate-reverse" {
                    s.anim_alternate = true;
                } else if matches!(
                    low.as_str(),
                    "forwards" | "backwards" | "both" | "normal" | "none" | "running"
                ) {
                } else {
                    set_animation_name(s, &low, &t);
                }
            }
        }
        "animation-name" => set_animation_name(s, &v.to_ascii_lowercase().replace('_', "-"), v),
        "animation-delay" => {
            if let Some(n) = v.strip_suffix("ms").and_then(|n| n.parse::<f32>().ok()) {
                s.anim_delay_us = (n * 1000.0) as i64;
            } else if let Some(n) = v.strip_suffix('s').and_then(|n| n.parse::<f32>().ok()) {
                s.anim_delay_us = (n * 1_000_000.0) as i64;
            }
        }
        "animation-iteration-count" => {
            s.anim_iter = if v == "infinite" {
                f32::INFINITY
            } else {
                v.parse().unwrap_or(1.0)
            };
        }
        "animation-direction" => s.anim_alternate = v.starts_with("alternate"),
        "animation-timing-function" => {
            if let Some(e) = parse_ease(&v.to_ascii_lowercase()) {
                s.anim_ease = e;
            }
        }
        "animation-duration" => {
            if let Ok(n) = v.trim_end_matches('s').parse::<f32>() {
                s.anim_us = if v.ends_with("ms") {
                    (n * 1000.0) as Micros
                } else {
                    (n * 1_000_000.0) as Micros
                };
            }
        }
        "transform" => s.transform = parse_transform(v, s.size, c),
        "transform-origin" => s.origin = parse_origin(v),
        "box-shadow" => s.box_shadow = parse_shadows(v, s.size, c),
        "text-shadow" => s.text_shadow = parse_shadows(v, s.size, c).first().copied(),
        "float" | "filter" | "grid" => {
            notes.push(k.to_string());
        }
        _ => {}
    }
}

/// Split on whitespace outside parentheses.
fn split_top_level(v: &str) -> Vec<String> {
    let (mut depth, mut cur) = (0i32, String::new());
    let mut out = Vec::new();
    for c in v.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if c.is_whitespace() && depth == 0 {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn parse_ease(v: &str) -> Option<[f32; 4]> {
    match v {
        "linear" => Some([0.0, 0.0, 1.0, 1.0]),
        "ease" => Some(EASE),
        "ease-in" => Some([0.42, 0.0, 1.0, 1.0]),
        "ease-out" => Some([0.0, 0.0, 0.58, 1.0]),
        "ease-in-out" => Some([0.42, 0.0, 0.58, 1.0]),
        _ => {
            let inner = v.strip_prefix("cubic-bezier(")?.strip_suffix(')')?;
            let n: Vec<f32> = inner
                .split(',')
                .filter_map(|x| x.trim().parse().ok())
                .collect();
            (n.len() == 4).then(|| [n[0], n[1], n[2], n[3]])
        }
    }
}

/// An animation name: one of the built-in ones (`fade`, `slide-up`, `slide-left`, `typewriter`),
/// or a `@keyframes` name (matched when the style is computed).
fn set_animation_name(s: &mut Style, low: &str, original: &str) {
    match low {
        "fade" | "fade-in" | "fadein" => s.anim = Some(Anim::Fade),
        "slide-up" | "slideup" => s.anim = Some(Anim::SlideUp),
        "slide-left" | "slideleft" | "slide-in-left" => s.anim = Some(Anim::SlideLeft),
        "typewriter" => s.anim = Some(Anim::Typewriter),
        _ => {}
    }
    s.anim_name = Some(original.trim().to_string());
}

/// The progress of a cubic Bézier timing function at linear progress `x` (0..1).
fn bezier(e: [f32; 4], x: f32) -> f32 {
    let at = |t: f32, a: f32, b: f32| {
        3.0 * (1.0 - t).powi(2) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if at(mid, e[0], e[2]) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at((lo + hi) / 2.0, e[1], e[3])
}

/// Move the style to where its `@keyframes` animation has got to.
fn apply_keyframes(s: &mut Style, parent: &Style, c: &Ctx, notes: &mut Vec<String>) {
    let Some(name) = s.anim_name.clone() else {
        return;
    };
    let Some(frames) = c.keyframes.get(&name) else {
        return;
    };
    if frames.is_empty() {
        return;
    }
    let dur = s.anim_us.max(1) as f64;
    // With no time given the title is shown finished: the end of an animation that has an end,
    // the start of one that loops for ever.
    let t = c.t.unwrap_or_else(|| {
        if s.anim_iter.is_finite() {
            (s.anim_delay_us as f64 + dur * f64::from(s.anim_iter)) as u64
        } else {
            s.anim_delay_us.max(0) as u64
        }
    });
    let elapsed = t as f64 - s.anim_delay_us as f64;
    let total = (elapsed / dur).max(0.0);
    let iters = f64::from(s.anim_iter);
    let (iter, mut p) = if total >= iters {
        // Finished: the last iteration's end state stays.
        ((iters.ceil() - 1.0).max(0.0), 1.0)
    } else {
        (total.floor(), total - total.floor())
    };
    if s.anim_alternate && (iter as u64) % 2 == 1 {
        p = 1.0 - p;
    }
    let eased = bezier(s.anim_ease, p as f32);
    // Every property the frames set.
    let mut props: Vec<String> = Vec::new();
    for (_, decls) in frames {
        for (k, _) in decls {
            if !props.contains(k) {
                props.push(k.clone());
            }
        }
    }
    for prop in props {
        let series: Vec<(f32, &str)> = frames
            .iter()
            .filter_map(|(off, d)| {
                d.iter()
                    .find(|(k, _)| *k == prop)
                    .map(|(_, v)| (*off, v.as_str()))
            })
            .collect();
        let Some(first) = series.first() else {
            continue;
        };
        let (a, b, k) = if eased <= first.0 {
            (first.1, first.1, 0.0)
        } else if let Some(last) = series.last().filter(|l| eased >= l.0) {
            (last.1, last.1, 0.0)
        } else {
            let i = series
                .iter()
                .position(|(o, _)| *o > eased)
                .unwrap_or(series.len() - 1)
                .max(1);
            let (o0, v0) = series[i - 1];
            let (o1, v1) = series[i];
            (v0, v1, ((eased - o0) / (o1 - o0).max(1e-6)).clamp(0.0, 1.0))
        };
        // Before the first frame that sets opacity or transform, the element's own style holds,
        // but a `from` that omits them means opacity 1 and no transform.
        let value = lerp_value(&prop, a, b, k, s, c);
        match (prop.as_str(), value) {
            ("opacity", Some(v)) => s.opacity = parent.opacity * v.parse::<f32>().unwrap_or(1.0),
            ("transform", _) => {
                let (from, to) = (parse_transform(a, s.size, c), parse_transform(b, s.size, c));
                s.transform = lerp_transform(&from, &to, k);
            }
            (_, Some(v)) => apply(s, &prop, &v, c, notes),
            _ => {}
        }
    }
}

/// A CSS value between `a` and `b` at `k`, as text `apply` can read; `None` when it cannot be
/// blended (then the value holds until the halfway point and then jumps).
fn lerp_value(prop: &str, a: &str, b: &str, k: f32, s: &Style, c: &Ctx) -> Option<String> {
    let mix = |x: f32, y: f32| x + (y - x) * k;
    if a == b {
        return Some(a.to_string());
    }
    // Colours.
    if let (Some(x), Some(y)) = (parse_color(a), parse_color(b)) {
        let ch = |i: usize| mix(f32::from(x[i]), f32::from(y[i])).round() as u8;
        return Some(format!(
            "rgba({}, {}, {}, {})",
            ch(0),
            ch(1),
            ch(2),
            f32::from(ch(3)) / 255.0
        ));
    }
    // Plain numbers (opacity, flex-grow...).
    if let (Ok(x), Ok(y)) = (a.parse::<f32>(), b.parse::<f32>()) {
        return Some(format!("{}", mix(x, y)));
    }
    // Lengths in the same unit.
    let (la, lb) = (
        parse_len(a, s.size, c.cw, c.ch)?,
        parse_len(b, s.size, c.cw, c.ch)?,
    );
    match (la, lb) {
        (Len::Px(x), Len::Px(y)) => Some(format!("{}px", mix(x, y))),
        (Len::Pct(x), Len::Pct(y)) => Some(format!("{}%", mix(x, y))),
        _ => {
            let _ = prop;
            Some(if k < 0.5 { a } else { b }.to_string())
        }
    }
}

fn lerp_transform(from: &[TOp], to: &[TOp], k: f32) -> Vec<TOp> {
    let identity = |op: &TOp| match op {
        TOp::Translate(..) => TOp::Translate(Len::Px(0.0), Len::Px(0.0)),
        TOp::Rotate(_) => TOp::Rotate(0.0),
        TOp::Scale(..) => TOp::Scale(1.0, 1.0),
        TOp::Skew(..) => TOp::Skew(0.0, 0.0),
    };
    let n = from.len().max(to.len());
    let mix = |x: f32, y: f32| x + (y - x) * k;
    let mixl = |x: Len, y: Len| match (x, y) {
        (Len::Px(a), Len::Px(b)) => Len::Px(mix(a, b)),
        (Len::Pct(a), Len::Pct(b)) => Len::Pct(mix(a, b)),
        // A zero length is zero in any unit.
        (Len::Px(0.0), Len::Pct(b)) => Len::Pct(mix(0.0, b)),
        (Len::Pct(a), Len::Px(0.0)) => Len::Pct(mix(a, 0.0)),
        (a, b) => {
            if k < 0.5 {
                a
            } else {
                b
            }
        }
    };
    (0..n)
        .map(|i| {
            let (a, b) = (from.get(i).cloned(), to.get(i).cloned());
            let (a, b) = match (a, b) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) => (a.clone(), identity(&a)),
                (None, Some(b)) => (identity(&b), b),
                (None, None) => unreachable!(),
            };
            match (a, b) {
                (TOp::Translate(ax, ay), TOp::Translate(bx, by)) => {
                    TOp::Translate(mixl(ax, bx), mixl(ay, by))
                }
                (TOp::Rotate(a), TOp::Rotate(b)) => TOp::Rotate(mix(a, b)),
                (TOp::Scale(ax, ay), TOp::Scale(bx, by)) => TOp::Scale(mix(ax, bx), mix(ay, by)),
                (TOp::Skew(ax, ay), TOp::Skew(bx, by)) => TOp::Skew(mix(ax, bx), mix(ay, by)),
                (a, b) => {
                    if k < 0.5 {
                        a
                    } else {
                        b
                    }
                }
            }
        })
        .collect()
}

/// The functions of a `transform` value, in order.
fn parse_transform(v: &str, font: f32, c: &Ctx) -> Vec<TOp> {
    let mut out = Vec::new();
    let mut rest = v.trim();
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().to_ascii_lowercase();
        let Some(close) = rest[open..].find(')') else {
            break;
        };
        let args: Vec<&str> = rest[open + 1..open + close]
            .split([',', ' '])
            .filter(|a| !a.is_empty())
            .collect();
        rest = rest[open + close + 1..].trim_start();
        let len = |a: &str| parse_len(a, font, c.cw, c.ch).unwrap_or(Len::Px(0.0));
        let deg = |a: &str| -> f32 {
            let a = a.trim();
            if let Some(n) = a.strip_suffix("deg") {
                n.parse().unwrap_or(0.0)
            } else if let Some(n) = a.strip_suffix("rad") {
                n.parse::<f32>().unwrap_or(0.0).to_degrees()
            } else if let Some(n) = a.strip_suffix("turn") {
                n.parse::<f32>().unwrap_or(0.0) * 360.0
            } else {
                a.parse().unwrap_or(0.0)
            }
        };
        let num = |a: &str| a.parse::<f32>().unwrap_or(1.0);
        match (name.as_str(), args.as_slice()) {
            ("translate", [x]) => out.push(TOp::Translate(len(x), Len::Px(0.0))),
            ("translate", [x, y]) => out.push(TOp::Translate(len(x), len(y))),
            ("translatex", [x]) => out.push(TOp::Translate(len(x), Len::Px(0.0))),
            ("translatey", [y]) => out.push(TOp::Translate(Len::Px(0.0), len(y))),
            ("rotate", [a]) => out.push(TOp::Rotate(deg(a))),
            ("scale", [k]) => out.push(TOp::Scale(num(k), num(k))),
            ("scale", [x, y]) => out.push(TOp::Scale(num(x), num(y))),
            ("scalex", [x]) => out.push(TOp::Scale(num(x), 1.0)),
            ("scaley", [y]) => out.push(TOp::Scale(1.0, num(y))),
            ("skew", [x]) => out.push(TOp::Skew(deg(x), 0.0)),
            ("skew", [x, y]) => out.push(TOp::Skew(deg(x), deg(y))),
            ("skewx", [x]) => out.push(TOp::Skew(deg(x), 0.0)),
            ("skewy", [y]) => out.push(TOp::Skew(0.0, deg(y))),
            _ => {}
        }
    }
    out
}

fn parse_origin(v: &str) -> (f32, f32) {
    let part = |t: &str, other: bool| -> Option<f32> {
        match t {
            "left" | "top" => Some(0.0),
            "right" | "bottom" => Some(1.0),
            "center" => Some(0.5),
            t if t.ends_with('%') => t[..t.len() - 1].parse::<f32>().ok().map(|p| p / 100.0),
            _ => {
                let _ = other;
                None
            }
        }
    };
    let toks: Vec<&str> = v.split_whitespace().collect();
    match toks.as_slice() {
        [a] => match *a {
            "top" | "bottom" => (0.5, part(a, true).unwrap_or(0.5)),
            _ => (part(a, false).unwrap_or(0.5), 0.5),
        },
        [a, b] => {
            // `top left` is allowed: the keywords say which axis they mean.
            if matches!(*a, "top" | "bottom") && matches!(*b, "left" | "right") {
                (part(b, false).unwrap_or(0.5), part(a, true).unwrap_or(0.5))
            } else {
                (part(a, false).unwrap_or(0.5), part(b, true).unwrap_or(0.5))
            }
        }
        _ => (0.5, 0.5),
    }
}

fn tag_defaults(tag: &str, s: &mut Style) {
    match tag {
        "h1" => {
            s.size *= 2.0;
            s.bold = true;
            s.margin = [s.size * 0.33, 0.0, s.size * 0.33, 0.0];
        }
        "h2" => {
            s.size *= 1.5;
            s.bold = true;
            s.margin = [s.size * 0.33, 0.0, s.size * 0.33, 0.0];
        }
        "h3" => {
            s.size *= 1.17;
            s.bold = true;
            s.margin = [s.size * 0.33, 0.0, s.size * 0.33, 0.0];
        }
        "p" => s.margin = [s.size, 0.0, s.size, 0.0],
        "b" | "strong" => s.bold = true,
        "i" | "em" => s.italic = true,
        "u" => s.underline = true,
        _ => {}
    }
}

fn compute(e: &El, parent: &Style, rules: &[Rule], c: &Ctx, notes: &mut Vec<String>) -> Style {
    let mut s = Style::child_of(parent);
    tag_defaults(&e.tag, &mut s);
    let mut hit: Vec<&Rule> = rules.iter().filter(|r| r.selector.matches(e)).collect();
    hit.sort_by_key(|r| (r.selector.specificity(), r.order));
    for r in hit {
        for (k, v) in &r.decls {
            apply(&mut s, k, v, c, notes);
        }
    }
    for (k, v) in parse_decls(&e.style) {
        apply(&mut s, &k, &v, c, notes);
    }
    apply_keyframes(&mut s, parent, c, notes);
    s
}

// ---- layout -----------------------------------------------------------------------------------

/// A flex or grid child: an element with its computed style, or a run of loose text.
#[allow(clippy::large_enum_variant)] // short-lived, a handful per container
enum Item<'a> {
    El(&'a El, Style),
    Text(&'a [Node]),
}

#[derive(Clone, Debug)]
struct Word {
    text: String,
    w: f32,
    style: Style,
}

#[derive(Debug)]
struct Line {
    words: Vec<(f32, Word)>, // x offset within the line
    w: f32,
    h: f32,
    ascent: f32,
}

#[derive(Debug)]
enum Content {
    Blocks(Vec<LBox>),
    Lines(Vec<Line>),
    Image(std::sync::Arc<Img>),
}

#[derive(Debug)]
struct LBox {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    style: Style,
    content: Content,
}

/// Web fonts loaded for the render in progress, by family name (lower case).
type FaceMap = std::collections::HashMap<String, (Option<&'static Font>, Option<&'static Font>)>;

thread_local! {
    static FACES: std::cell::RefCell<FaceMap> = std::cell::RefCell::new(FaceMap::new());
}

/// Fonts already read from a file or data URL, kept for the life of the process (a title that
/// animates renders every frame; the font is loaded once).
fn font_cache(
) -> &'static std::sync::Mutex<std::collections::HashMap<String, Option<&'static Font>>> {
    static C: OnceLock<std::sync::Mutex<std::collections::HashMap<String, Option<&'static Font>>>> =
        OnceLock::new();
    C.get_or_init(Default::default)
}

/// Loads the `@font-face` fonts for one render and takes them away again when dropped.
struct FaceGuard;

impl FaceGuard {
    fn load(faces: &[FontFace], ctx: &Ctx) -> FaceGuard {
        let mut map = FaceMap::new();
        for f in faces {
            let key = format!("{:?}|{}", ctx.base, f.src);
            let font = {
                let mut cache = font_cache().lock().expect("font cache");
                *cache.entry(key).or_insert_with(|| {
                    source_bytes(&f.src, ctx.base.as_deref())
                        .and_then(font_file)
                        .and_then(|b| Font::from_bytes(b, FontSettings::default()).ok())
                        .map(|font| &*Box::leak(Box::new(font)))
                })
            };
            let slot = map.entry(f.family.clone()).or_default();
            if f.bold {
                slot.1 = font.or(slot.1);
            } else {
                slot.0 = font.or(slot.0);
            }
        }
        FACES.with(|c| *c.borrow_mut() = map);
        FaceGuard
    }
}

impl Drop for FaceGuard {
    fn drop(&mut self) {
        FACES.with(|c| c.borrow_mut().clear());
    }
}

fn font_of(s: &Style) -> &'static Font {
    for fam in &s.families {
        let hit = FACES.with(|c| {
            c.borrow().get(fam).and_then(|(regular, bold)| {
                if s.bold {
                    bold.or(*regular)
                } else {
                    regular.or(*bold)
                }
            })
        });
        if let Some(f) = hit.or_else(|| crate::fonts::lookup(fam, s.bold)) {
            return f;
        }
    }
    base_font(s.bold)
}

fn base_font(bold: bool) -> &'static Font {
    if bold {
        &fonts().bold
    } else {
        &fonts().regular
    }
}

/// The font that draws `ch` in this style: the title's own families (a bundled family tries its
/// Latin, Latin Extended and Cyrillic subsets in turn), then the bundled Noto Sans (Latin, Greek,
/// Cyrillic, Vietnamese), then a platform font that has the letter; a letter nobody has is drawn
/// from the first font so the line keeps its width.
fn font_for(s: &Style, ch: char) -> Face {
    let first = font_of(s);
    if first.lookup_glyph_index(ch) != 0 || ch.is_whitespace() || ch.is_control() {
        return first.into();
    }
    for fam in &s.families {
        let faced = FACES.with(|c| c.borrow().contains_key(fam));
        if faced {
            continue;
        }
        if let Some(stack) = crate::fonts::stack_for(fam, s.bold) {
            if let Some(f) = stack.iter().find(|f| f.lookup_glyph_index(ch) != 0) {
                return (*f).into();
            }
        }
    }
    let noto = base_font(s.bold);
    if noto.lookup_glyph_index(ch) != 0 {
        return noto.into();
    }
    crate::fonts::system_glyph_font(ch).unwrap_or(first.into())
}

fn text_w(text: &str, s: &Style) -> f32 {
    text.chars()
        .map(|ch| font_for(s, ch).metrics(ch, s.size).advance_width + s.spacing)
        .sum()
}

fn resolve(l: Len, basis: f32) -> Option<f32> {
    match l {
        Len::Auto => None,
        Len::Px(n) => Some(n),
        Len::Pct(p) => Some(basis * p / 100.0),
        Len::Mix(px, p) => Some(px + basis * p / 100.0),
    }
}

/// The inline pieces of a run of children, with a character budget for `typewriter`.
struct Collector<'a> {
    rules: &'a [Rule],
    ctx: &'a Ctx,
    notes: &'a mut Vec<String>,
    t: Option<Micros>,
}

#[derive(Debug)]
enum Piece {
    Word(Word),
    Space(Style),
    Break,
}

fn total_chars(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .map(|n| match n {
            Node::Text(t) => t.chars().filter(|c| !c.is_whitespace()).count(),
            Node::El(e) => total_chars(&e.children),
        })
        .sum()
}

impl Collector<'_> {
    fn collect(
        &mut self,
        nodes: &[Node],
        st: &Style,
        budget: &mut Option<usize>,
        out: &mut Vec<Piece>,
    ) {
        for n in nodes {
            match n {
                Node::Text(t) => {
                    let mut it = t.split_whitespace().peekable();
                    if t.starts_with(char::is_whitespace) {
                        out.push(Piece::Space(st.clone()));
                    }
                    while let Some(w) = it.next() {
                        let mut word: String = w.to_string();
                        if let Some(b) = budget.as_mut() {
                            let n = word.chars().count().min(*b);
                            word = word.chars().take(n).collect();
                            *b -= n;
                        }
                        // Chinese and Japanese have no spaces: each piece may start a line.
                        for part in studio_sysfont::segments(&word) {
                            out.push(Piece::Word(Word {
                                w: text_w(part, st),
                                text: part.to_string(),
                                style: st.clone(),
                            }));
                        }
                        if it.peek().is_some() || t.ends_with(char::is_whitespace) {
                            out.push(Piece::Space(st.clone()));
                        }
                    }
                }
                Node::El(e) if e.tag == "br" => out.push(Piece::Break),
                Node::El(e) => {
                    let mut s = compute(e, st, self.rules, self.ctx, self.notes);
                    if s.hidden {
                        continue;
                    }
                    let p = anim_progress(&s, self.t);
                    s.opacity *= anim_opacity(&s, p);
                    let mut own = if s.anim == Some(Anim::Typewriter) {
                        Some((total_chars(&e.children) as f32 * p).ceil() as usize)
                    } else {
                        None
                    };
                    if own.is_some() {
                        self.collect(&e.children, &s, &mut own, out);
                    } else {
                        self.collect(&e.children, &s, budget, out);
                    }
                }
            }
        }
    }
}

fn anim_progress(s: &Style, t: Option<Micros>) -> f32 {
    match (s.anim, t) {
        (None, _) | (_, None) => 1.0,
        (Some(_), Some(t)) => (t as f32 / s.anim_us.max(1) as f32).clamp(0.0, 1.0),
    }
}

fn anim_opacity(s: &Style, p: f32) -> f32 {
    match s.anim {
        Some(Anim::Fade | Anim::SlideUp | Anim::SlideLeft) => p,
        _ => 1.0,
    }
}

struct Layouter<'a> {
    rules: &'a [Rule],
    ctx: Ctx,
    notes: Vec<String>,
    t: Option<Micros>,
}

impl Layouter<'_> {
    fn lines(&mut self, pieces: Vec<Piece>, st: &Style, avail: f32) -> Vec<Line> {
        let mut lines: Vec<Line> = Vec::new();
        let mut cur: Vec<(f32, Word)> = Vec::new();
        let mut x = 0.0f32;
        let mut pending_space: Option<f32> = None;
        let finish =
            |cur: &mut Vec<(f32, Word)>, x: &mut f32, lines: &mut Vec<Line>, base: &Style| {
                let h = cur
                    .iter()
                    .map(|(_, w)| w.style.size * w.style.line_height)
                    .fold(base.size * base.line_height, f32::max);
                let h = if cur.is_empty() {
                    base.size * base.line_height
                } else {
                    h
                };
                let ascent = cur
                    .iter()
                    .map(|(_, w)| {
                        let m = font_of(&w.style).horizontal_line_metrics(w.style.size);
                        let a = m.map_or(w.style.size * 0.9, |m| m.ascent);
                        let lh = m.map_or(w.style.size * 1.2, |m| m.ascent - m.descent);
                        a + (w.style.size * w.style.line_height - lh) / 2.0
                    })
                    .fold(0.0, f32::max);
                lines.push(Line {
                    words: std::mem::take(cur),
                    w: *x,
                    h,
                    ascent,
                });
                *x = 0.0;
            };
        for p in pieces {
            match p {
                Piece::Space(s) => {
                    if !cur.is_empty() {
                        pending_space = Some(text_w(" ", &s));
                    }
                }
                Piece::Break => {
                    finish(&mut cur, &mut x, &mut lines, st);
                    pending_space = None;
                }
                Piece::Word(w) => {
                    let gap = pending_space.take().unwrap_or(0.0);
                    if !cur.is_empty() && x + gap + w.w > avail + 0.01 {
                        finish(&mut cur, &mut x, &mut lines, st);
                        cur.push((0.0, w.clone()));
                        x = w.w;
                    } else {
                        let at = if cur.is_empty() { 0.0 } else { x + gap };
                        cur.push((at, w.clone()));
                        x = at + w.w;
                    }
                }
            }
        }
        if !cur.is_empty() {
            finish(&mut cur, &mut x, &mut lines, st);
        }
        lines
    }

    /// Lay out `nodes` as the content of a box whose border box starts at (`x`, `y`).
    #[allow(clippy::too_many_arguments)] // a layout pass: box position, room, and sizing mode
    fn block(
        &mut self,
        nodes: &[Node],
        st: Style,
        x: f32,
        y: f32,
        avail: f32,
        shrink: bool,
        own_w: Option<f32>,
    ) -> LBox {
        let pad = st.padding;
        let bw = st.border_w;
        let chrome_x = pad[1] + pad[3] + 2.0 * bw;
        let chrome_y = pad[0] + pad[2] + 2.0 * bw;
        let max_w = resolve(st.max_width, avail);
        let mut w = own_w
            .or_else(|| resolve(st.width, avail))
            .unwrap_or(avail - st.margin[1] - st.margin[3]);
        let fixed_w = own_w.is_some() || st.width != Len::Auto;
        if let Some(m) = max_w {
            w = w.min(m);
        }
        let want_shrink = shrink && !fixed_w;
        let mut inner_w = (w - chrome_x).max(0.0);
        let cx = x + pad[3] + bw;
        let cy = y + pad[0] + bw;

        // Children: inline runs become lines, block children stack.
        let has_block = nodes
            .iter()
            .any(|n| matches!(n, Node::El(e) if self.is_block(e)));
        let cont_h = resolve(st.height, self.ctx.ch).map(|h| (h - chrome_y).max(0.0));
        let (content, content_h, content_w) = if st.display != Display::Block {
            self.flex_or_grid(
                nodes,
                &st,
                (cx, cy),
                if want_shrink { 1.0e6 } else { inner_w },
                want_shrink,
                cont_h,
            )
        } else if has_block {
            let mut boxes = Vec::new();
            let mut yy = cy;
            let mut widest = 0.0f32;
            let mut i = 0;
            let mut abs_pending: Vec<&El> = Vec::new();
            while i < nodes.len() {
                match &nodes[i] {
                    Node::El(e) if self.is_block(e) => {
                        let es = compute(e, &st, self.rules, &self.ctx, &mut self.notes);
                        if es.hidden {
                            i += 1;
                            continue;
                        }
                        if es.absolute {
                            abs_pending.push(e);
                            i += 1;
                            continue;
                        }
                        let (b, mt, mb) = self.child_block(e, es, cx, yy, inner_w, want_shrink);
                        yy = b.y + b.h + mb;
                        let _ = mt;
                        widest = widest.max(b.w);
                        boxes.push(b);
                        i += 1;
                    }
                    _ => {
                        // A run of inline children up to the next block.
                        let start = i;
                        while i < nodes.len()
                            && !matches!(&nodes[i], Node::El(e) if self.is_block(e))
                        {
                            i += 1;
                        }
                        let run = &nodes[start..i];
                        if run
                            .iter()
                            .all(|n| matches!(n, Node::Text(t) if t.trim().is_empty()))
                        {
                            continue;
                        }
                        let (lines, h, lw) =
                            self.inline(run, &st, if want_shrink { 1.0e6 } else { inner_w });
                        let ph = Style {
                            ..Style::child_of(&st)
                        };
                        boxes.push(LBox {
                            x: cx,
                            y: yy,
                            w: lw,
                            h,
                            style: ph,
                            content: Content::Lines(lines),
                        });
                        yy += h;
                        widest = widest.max(lw);
                    }
                }
            }
            for e in abs_pending {
                let es = compute(e, &st, self.rules, &self.ctx, &mut self.notes);
                let b = self.absolute(e, es, cx, yy);
                boxes.push(b);
            }
            (Content::Blocks(boxes), yy - cy, widest)
        } else {
            let (lines, h, lw) = self.inline(nodes, &st, if want_shrink { 1.0e6 } else { inner_w });
            (Content::Lines(lines), h, lw)
        };
        if want_shrink {
            let target = content_w + chrome_x;
            w = target.min(max_w.unwrap_or(avail)).min(avail);
            inner_w = (w - chrome_x).max(0.0);
            // Re-lay out at the final width so alignment and wrapping match.
            return self.block(
                nodes,
                st,
                x,
                y,
                avail,
                false,
                Some(w.max(inner_w + chrome_x)),
            );
        }
        let h = resolve(st.height, self.ctx.ch).unwrap_or(content_h + chrome_y);
        LBox {
            x,
            y,
            w,
            h,
            style: st,
            content,
        }
    }

    /// The width an item wants (margins included) when nothing limits it.
    fn item_width(&mut self, it: &Item, parent: &Style, avail: f32) -> f32 {
        match it {
            Item::El(e, es) if e.tag == "img" => {
                let b = self.image_box(e, es.clone(), 0.0, 0.0, avail);
                b.w + es.margin[1] + es.margin[3]
            }
            Item::El(e, es) => {
                let b = self.block(&e.children, es.clone(), 0.0, 0.0, avail, true, None);
                b.w + es.margin[1] + es.margin[3]
            }
            Item::Text(n) => {
                self.block(n, Style::child_of(parent), 0.0, 0.0, avail, true, None)
                    .w
            }
        }
    }

    /// Lay an item out in a box `outer_w` wide (margins included) at (x, y): the box, and the
    /// margins above and below it.
    fn item_place(
        &mut self,
        it: &Item,
        parent: &Style,
        x: f32,
        y: f32,
        outer_w: f32,
    ) -> (LBox, f32, f32) {
        match it {
            Item::El(e, es) if e.tag == "img" => {
                let b = self.image_box(e, es.clone(), x + es.margin[3], y + es.margin[0], outer_w);
                (b, es.margin[0], es.margin[2])
            }
            Item::El(e, es) => {
                let mut es2 = es.clone();
                es2.width = Len::Px((outer_w - es.margin[1] - es.margin[3]).max(0.0));
                self.child_block(e, es2, x, y, outer_w, false)
            }
            Item::Text(n) => {
                let b = self.block(
                    n,
                    Style::child_of(parent),
                    x,
                    y,
                    outer_w,
                    false,
                    Some(outer_w),
                );
                (b, 0.0, 0.0)
            }
        }
    }

    fn item_style<'a>(it: &'a Item, parent: &'a Style) -> &'a Style {
        match it {
            Item::El(_, es) => es,
            Item::Text(_) => parent,
        }
    }

    /// A flex or grid container's children: the boxes, the height they take and the width.
    fn flex_or_grid(
        &mut self,
        nodes: &[Node],
        st: &Style,
        (cx, cy): (f32, f32),
        inner_w: f32,
        shrink: bool,
        cont_h: Option<f32>,
    ) -> (Content, f32, f32) {
        let mut items: Vec<Item> = Vec::new();
        let mut absolute: Vec<(&El, Style)> = Vec::new();
        for n in nodes {
            match n {
                Node::El(e) if e.tag == "br" => {}
                Node::El(e) => {
                    let es = compute(e, st, self.rules, &self.ctx, &mut self.notes);
                    if es.hidden {
                        continue;
                    }
                    if es.absolute {
                        absolute.push((e, es));
                    } else {
                        items.push(Item::El(e, es));
                    }
                }
                Node::Text(t) if !t.trim().is_empty() => {
                    items.push(Item::Text(std::slice::from_ref(n)))
                }
                Node::Text(_) => {}
            }
        }
        let (mut boxes, h, w) = if st.display == Display::Grid {
            self.grid(&items, st, (cx, cy), inner_w, shrink, cont_h)
        } else if st.flex_column {
            self.flex_column(&items, st, (cx, cy), inner_w, shrink, cont_h)
        } else if st.flex_wrap && !shrink {
            self.flex_row_wrap(&items, st, (cx, cy), inner_w)
        } else {
            self.flex_row(&items, st, (cx, cy), inner_w, shrink, cont_h)
        };
        for (e, es) in absolute {
            boxes.push(self.absolute(e, es, cx, cy));
        }
        (Content::Blocks(boxes), h, w)
    }

    /// The width a flex item asks for along the row (margins included): its basis or width, or
    /// as much as its content wants.
    fn flex_base(&mut self, it: &Item, st: &Style, inner_w: f32, shrink: bool) -> f32 {
        let es = Self::item_style(it, st);
        let margins = es.margin[1] + es.margin[3];
        match (resolve(es.flex_basis, inner_w), resolve(es.width, inner_w)) {
            (Some(b), _) => b + margins,
            (None, Some(w)) => w + margins,
            _ => self.item_width(it, st, if shrink { 1.0e6 } else { inner_w }),
        }
    }

    /// A row that breaks onto new lines when its items do not fit: each line is its own flex
    /// row, stacked with the row gap.
    fn flex_row_wrap(
        &mut self,
        items: &[Item],
        st: &Style,
        (cx, cy): (f32, f32),
        inner_w: f32,
    ) -> (Vec<LBox>, f32, f32) {
        let gap = st.gap.1;
        let mut lines: Vec<std::ops::Range<usize>> = Vec::new();
        let (mut start, mut used) = (0usize, 0.0f32);
        for (i, it) in items.iter().enumerate() {
            let b = self.flex_base(it, st, inner_w, false);
            let want = if i == start { b } else { used + gap + b };
            if i > start && want > inner_w {
                lines.push(start..i);
                start = i;
                used = b;
            } else {
                used = want;
            }
        }
        if start < items.len() {
            lines.push(start..items.len());
        }
        let (mut boxes, mut y, mut widest) = (Vec::new(), cy, 0.0f32);
        for (n, line) in lines.iter().enumerate() {
            if n > 0 {
                y += st.gap.0;
            }
            let (b, h, w) = self.flex_row(&items[line.clone()], st, (cx, y), inner_w, false, None);
            boxes.extend(b);
            y += h;
            widest = widest.max(w);
        }
        (boxes, y - cy, widest)
    }

    fn flex_row(
        &mut self,
        items: &[Item],
        st: &Style,
        (cx, cy): (f32, f32),
        inner_w: f32,
        shrink: bool,
        cont_h: Option<f32>,
    ) -> (Vec<LBox>, f32, f32) {
        let n = items.len();
        if n == 0 {
            return (Vec::new(), cont_h.unwrap_or(0.0), 0.0);
        }
        let gap = st.gap.1;
        // Each item's wish.
        let mut base = Vec::with_capacity(n);
        for it in items {
            base.push(self.flex_base(it, st, inner_w, shrink));
        }
        let gaps = gap * (n - 1) as f32;
        let total: f32 = base.iter().sum::<f32>() + gaps;
        let mut widths = base.clone();
        let mut free = if shrink { 0.0 } else { inner_w - total };
        if free > 0.0 {
            let grow: f32 = items
                .iter()
                .map(|i| Self::item_style(i, st).flex_grow)
                .sum();
            if grow > 0.0 {
                for (w, it) in widths.iter_mut().zip(items) {
                    *w += free * Self::item_style(it, st).flex_grow / grow;
                }
                free = 0.0;
            }
        } else if free < 0.0 {
            let weight: f32 = items
                .iter()
                .zip(&base)
                .map(|(i, b)| Self::item_style(i, st).flex_shrink * b)
                .sum();
            if weight > 0.0 {
                for ((w, b), it) in widths.iter_mut().zip(&base).zip(items) {
                    *w = (*b + free * Self::item_style(it, st).flex_shrink * b / weight).max(0.0);
                }
            }
            free = 0.0;
        }
        let (start, between) = match st.justify {
            Justify::Start => (0.0, 0.0),
            Justify::Center => (free / 2.0, 0.0),
            Justify::End => (free, 0.0),
            Justify::Between if n > 1 => (0.0, free / (n - 1) as f32),
            Justify::Between => (0.0, 0.0),
            Justify::Around => (free / (2 * n) as f32, free / n as f32),
            Justify::Evenly => (free / (n + 1) as f32, free / (n + 1) as f32),
        };
        // Lay each out at its width, then line them up across.
        let mut placed: Vec<(LBox, f32, f32)> = Vec::with_capacity(n);
        let mut x = cx + start;
        for (it, w) in items.iter().zip(&widths) {
            placed.push(self.item_place(it, st, x, cy, *w));
            x += w + gap + between;
        }
        let line_h = cont_h.unwrap_or_else(|| {
            placed
                .iter()
                .map(|(b, mt, mb)| b.h + mt + mb)
                .fold(0.0, f32::max)
        });
        for (it, (b, mt, mb)) in items.iter().zip(placed.iter_mut()) {
            let es = Self::item_style(it, st);
            let align = es.align_self.unwrap_or(st.align_items);
            let room = (line_h - *mt - *mb - b.h).max(0.0);
            match align {
                AlignItems::Stretch
                    if es.height == Len::Auto && matches!(it, Item::El(e, _) if e.tag != "img") =>
                {
                    b.h = (line_h - *mt - *mb).max(0.0);
                }
                AlignItems::Center => shift(b, 0.0, room / 2.0),
                AlignItems::End => shift(b, 0.0, room),
                _ => {}
            }
        }
        let used: f32 = widths.iter().sum::<f32>() + gaps;
        (
            placed.into_iter().map(|(b, _, _)| b).collect(),
            line_h,
            used,
        )
    }

    fn flex_column(
        &mut self,
        items: &[Item],
        st: &Style,
        (cx, cy): (f32, f32),
        inner_w: f32,
        shrink: bool,
        cont_h: Option<f32>,
    ) -> (Vec<LBox>, f32, f32) {
        let n = items.len();
        if n == 0 {
            return (Vec::new(), cont_h.unwrap_or(0.0), 0.0);
        }
        let gap = st.gap.0;
        // Widest item, for a container that shrinks to fit; items stretch to the container.
        let widest = if shrink {
            let mut m = 0.0f32;
            for it in items {
                m = m.max(self.item_width(it, st, 1.0e6));
            }
            m
        } else {
            inner_w
        };
        let mut placed: Vec<(LBox, f32, f32)> = Vec::with_capacity(n);
        let mut y = cy;
        for it in items {
            let es = Self::item_style(it, st);
            let align = es.align_self.unwrap_or(st.align_items);
            let outer_w = if align == AlignItems::Stretch || resolve(es.width, widest).is_some() {
                widest
            } else {
                self.item_width(it, st, widest).min(widest)
            };
            let (mut b, mt, mb) = self.item_place(it, st, cx, y, outer_w);
            let free_w = (widest - outer_w).max(0.0);
            match align {
                AlignItems::Center => shift(&mut b, free_w / 2.0, 0.0),
                AlignItems::End => shift(&mut b, free_w, 0.0),
                _ => {}
            }
            y = b.y + b.h + mb + gap;
            placed.push((b, mt, mb));
        }
        let natural: f32 =
            placed.iter().map(|(b, mt, mb)| b.h + mt + mb).sum::<f32>() + gap * (n - 1) as f32;
        let mut height = natural;
        if let Some(ch) = cont_h {
            let free = ch - natural;
            height = ch;
            let grow: f32 = items
                .iter()
                .map(|i| Self::item_style(i, st).flex_grow)
                .sum();
            if free > 0.0 && grow > 0.0 {
                // Growing items take the space; everything after them moves down.
                let mut moved = 0.0;
                for (it, (b, _, _)) in items.iter().zip(placed.iter_mut()) {
                    shift(b, 0.0, moved);
                    let g = Self::item_style(it, st).flex_grow;
                    let add = free * g / grow;
                    b.h += add;
                    moved += add;
                }
            } else if free > 0.0 {
                let (start_off, extra_between) = match st.justify {
                    Justify::Start => (0.0, 0.0),
                    Justify::Center => (free / 2.0, 0.0),
                    Justify::End => (free, 0.0),
                    Justify::Between if n > 1 => (0.0, free / (n - 1) as f32),
                    Justify::Between => (0.0, 0.0),
                    Justify::Around => (free / (2 * n) as f32, free / n as f32),
                    Justify::Evenly => (free / (n + 1) as f32, free / (n + 1) as f32),
                };
                for (i, (b, _, _)) in placed.iter_mut().enumerate() {
                    shift(b, 0.0, start_off + extra_between * i as f32);
                }
            }
        }
        (
            placed.into_iter().map(|(b, _, _)| b).collect(),
            height,
            widest,
        )
    }

    fn grid(
        &mut self,
        items: &[Item],
        st: &Style,
        (cx, cy): (f32, f32),
        inner_w: f32,
        shrink: bool,
        cont_h: Option<f32>,
    ) -> (Vec<LBox>, f32, f32) {
        let cols: Vec<Track> = if st.grid_cols.is_empty() {
            vec![Track::Fr(1.0)]
        } else {
            st.grid_cols.clone()
        };
        let ncols = cols.len();
        let (row_gap, col_gap) = st.gap;
        // Which cells each item covers, in order.
        let mut spots: Vec<(usize, usize, usize)> = Vec::with_capacity(items.len()); // row, col, span
        let (mut row, mut col) = (0usize, 0usize);
        for it in items {
            let span = Self::item_style(it, st).grid_span.clamp(1, ncols);
            if col + span > ncols {
                row += 1;
                col = 0;
            }
            spots.push((row, col, span));
            col += span;
            if col >= ncols {
                row += 1;
                col = 0;
            }
        }
        let nrows = spots.iter().map(|s| s.0).max().map_or(0, |r| r + 1);
        // Column widths: fixed first, then what the content of `auto` columns needs, then the
        // rest shared by the `fr` columns.
        let mut widths = vec![0.0f32; ncols];
        let wish: Vec<f32> = items
            .iter()
            .zip(&spots)
            .map(|(it, _)| self.item_width(it, st, if shrink { 1.0e6 } else { inner_w }))
            .collect();
        let content_w = |c: usize| -> f32 {
            spots
                .iter()
                .zip(&wish)
                .filter(|(s, _)| s.2 == 1 && s.1 == c)
                .map(|(_, w)| *w)
                .fold(0.0, f32::max)
        };
        let mut fr_total = 0.0;
        for (c, t) in cols.iter().enumerate() {
            match t {
                Track::Px(n) => widths[c] = *n,
                Track::Pct(p) => widths[c] = inner_w * p / 100.0,
                Track::Auto => widths[c] = content_w(c),
                Track::Fr(f) => fr_total += f,
            }
        }
        let gaps_w = col_gap * (ncols - 1) as f32;
        if fr_total > 0.0 {
            if shrink {
                // No room to share: each fr column is as wide as its widest item per share.
                let per = cols
                    .iter()
                    .enumerate()
                    .filter_map(|(c, t)| match t {
                        Track::Fr(f) => Some(content_w(c) / f.max(0.01)),
                        _ => None,
                    })
                    .fold(0.0, f32::max);
                for (c, t) in cols.iter().enumerate() {
                    if let Track::Fr(f) = t {
                        widths[c] = per * f;
                    }
                }
            } else {
                let used: f32 = widths.iter().sum::<f32>() + gaps_w;
                let left = (inner_w - used).max(0.0);
                for (c, t) in cols.iter().enumerate() {
                    if let Track::Fr(f) = t {
                        widths[c] = left * f / fr_total;
                    }
                }
            }
        }
        let xs: Vec<f32> = {
            let mut acc = 0.0;
            widths
                .iter()
                .map(|w| {
                    let x = acc;
                    acc += w + col_gap;
                    x
                })
                .collect()
        };
        // Lay each item out in its cell at the origin to learn its height.
        let mut laid: Vec<(LBox, f32, f32)> = Vec::with_capacity(items.len());
        for (it, &(_, c, span)) in items.iter().zip(&spots) {
            let w: f32 = widths[c..c + span].iter().sum::<f32>() + col_gap * (span - 1) as f32;
            let es = Self::item_style(it, st);
            let align = es.align_self.unwrap_or(st.align_items);
            let outer_w = if align == AlignItems::Stretch || resolve(es.width, w).is_some() {
                w
            } else {
                self.item_width(it, st, w).min(w)
            };
            laid.push(self.item_place(it, st, 0.0, 0.0, outer_w));
        }
        let mut heights = vec![0.0f32; nrows];
        for ((b, mt, mb), s) in laid.iter().zip(&spots) {
            heights[s.0] = heights[s.0].max(b.h + mt + mb);
        }
        for (r, t) in st.grid_rows.iter().enumerate().take(nrows) {
            match t {
                Track::Px(n) => heights[r] = *n,
                Track::Pct(p) => heights[r] = cont_h.unwrap_or(0.0) * p / 100.0,
                _ => {}
            }
        }
        let fr_rows: Vec<(usize, f32)> = st
            .grid_rows
            .iter()
            .enumerate()
            .take(nrows)
            .filter_map(|(r, t)| match t {
                Track::Fr(f) => Some((r, *f)),
                _ => None,
            })
            .collect();
        if let (Some(ch), false) = (cont_h, fr_rows.is_empty()) {
            let fixed: f32 = heights
                .iter()
                .enumerate()
                .filter(|(r, _)| !fr_rows.iter().any(|(fr, _)| fr == r))
                .map(|(_, h)| *h)
                .sum::<f32>()
                + row_gap * nrows.saturating_sub(1) as f32;
            let total_fr: f32 = fr_rows.iter().map(|(_, f)| f).sum();
            for (r, f) in &fr_rows {
                heights[*r] = ((ch - fixed).max(0.0) * f / total_fr).max(0.0);
            }
        }
        let ys: Vec<f32> = {
            let mut acc = 0.0;
            heights
                .iter()
                .map(|h| {
                    let y = acc;
                    acc += h + row_gap;
                    y
                })
                .collect()
        };
        let mut out = Vec::with_capacity(laid.len());
        for ((it, (mut b, mt, mb)), &(r, c, _)) in items.iter().zip(laid).zip(&spots) {
            let es = Self::item_style(it, st);
            let align = es.align_self.unwrap_or(st.align_items);
            let room = (heights[r] - mt - mb - b.h).max(0.0);
            let dy = match align {
                AlignItems::Center => room / 2.0,
                AlignItems::End => room,
                _ => 0.0,
            };
            if align == AlignItems::Stretch
                && es.height == Len::Auto
                && matches!(it, Item::El(e, _) if e.tag != "img")
            {
                b.h = (heights[r] - mt - mb).max(0.0);
            }
            shift(&mut b, cx + xs[c], cy + ys[r] + dy);
            out.push(b);
        }
        let w = widths.iter().sum::<f32>() + gaps_w;
        let h = ys.last().map_or(0.0, |y| y + heights[nrows - 1]);
        (out, cont_h.unwrap_or(h).max(h.min(cont_h.unwrap_or(h))), w)
    }

    fn inline(&mut self, nodes: &[Node], st: &Style, avail: f32) -> (Vec<Line>, f32, f32) {
        let progress = anim_progress(st, self.t);
        let mut budget = if st.anim == Some(Anim::Typewriter) {
            Some((total_chars(nodes) as f32 * progress).ceil() as usize)
        } else {
            None
        };
        let mut pieces = Vec::new();
        Collector {
            rules: self.rules,
            ctx: &self.ctx,
            notes: &mut self.notes,
            t: self.t,
        }
        .collect(nodes, st, &mut budget, &mut pieces);
        let lines = self.lines(pieces, st, avail);
        let h = lines.iter().map(|l| l.h).sum();
        let w = lines.iter().map(|l| l.w).fold(0.0, f32::max);
        (lines, h, w)
    }

    fn is_block(&self, e: &El) -> bool {
        matches!(
            e.tag.as_str(),
            "div"
                | "p"
                | "h1"
                | "h2"
                | "h3"
                | "body"
                | "section"
                | "header"
                | "footer"
                | "ul"
                | "li"
                | "img"
        ) && !e.style.contains("display:inline")
            && !e.style.contains("display: inline")
    }

    fn child_block(
        &mut self,
        e: &El,
        mut es: Style,
        x: f32,
        y: f32,
        avail: f32,
        shrink: bool,
    ) -> (LBox, f32, f32) {
        let p = anim_progress(&es, self.t);
        es.opacity *= anim_opacity(&es, p);
        let (mt, mb, ml) = (es.margin[0], es.margin[2], es.margin[3]);
        if e.tag == "img" {
            return (self.image_box(e, es, x + ml, y + mt, avail - ml), mt, mb);
        }
        let (dx, dy) = anim_offset(&es, p, &self.ctx);
        let shrink_here = shrink || es.inline_block;
        let b = self.block(
            &e.children,
            es.clone(),
            x + ml + dx,
            y + mt + dy,
            avail - ml - es.margin[1],
            shrink_here,
            None,
        );
        // The offset is visual only: the flow position stays where it was.
        let mut b = b;
        b.y -= dy;
        shift(&mut b, 0.0, dy);
        (b, mt, mb)
    }

    /// An `<img>`: its picture at its own size or the one the CSS gives (one side set keeps the
    /// picture's proportions); a picture that cannot be loaded takes no room.
    fn image_box(&mut self, e: &El, st: Style, x: f32, y: f32, avail: f32) -> LBox {
        let img = self.ctx.image(&e.src);
        let Some(img) = img else {
            self.notes.push(format!(
                "an image that could not be loaded ({})",
                e.src.chars().take(40).collect::<String>()
            ));
            return LBox {
                x,
                y,
                w: 0.0,
                h: 0.0,
                style: st,
                content: Content::Blocks(Vec::new()),
            };
        };
        let (nw, nh) = (img.w as f32, img.h as f32);
        let cw = resolve(st.width, avail);
        let ch = resolve(st.height, self.ctx.ch);
        let (w, h) = match (cw, ch) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * nh / nw),
            (None, Some(h)) => (h * nw / nh, h),
            (None, None) => (nw.min(avail.max(1.0)), nh * nw.min(avail.max(1.0)) / nw),
        };
        // An SVG is drawn again at the size it is shown at (twice, for a sharp edge).
        let img = if e.src.contains("svg")
            || e.src.trim_start().starts_with("data:image/svg")
            || img.w == 0
        {
            self.ctx
                .image_sized(
                    &e.src,
                    Some(((w * 2.0).ceil() as u32, (h * 2.0).ceil() as u32)),
                )
                .unwrap_or(img)
        } else {
            img
        };
        LBox {
            x,
            y,
            w,
            h,
            style: st,
            content: Content::Image(img),
        }
    }

    fn absolute(&mut self, e: &El, mut es: Style, flow_x: f32, flow_y: f32) -> LBox {
        let p = anim_progress(&es, self.t);
        es.opacity *= anim_opacity(&es, p);
        let (cw, ch) = (self.ctx.cw, self.ctx.ch);
        let left = resolve(es.offs[3], cw);
        let right = resolve(es.offs[1], cw);
        let top = resolve(es.offs[0], ch);
        let bottom = resolve(es.offs[2], ch);
        let probe_x = left.unwrap_or(flow_x);
        if e.tag == "img" {
            let left = resolve(es.offs[3], cw).unwrap_or(flow_x);
            let top = resolve(es.offs[0], ch).unwrap_or(flow_y);
            return self.image_box(e, es, left, top, cw);
        }
        let sized = resolve(es.width, cw);
        // Percentages are of the canvas; auto width fits what is left of it.
        let avail = if sized.is_some() {
            cw
        } else {
            (cw - probe_x - right.unwrap_or(0.0)).max(1.0)
        };
        let mut b = self.block(
            &e.children,
            es.clone(),
            0.0,
            0.0,
            avail,
            sized.is_none(),
            None,
        );
        let x = match (left, right) {
            (Some(l), _) => l,
            (None, Some(r)) => cw - r - b.w,
            _ => flow_x,
        };
        let y = match (top, bottom) {
            (Some(t), _) => t,
            (None, Some(bt)) => ch - bt - b.h,
            _ => flow_y,
        };
        let (dx, dy) = anim_offset(&es, p, &self.ctx);
        shift(&mut b, x + dx, y + dy);
        b
    }
}

fn anim_offset(s: &Style, p: f32, c: &Ctx) -> (f32, f32) {
    match s.anim {
        Some(Anim::SlideUp) => (0.0, (1.0 - p) * c.ch * 0.04),
        Some(Anim::SlideLeft) => ((1.0 - p) * c.cw * 0.05, 0.0),
        _ => (0.0, 0.0),
    }
}

fn shift(b: &mut LBox, dx: f32, dy: f32) {
    b.x += dx;
    b.y += dy;
    if let Content::Blocks(v) = &mut b.content {
        for c in v {
            shift(c, dx, dy);
        }
    }
}

// ---- painting ---------------------------------------------------------------------------------

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<f32>, // straight RGBA, 0..1
}

impl Canvas {
    fn blend(&mut self, x: i32, y: i32, rgb: [u8; 3], a: f32) {
        if a <= 0.0 || x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return;
        }
        let i = (y as usize * self.w + x as usize) * 4;
        let da = self.px[i + 3];
        let oa = a + da * (1.0 - a);
        for k in 0..3 {
            let sc = f32::from(rgb[k]) / 255.0;
            self.px[i + k] = (sc * a + self.px[i + k] * da * (1.0 - a)) / oa;
        }
        self.px[i + 3] = oa;
    }
}

fn rrect_sd(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let (qx, qy) = (
        (px - cx).abs() - (w / 2.0 - r),
        (py - cy).abs() - (h / 2.0 - r),
    );
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

#[allow(clippy::too_many_arguments)] // a rectangle: place, size, radius, border, colour, opacity
fn fill_rrect(
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    inner: Option<(f32, f32)>,
    col: [u8; 4],
    op: f32,
) {
    if col[3] == 0 {
        return;
    }
    let flat = [
        f32::from(col[0]),
        f32::from(col[1]),
        f32::from(col[2]),
        f32::from(col[3]),
    ];
    fill_rrect_shaded(c, (x, y, w, h), r, inner, op, &|_, _| flat);
}

/// The same rounded rectangle, coloured per pixel by `shader(x, y)` (straight RGBA, 0..255).
fn fill_rrect_shaded(
    c: &mut Canvas,
    (x, y, w, h): (f32, f32, f32, f32),
    r: f32,
    inner: Option<(f32, f32)>,
    op: f32,
    shader: &dyn Fn(f32, f32) -> [f32; 4],
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let (x0, x1) = (
        (x.floor() as i32 - 1).max(0),
        ((x + w).ceil() as i32 + 1).min(c.w as i32),
    );
    let (y0, y1) = (
        (y.floor() as i32 - 1).max(0),
        ((y + h).ceil() as i32 + 1).min(c.h as i32),
    );
    for py in y0..y1 {
        for px in x0..x1 {
            let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
            let mut cov = (0.5 - rrect_sd(fx, fy, x, y, w, h, r)).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            if let Some((bw, _)) = inner {
                let ic = (0.5
                    - rrect_sd(
                        fx,
                        fy,
                        x + bw,
                        y + bw,
                        w - 2.0 * bw,
                        h - 2.0 * bw,
                        (r - bw).max(0.0),
                    ))
                .clamp(0.0, 1.0);
                cov = (cov - ic).max(0.0);
            }
            let col = shader(fx, fy);
            c.blend(
                px,
                py,
                [col[0] as u8, col[1] as u8, col[2] as u8],
                cov * col[3] / 255.0 * op,
            );
        }
    }
}

/// A bilinear sample of a picture at (u, v) in 0..1, as straight RGBA 0..255.
fn sample_img(img: &Img, u: f32, v: f32) -> [f32; 4] {
    let (fx, fy) = (
        (u * img.w as f32 - 0.5).clamp(0.0, img.w as f32 - 1.0),
        (v * img.h as f32 - 0.5).clamp(0.0, img.h as f32 - 1.0),
    );
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = (
        (x0 + 1).min(img.w as usize - 1),
        (y0 + 1).min(img.h as usize - 1),
    );
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let px = |x: usize, y: usize| {
        let i = (y * img.w as usize + x) * 4;
        let a = f32::from(img.rgba[i + 3]);
        [
            f32::from(img.rgba[i]) * a,
            f32::from(img.rgba[i + 1]) * a,
            f32::from(img.rgba[i + 2]) * a,
            a,
        ]
    };
    let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
    let mut out = [0f32; 4];
    for k in 0..4 {
        let top = a[k] + (b[k] - a[k]) * tx;
        let bot = c[k] + (d[k] - c[k]) * tx;
        out[k] = top + (bot - top) * ty;
    }
    // Back to straight alpha.
    if out[3] > 0.0 {
        let a = out[3];
        out[0] /= a;
        out[1] /= a;
        out[2] /= a;
    }
    out
}

/// The 2x3 affine matrix of a box's transform about its origin: x' = a x + c y + e, y' = b x + d y + f.
fn transform_matrix(b: &LBox) -> Option<[f32; 6]> {
    let s = &b.style;
    if s.transform.is_empty() {
        return None;
    }
    let mul = |m: [f32; 6], n: [f32; 6]| {
        // m * n (n applied first)
        [
            m[0] * n[0] + m[2] * n[1],
            m[1] * n[0] + m[3] * n[1],
            m[0] * n[2] + m[2] * n[3],
            m[1] * n[2] + m[3] * n[3],
            m[0] * n[4] + m[2] * n[5] + m[4],
            m[1] * n[4] + m[3] * n[5] + m[5],
        ]
    };
    let mut m = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    for op in &s.transform {
        let t = match op {
            TOp::Translate(x, y) => [
                1.0,
                0.0,
                0.0,
                1.0,
                resolve(*x, b.w).unwrap_or(0.0),
                resolve(*y, b.h).unwrap_or(0.0),
            ],
            TOp::Rotate(a) => {
                let (sn, cs) = a.to_radians().sin_cos();
                [cs, sn, -sn, cs, 0.0, 0.0]
            }
            TOp::Scale(x, y) => [*x, 0.0, 0.0, *y, 0.0, 0.0],
            TOp::Skew(ax, ay) => [
                1.0,
                ay.to_radians().tan(),
                ax.to_radians().tan(),
                1.0,
                0.0,
                0.0,
            ],
        };
        m = mul(m, t);
    }
    // About the origin: translate(o) * m * translate(-o).
    let (ox, oy) = (b.x + b.w * s.origin.0, b.y + b.h * s.origin.1);
    let m = mul(
        [1.0, 0.0, 0.0, 1.0, ox, oy],
        mul(m, [1.0, 0.0, 0.0, 1.0, -ox, -oy]),
    );
    Some(m)
}

/// Draw `b` (and its children), through its transform if it has one.
fn paint(c: &mut Canvas, b: &LBox, ctx: &Ctx) {
    let Some(m) = transform_matrix(b) else {
        paint_plain(c, b, ctx);
        return;
    };
    // The box and what is in it go onto a scratch canvas, and that is mapped through the matrix.
    let mut layer = Canvas {
        w: c.w,
        h: c.h,
        px: vec![0.0; c.px.len()],
    };
    paint_plain(&mut layer, b, ctx);
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-9 {
        return;
    }
    let inv = [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det];
    // Where the corners of the canvas content land bounds the work.
    let corners = [
        (0.0, 0.0),
        (c.w as f32, 0.0),
        (0.0, c.h as f32),
        (c.w as f32, c.h as f32),
    ];
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (px, py) in corners {
        let (dx, dy) = (m[0] * px + m[2] * py + m[4], m[1] * px + m[3] * py + m[5]);
        x0 = x0.min(dx);
        y0 = y0.min(dy);
        x1 = x1.max(dx);
        y1 = y1.max(dy);
    }
    let (x0, x1) = (
        (x0.floor() as i32).max(0),
        (x1.ceil() as i32).min(c.w as i32),
    );
    let (y0, y1) = (
        (y0.floor() as i32).max(0),
        (y1.ceil() as i32).min(c.h as i32),
    );
    for y in y0..y1 {
        for x in x0..x1 {
            let (fx, fy) = (x as f32 + 0.5 - m[4], y as f32 + 0.5 - m[5]);
            let (sx, sy) = (
                inv[0] * fx + inv[2] * fy - 0.5,
                inv[1] * fx + inv[3] * fy - 0.5,
            );
            if sx < -0.5 || sy < -0.5 || sx > layer.w as f32 - 0.5 || sy > layer.h as f32 - 0.5 {
                continue;
            }
            let (ix, iy) = (sx.floor(), sy.floor());
            let (tx, ty) = (sx - ix, sy - iy);
            let at = |xx: f32, yy: f32| -> [f32; 4] {
                let (xi, yi) = (xx as i32, yy as i32);
                if xi < 0 || yi < 0 || xi as usize >= layer.w || yi as usize >= layer.h {
                    return [0.0; 4];
                }
                let i = (yi as usize * layer.w + xi as usize) * 4;
                let a = layer.px[i + 3];
                [layer.px[i] * a, layer.px[i + 1] * a, layer.px[i + 2] * a, a]
            };
            let (p00, p10, p01, p11) = (
                at(ix, iy),
                at(ix + 1.0, iy),
                at(ix, iy + 1.0),
                at(ix + 1.0, iy + 1.0),
            );
            let mut out = [0f32; 4];
            for k in 0..4 {
                let top = p00[k] + (p10[k] - p00[k]) * tx;
                let bot = p01[k] + (p11[k] - p01[k]) * tx;
                out[k] = top + (bot - top) * ty;
            }
            if out[3] > 0.0 {
                let a = out[3];
                c.blend(
                    x,
                    y,
                    [
                        (out[0] / a * 255.0) as u8,
                        (out[1] / a * 255.0) as u8,
                        (out[2] / a * 255.0) as u8,
                    ],
                    a,
                );
            }
        }
    }
}

fn paint_plain(c: &mut Canvas, b: &LBox, ctx: &Ctx) {
    let s = &b.style;
    for sh in s.box_shadow.iter().rev() {
        paint_box_shadow(c, (b.x, b.y, b.w, b.h), s.radius, sh, s.opacity);
    }
    fill_rrect(
        c,
        b.x,
        b.y,
        b.w,
        b.h,
        s.radius,
        None,
        s.background,
        s.opacity,
    );
    if let Some(g) = &s.gradient {
        let (cx, cy) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
        let theta = g.angle.to_radians();
        let (dx, dy) = (theta.sin(), -theta.cos());
        let len = (b.w * dx.abs() + b.h * dy.abs()).max(1e-3);
        let reach = ((b.w * b.w + b.h * b.h).sqrt() / 2.0).max(1e-3);
        fill_rrect_shaded(
            c,
            (b.x, b.y, b.w, b.h),
            s.radius,
            None,
            s.opacity,
            &|px, py| {
                let t = if g.radial {
                    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() / reach
                } else {
                    ((px - cx) * dx + (py - cy) * dy) / len + 0.5
                };
                g.colour_at(t)
            },
        );
    }
    if let Some(src) = &s.bg_image {
        if let Some(img) = ctx.image(src) {
            let (iw, ih) = (img.w as f32, img.h as f32);
            let (sx, sy) = match s.bg_size {
                BgSize::Auto => (1.0, 1.0),
                BgSize::Cover => {
                    let k = (b.w / iw).max(b.h / ih);
                    (k, k)
                }
                BgSize::Contain => {
                    let k = (b.w / iw).min(b.h / ih);
                    (k, k)
                }
                BgSize::Fill => (b.w / iw, b.h / ih),
            };
            let (dw, dh) = (iw * sx, ih * sy);
            // Natural size starts at the top left; the scaled forms are centred.
            let (ox, oy) = if s.bg_size == BgSize::Auto {
                (b.x, b.y)
            } else {
                (b.x + (b.w - dw) / 2.0, b.y + (b.h - dh) / 2.0)
            };
            fill_rrect_shaded(
                c,
                (b.x, b.y, b.w, b.h),
                s.radius,
                None,
                s.opacity,
                &|px, py| {
                    let (u, v) = ((px - ox) / dw, (py - oy) / dh);
                    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                        return [0.0; 4];
                    }
                    sample_img(&img, u, v)
                },
            );
        }
    }
    if s.border_w > 0.0 {
        fill_rrect(
            c,
            b.x,
            b.y,
            b.w,
            b.h,
            s.radius,
            Some((s.border_w, 0.0)),
            s.border_color,
            s.opacity,
        );
    }
    let cx = b.x + s.padding[3] + s.border_w;
    let cw = (b.w - s.padding[1] - s.padding[3] - 2.0 * s.border_w).max(0.0);
    match &b.content {
        Content::Image(img) => {
            let (x, y, w, h) = (b.x, b.y, b.w, b.h);
            fill_rrect_shaded(c, (x, y, w, h), s.radius, None, s.opacity, &|px, py| {
                sample_img(img, (px - x) / w, (py - y) / h)
            });
        }
        Content::Blocks(v) => {
            for child in v {
                paint(c, child, ctx);
            }
        }
        Content::Lines(lines) => {
            let mut y = b.y + s.padding[0] + s.border_w;
            for l in lines {
                let off = match s.align {
                    Align::Left => 0.0,
                    Align::Center => (cw - l.w) / 2.0,
                    Align::Right => cw - l.w,
                };
                let base = y + l.ascent;
                for (wx, w) in &l.words {
                    if let Some(sh) = &w.style.text_shadow {
                        paint_text_shadow(c, w, cx + off + wx, base, sh);
                    }
                    draw_word(c, w, cx + off + wx, base);
                }
                y += l.h;
            }
        }
    }
}

fn draw_word(c: &mut Canvas, w: &Word, x: f32, baseline: f32) {
    let s = &w.style;
    let mut pen = x;
    for ch in w.text.chars() {
        let font = font_for(s, ch);
        let (m, bmp) = font.rasterize(ch, s.size);
        let gx = pen + m.xmin as f32;
        let gy = baseline - m.height as f32 - m.ymin as f32;
        for row in 0..m.height {
            let shear = if s.italic {
                (baseline - (gy + row as f32)) * 0.2
            } else {
                0.0
            };
            for col in 0..m.width {
                let cov = f32::from(bmp[row * m.width + col]) / 255.0;
                if cov > 0.0 {
                    let a = cov * f32::from(s.color[3]) / 255.0 * s.opacity;
                    c.blend(
                        (gx + col as f32 + shear).round() as i32,
                        (gy + row as f32).round() as i32,
                        [s.color[0], s.color[1], s.color[2]],
                        a,
                    );
                }
            }
        }
        pen += font.metrics(ch, s.size).advance_width + s.spacing;
    }
    if s.underline {
        let y = baseline + s.size * 0.12;
        fill_rrect(
            c,
            x,
            y,
            pen - x,
            (s.size / 14.0).max(1.0),
            0.0,
            None,
            s.color,
            s.opacity,
        );
    }
}

// ---- the public face --------------------------------------------------------------------------

/// What in this HTML the renderer does not draw (empty when everything is supported).
pub fn unsupported(html: &str) -> Vec<String> {
    let parsed = parse_html(html);
    let mut notes = parsed.seen.clone();
    let mut at = AtRules::default();
    let rules = parse_css(&parsed.css, &mut notes, &mut at);
    let ctx = Ctx::new(1920.0, 1080.0, None);
    let known: Vec<String> = at.faces.iter().map(|f| f.family.clone()).collect();
    // The first family the renderer can draw in decides; one it cannot (and no later one it can)
    // is reported, because the text will come out in Noto Sans instead.
    let family_note = |v: &str, notes: &mut Vec<String>| {
        let ok = v.split(',').any(|f| {
            let f = f.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
            known.contains(&f)
                || matches!(
                    f.as_str(),
                    "noto sans" | "sans-serif" | "serif" | "monospace" | "system-ui" | "inherit"
                )
        });
        if !ok {
            notes.push("font-family (drawn in Noto Sans)".into());
        }
    };
    fn walk(
        e: &El,
        parent: &Style,
        rules: &[Rule],
        ctx: &Ctx,
        notes: &mut Vec<String>,
        family_note: &dyn Fn(&str, &mut Vec<String>),
    ) {
        let s = compute(e, parent, rules, ctx, notes);
        for n in &e.children {
            if let Node::El(c) = n {
                walk(c, &s, rules, ctx, notes, family_note);
            }
        }
        for (k, v) in parse_decls(&e.style) {
            if k == "font-family" {
                family_note(&v, notes);
            }
        }
    }
    walk(
        &parsed.root,
        &Style::root(),
        &rules,
        &ctx,
        &mut notes,
        &family_note,
    );
    for r in &rules {
        for (k, v) in &r.decls {
            if k == "font-family" {
                family_note(v, &mut notes);
            }
        }
    }
    notes.sort();
    notes.dedup();
    notes
}

/// Draws the HTML on a canvas of `w` x `h` pixels, `t` after it went on air (`None`: finished),
/// cropped to what was drawn. `None` when nothing is drawn.
pub fn render(html: &str, w: u32, h: u32, t: Option<Micros>) -> Option<RenderedTitle> {
    render_with(html, w, h, t, &RenderOptions::default())
}

/// What a render may reach outside the HTML itself.
#[derive(Clone, Debug, Default)]
pub struct RenderOptions {
    /// Where relative file names (images, fonts) are looked up.
    pub base_dir: Option<std::path::PathBuf>,
}

/// As [`render`], with a folder for the image and font files the HTML names.
pub fn render_with(
    html: &str,
    w: u32,
    h: u32,
    t: Option<Micros>,
    opts: &RenderOptions,
) -> Option<RenderedTitle> {
    let parsed = parse_html(html);
    let mut notes = Vec::new();
    let mut at = AtRules::default();
    let rules = parse_css(&parsed.css, &mut notes, &mut at);
    let mut ctx = Ctx::new(w as f32, h as f32, opts.base_dir.clone());
    ctx.keyframes = std::mem::take(&mut at.keyframes);
    ctx.t = t;
    let _faces = FaceGuard::load(&at.faces, &ctx);
    // Plain text is 1/45 of the canvas height (24 px on 1080 lines); CSS pixels are canvas pixels.
    let mut root = Style::root();
    root.size = (h as f32 / 45.0).max(8.0);
    let mut lay = Layouter {
        rules: &rules,
        ctx,
        notes,
        t,
    };
    let top = lay.block(
        &parsed.root.children,
        root,
        0.0,
        0.0,
        w as f32,
        false,
        Some(w as f32),
    );
    let mut canvas = Canvas {
        w: w as usize,
        h: h as usize,
        px: vec![0.0; w as usize * h as usize * 4],
    };
    paint(&mut canvas, &top, &lay.ctx);
    // Crop to what was drawn.
    let (mut x0, mut y0, mut x1, mut y1) = (w as usize, h as usize, 0usize, 0usize);
    for y in 0..canvas.h {
        for x in 0..canvas.w {
            if canvas.px[(y * canvas.w + x) * 4 + 3] > 0.002 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (fw, fh) = (x1 - x0, y1 - y0);
    let mut rgba = Vec::with_capacity(fw * fh * 4);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * canvas.w + x) * 4;
            for k in 0..4 {
                rgba.push((canvas.px[i + k].clamp(0.0, 1.0) * 255.0).round() as u8);
            }
        }
    }
    Some(RenderedTitle {
        frame: Frame::new(fw as u32, fh as u32, rgba, 0),
        rect: Rect {
            x: x0 as f32 / w as f32,
            y: y0 as f32 / h as f32,
            w: fw as f32 / w as f32,
            h: fh as f32 / h as f32,
        },
    })
}

/// The rasteriser for [`Program::set_title_rasterizer`](crate::program::Program): the finished
/// look of each title (animations are driven by the engine's own title player, or by
/// [`render`] with a time).
#[derive(Default)]
pub struct HtmlTitleRaster;

/// As [`HtmlTitleRaster`], looking for the image and font files a title names in `base_dir`.
pub struct HtmlTitleRasterIn {
    pub base_dir: std::path::PathBuf,
}

impl TitleRasterizer for HtmlTitleRasterIn {
    fn rasterize(&self, html: &str, canvas_w: u32, canvas_h: u32) -> RenderedTitle {
        let opts = RenderOptions {
            base_dir: Some(self.base_dir.clone()),
        };
        or_clear(
            render_with(html, canvas_w, canvas_h, None, &opts),
            canvas_w,
            canvas_h,
        )
    }
    fn animated(&self, html: &str) -> bool {
        is_animated(html)
    }
    fn rasterize_at(&self, html: &str, canvas_w: u32, canvas_h: u32, age_us: u64) -> RenderedTitle {
        let opts = RenderOptions {
            base_dir: Some(self.base_dir.clone()),
        };
        or_clear(
            render_with(html, canvas_w, canvas_h, Some(age_us), &opts),
            canvas_w,
            canvas_h,
        )
    }
}

/// A title with CSS animations changes with time.
fn is_animated(html: &str) -> bool {
    html.contains("@keyframes") && html.contains("animation")
}

fn or_clear(t: Option<RenderedTitle>, canvas_w: u32, canvas_h: u32) -> RenderedTitle {
    t.unwrap_or(RenderedTitle {
        frame: Frame::solid(1, 1, [0, 0, 0, 0], 0),
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 1.0 / canvas_w as f32,
            h: 1.0 / canvas_h as f32,
        },
    })
}

impl TitleRasterizer for HtmlTitleRaster {
    fn rasterize(&self, html: &str, canvas_w: u32, canvas_h: u32) -> RenderedTitle {
        or_clear(render(html, canvas_w, canvas_h, None), canvas_w, canvas_h)
    }
    fn animated(&self, html: &str) -> bool {
        is_animated(html)
    }
    fn rasterize_at(&self, html: &str, canvas_w: u32, canvas_h: u32, age_us: u64) -> RenderedTitle {
        or_clear(
            render(html, canvas_w, canvas_h, Some(age_us)),
            canvas_w,
            canvas_h,
        )
    }
}
