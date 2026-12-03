//! A small, total RTF reader for the text ProPresenter stores (Cocoa RTF in `.pro`, base64 RTF in
//! `.pro6`). It extracts paragraphs of styled runs and never panics: unknown control words are
//! ignored, nesting is bounded, and output is capped.

use crate::ir::Align;

#[derive(Clone, Debug, PartialEq)]
pub struct RtfRun {
    pub text: String,
    /// Font size in points as written (`\fs` is half-points).
    pub size_pt: Option<f32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub color: Option<[u8; 4]>,
    pub font: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RtfPara {
    pub runs: Vec<RtfRun>,
    pub align: Option<Align>,
}

impl RtfPara {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

#[derive(Clone, Default)]
struct State {
    bold: bool,
    italic: bool,
    underline: bool,
    fs: Option<f32>,
    cf: Option<usize>,
    f: Option<i64>,
    skip: bool,
    /// Inside the font table / colour table (their text is table data, not content).
    table: Table,
    uc: usize,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Table {
    #[default]
    None,
    Font,
    Color,
}

const MAX_DEPTH: usize = 64;
const MAX_CHARS: usize = 2_000_000;

/// cp1252 0x80..0x9f.
const CP1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

fn cp1252(b: u8) -> char {
    if (0x80..0xa0).contains(&b) {
        CP1252[(b - 0x80) as usize]
    } else {
        b as char
    }
}

/// True if the bytes look like RTF.
pub fn looks_like_rtf(b: &[u8]) -> bool {
    b.trim_ascii_start().starts_with(b"{\\rtf")
}

/// Parse RTF into paragraphs. Non-RTF input is treated as plain text (UTF-8 lossy), one paragraph
/// per line, so a file that stores plain text still imports.
pub fn parse(bytes: &[u8]) -> Vec<RtfPara> {
    if !looks_like_rtf(bytes) {
        let s = String::from_utf8_lossy(bytes);
        return s
            .lines()
            .map(|l| RtfPara {
                runs: vec![RtfRun {
                    text: l.to_owned(),
                    size_pt: None,
                    bold: false,
                    italic: false,
                    underline: false,
                    color: None,
                    font: None,
                }],
                align: None,
            })
            .collect();
    }
    let mut p = Parser::default();
    p.run(bytes);
    p.finish()
}

#[derive(Default)]
struct Parser {
    fonts: Vec<(i64, String)>,
    colors: Vec<[u8; 4]>,
    cur_color: [Option<u8>; 3],
    font_idx: Option<i64>,
    font_name: String,
    paras: Vec<RtfPara>,
    para: RtfPara,
    chars: usize,
    pending_high: Option<u16>,
}

impl Parser {
    fn run(&mut self, b: &[u8]) {
        let mut stack: Vec<State> = Vec::new();
        let mut st = State {
            uc: 1,
            ..Default::default()
        };
        let mut i = 0usize;
        // Colour table starts with an implicit "auto" entry before the first `;`.
        while i < b.len() {
            if self.chars > MAX_CHARS {
                break;
            }
            match b[i] {
                b'{' => {
                    if stack.len() >= MAX_DEPTH {
                        break;
                    }
                    stack.push(st.clone());
                    i += 1;
                }
                b'}' => {
                    // End of a table group: flush the last pending entry.
                    if st.table == Table::Font {
                        self.end_font_entry();
                    }
                    match stack.pop() {
                        Some(s) => st = s,
                        None => break,
                    }
                    i += 1;
                }
                b'\\' => {
                    i += 1;
                    let Some(&c) = b.get(i) else { break };
                    match c {
                        b'\\' | b'{' | b'}' => {
                            self.text(&st, &(c as char).to_string());
                            i += 1;
                        }
                        b'\n' | b'\r' => {
                            if !st.skip {
                                self.end_para();
                            }
                            i += 1;
                        }
                        b'~' => {
                            self.text(&st, "\u{a0}");
                            i += 1;
                        }
                        b'_' => {
                            self.text(&st, "\u{2011}");
                            i += 1;
                        }
                        b'-' | b'|' => i += 1,
                        b'*' => {
                            st.skip = true;
                            i += 1;
                        }
                        b'\'' => {
                            let h = b
                                .get(i + 1..i + 3)
                                .and_then(|h| std::str::from_utf8(h).ok());
                            if let Some(v) = h.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                                self.text(&st, &cp1252(v).to_string());
                            }
                            i += 3;
                        }
                        c if c.is_ascii_alphabetic() => {
                            let s = i;
                            while i < b.len() && b[i].is_ascii_alphabetic() {
                                i += 1;
                            }
                            let word = std::str::from_utf8(&b[s..i]).unwrap_or("");
                            let ns = i;
                            if i < b.len() && b[i] == b'-' {
                                i += 1;
                            }
                            while i < b.len() && b[i].is_ascii_digit() {
                                i += 1;
                            }
                            let param: Option<i64> = std::str::from_utf8(&b[ns..i])
                                .ok()
                                .and_then(|s| s.parse().ok());
                            if i < b.len() && b[i] == b' ' {
                                i += 1;
                            }
                            let word = word.to_owned();
                            self.control(&mut st, &word, param, b, &mut i);
                        }
                        _ => i += 1,
                    }
                }
                b'\r' | b'\n' => i += 1,
                c => {
                    // Plain byte. Table data is parsed separately.
                    let ch = if c < 0x80 {
                        c as char
                    } else {
                        // A UTF-8 sequence that slipped in unescaped.
                        let len = match c {
                            0xc0..=0xdf => 2,
                            0xe0..=0xef => 3,
                            0xf0..=0xf7 => 4,
                            _ => 1,
                        };
                        if len > 1 {
                            if let Some(s) =
                                b.get(i..i + len).and_then(|s| std::str::from_utf8(s).ok())
                            {
                                let ch = s.chars().next().unwrap_or('\u{fffd}');
                                i += len - 1;
                                ch
                            } else {
                                cp1252(c)
                            }
                        } else {
                            cp1252(c)
                        }
                    };
                    i += 1;
                    self.plain(&st, ch);
                }
            }
        }
    }

    fn control(&mut self, st: &mut State, word: &str, param: Option<i64>, b: &[u8], i: &mut usize) {
        match word {
            "fonttbl" => {
                st.table = Table::Font;
                st.skip = false;
            }
            "colortbl" => {
                st.table = Table::Color;
                self.cur_color = [None; 3];
            }
            "stylesheet" | "info" | "header" | "footer" | "pict" | "object" | "generator"
            | "listtable" | "listoverridetable" | "rsidtbl" | "themedata"
            | "colorschememapping" => {
                st.skip = true;
            }
            "expandedcolortbl" => st.skip = true,
            "red" => self.cur_color[0] = param.map(|v| v.clamp(0, 255) as u8),
            "green" => self.cur_color[1] = param.map(|v| v.clamp(0, 255) as u8),
            "blue" => self.cur_color[2] = param.map(|v| v.clamp(0, 255) as u8),
            "par" | "line" | "sect" | "page" => {
                if !st.skip {
                    self.end_para();
                }
            }
            "tab" => self.text(st, "\t"),
            "emdash" => self.text(st, "—"),
            "endash" => self.text(st, "–"),
            "lquote" => self.text(st, "‘"),
            "rquote" => self.text(st, "’"),
            "ldblquote" => self.text(st, "“"),
            "rdblquote" => self.text(st, "”"),
            "bullet" => self.text(st, "•"),
            "uc" => st.uc = param.unwrap_or(1).clamp(0, 8) as usize,
            "u" => {
                if let Some(v) = param {
                    let u = if v < 0 { (v + 65536) as u32 } else { v as u32 } as u16;
                    self.unit(st, u);
                    // Skip the ANSI fallback characters.
                    let mut n = st.uc;
                    while n > 0 && *i < b.len() {
                        if b[*i] == b'\\' && b.get(*i + 1) == Some(&b'\'') {
                            *i += 4;
                        } else if matches!(b[*i], b'\\' | b'{' | b'}') {
                            break;
                        } else {
                            *i += 1;
                        }
                        n -= 1;
                    }
                }
            }
            "b" => st.bold = param != Some(0),
            "i" => st.italic = param != Some(0),
            "ul" | "uld" | "uldb" | "ulth" | "ulw" => st.underline = param != Some(0),
            "ulnone" => st.underline = false,
            "fs" => st.fs = param.map(|v| v.clamp(1, 2000) as f32 / 2.0),
            "cf" => st.cf = param.and_then(|v| usize::try_from(v).ok()),
            "f" => {
                if st.table == Table::Font {
                    self.end_font_entry();
                    self.font_idx = param;
                } else {
                    st.f = param;
                }
            }
            "qc" => self.para.align = Some(Align::Center),
            "ql" => self.para.align = Some(Align::Left),
            "qr" => self.para.align = Some(Align::Right),
            "qj" => self.para.align = Some(Align::Justified),
            "pard" => self.para.align = None,
            "plain" => {
                st.bold = false;
                st.italic = false;
                st.underline = false;
                st.fs = None;
                st.cf = None;
                st.f = None;
            }
            _ => {}
        }
    }

    fn end_font_entry(&mut self) {
        if let Some(idx) = self.font_idx.take() {
            let name = self
                .font_name
                .trim()
                .trim_end_matches(';')
                .trim()
                .to_owned();
            if !name.is_empty() {
                self.fonts.push((idx, name));
            }
        }
        self.font_name.clear();
    }

    fn plain(&mut self, st: &State, ch: char) {
        match st.table {
            Table::Font => {
                if ch == ';' {
                    self.end_font_entry();
                } else if self.font_idx.is_some() {
                    self.font_name.push(ch);
                }
            }
            Table::Color => {
                if ch == ';' {
                    let c = match self.cur_color {
                        [Some(r), Some(g), Some(b)] => [r, g, b, 255],
                        _ => [0, 0, 0, 0], // the "auto" entry
                    };
                    self.colors.push(c);
                    self.cur_color = [None; 3];
                }
            }
            Table::None => {
                if !st.skip {
                    self.text(st, &ch.to_string());
                }
            }
        }
    }

    fn unit(&mut self, st: &State, u: u16) {
        if st.skip || st.table != Table::None {
            return;
        }
        if (0xd800..0xdc00).contains(&u) {
            self.pending_high = Some(u);
            return;
        }
        let ch = if (0xdc00..0xe000).contains(&u) {
            self.pending_high
                .take()
                .and_then(|h| char::decode_utf16([h, u]).next())
                .and_then(|r| r.ok())
                .unwrap_or('\u{fffd}')
        } else {
            char::from_u32(u32::from(u)).unwrap_or('\u{fffd}')
        };
        self.text(st, &ch.to_string());
    }

    fn text(&mut self, st: &State, s: &str) {
        if st.skip || st.table != Table::None || s.is_empty() {
            return;
        }
        self.chars += s.len();
        let font = st.f.and_then(|f| {
            self.fonts
                .iter()
                .rev()
                .find(|(i, _)| *i == f)
                .map(|(_, n)| n.clone())
        });
        let color = st
            .cf
            .and_then(|c| self.colors.get(c).copied())
            .filter(|c| c[3] != 0);
        if let Some(last) = self.para.runs.last_mut() {
            if last.size_pt == st.fs
                && last.bold == st.bold
                && last.italic == st.italic
                && last.underline == st.underline
                && last.color == color
                && last.font == font
            {
                last.text.push_str(s);
                return;
            }
        }
        self.para.runs.push(RtfRun {
            text: s.to_owned(),
            size_pt: st.fs,
            bold: st.bold,
            italic: st.italic,
            underline: st.underline,
            color,
            font,
        });
    }

    fn end_para(&mut self) {
        let p = std::mem::take(&mut self.para);
        // Keep the alignment for following paragraphs until \pard, like RTF does.
        self.para.align = p.align;
        self.paras.push(p);
    }

    fn finish(mut self) -> Vec<RtfPara> {
        if !self.para.runs.is_empty() {
            let p = std::mem::take(&mut self.para);
            self.paras.push(p);
        }
        // A trailing empty paragraph is just the closing newline.
        while self
            .paras
            .last()
            .is_some_and(|p| p.runs.iter().all(|r| r.text.is_empty()))
            && self.paras.len() > 1
        {
            self.paras.pop();
        }
        if self.paras.len() == 1 && self.paras[0].runs.is_empty() {
            self.paras.clear();
        }
        self.paras
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COCOA: &str = "{\\rtf1\\ansi\\ansicpg1252\\cocoartf2639\n{\\fonttbl\\f0\\fnil\\fcharset0 Arial-BoldMT;\\f1\\fnil Georgia;}\n{\\colortbl;\\red255\\green255\\blue255;\\red255\\green0\\blue0;}\n\\pard\\qc\\f0\\b\\fs96 \\cf1 Amazing grace\\\n\\f1\\b0\\i\\fs60 \\cf2 how sweet}";

    #[test]
    fn cocoa_text_and_style() {
        let p = parse(COCOA.as_bytes());
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].text(), "Amazing grace");
        assert_eq!(p[0].align, Some(Align::Center));
        let r = &p[0].runs[0];
        assert_eq!(r.size_pt, Some(48.0));
        assert!(r.bold);
        assert_eq!(r.color, Some([255, 255, 255, 255]));
        assert_eq!(r.font.as_deref(), Some("Arial-BoldMT"));
        let r = &p[1].runs[0];
        assert!(r.italic && !r.bold);
        assert_eq!(r.color, Some([255, 0, 0, 255]));
        assert_eq!(r.font.as_deref(), Some("Georgia"));
    }

    #[test]
    fn unicode_and_escapes() {
        let p = parse(b"{\\rtf1 caf\\'e9 \\u8212? \\u55357?\\u56898? \\{x\\}}");
        assert_eq!(p[0].text(), "café — \u{1F642} {x}");
    }

    #[test]
    fn plain_text_fallback_and_garbage() {
        assert_eq!(parse(b"a\nb").len(), 2);
        assert!(parse(b"").is_empty());
        let _ = parse(b"{\\rtf1 {{{{{{{{{{\\u\\'\\");
        let deep = format!("{{\\rtf1 {}", "{".repeat(100_000));
        let _ = parse(deep.as_bytes());
    }
}
