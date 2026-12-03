//! Songs: plain text and OpenLyrics import, arrangements, and turning a song into slides.

use crate::model::*;

#[derive(Debug, thiserror::Error)]
pub enum SongError {
    #[error("not valid OpenLyrics: {0}")]
    OpenLyrics(String),
}

fn slug(s: &str) -> String {
    let mut o: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    while o.contains("--") {
        o = o.replace("--", "-");
    }
    o.trim_matches('-').to_owned()
}

fn section_base(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if n.starts_with("verse") {
        "v"
    } else if n.starts_with("chorus") || n.starts_with("refrain") {
        "c"
    } else if n.starts_with("bridge") {
        "b"
    } else if n.starts_with("intro") {
        "i"
    } else if n.starts_with("outro") || n.starts_with("ending") {
        "e"
    } else if n.starts_with("pre") {
        "p"
    } else {
        "x"
    }
}

/// A line is a section header if it is `[Name]` or `Name:` where Name starts with a known
/// section word.
fn header_name(t: &str) -> Option<String> {
    if t.starts_with('[') && t.ends_with(']') && t.len() > 2 {
        return Some(t[1..t.len() - 1].trim().to_owned());
    }
    if let Some(n) = t.strip_suffix(':') {
        if section_base(n) != "x" {
            return Some(n.trim().to_owned());
        }
    }
    None
}

fn flush(cur: &mut Option<Section>, part: &mut Vec<String>) {
    if !part.is_empty() {
        let sec = cur.get_or_insert_with(|| Section {
            key: "v1".into(),
            name: "Verse 1".into(),
            parts: vec![],
        });
        sec.parts.push(std::mem::take(part));
    }
}

/// Plain text: first line is the title; `[Verse 1]` / `Chorus:` lines start sections; a blank
/// line inside a section starts a new slide part. `ccli:`, `author:` and `copyright:` lines are
/// understood before the first section. Sections named Verse/Chorus/... get keys v1, v2, c, b.
pub fn parse_plain(text: &str) -> Song {
    let mut lines = text.lines();
    let title = lines.next().unwrap_or("Untitled").trim().to_owned();
    let mut song = Song {
        id: slug(&title),
        title,
        ..Default::default()
    };
    let mut cur: Option<Section> = None;
    let mut part: Vec<String> = Vec::new();
    let mut counts: std::collections::HashMap<&'static str, u32> = Default::default();
    let mut pending_blank = false;

    for raw in lines {
        let t = raw.trim();
        if cur.is_none() && part.is_empty() {
            let low = t.to_lowercase();
            if let Some(v) = low.strip_prefix("ccli:") {
                song.ccli_number = Some(v.trim().to_owned());
                continue;
            }
            if low.starts_with("author:") {
                song.authors.push(t[7..].trim().to_owned());
                continue;
            }
            if low.starts_with("copyright:") {
                song.copyright = t[10..].trim().to_owned();
                continue;
            }
        }
        if let Some(name) = header_name(t) {
            flush(&mut cur, &mut part);
            if let Some(s) = cur.take() {
                song.sections.push(s);
            }
            let base = section_base(&name);
            let n = counts.entry(base).or_default();
            *n += 1;
            let key = if matches!(base, "v" | "x") || *n > 1 {
                format!("{base}{n}")
            } else {
                base.to_owned()
            };
            cur = Some(Section {
                key,
                name,
                parts: vec![],
            });
            pending_blank = false;
            continue;
        }
        if t.is_empty() {
            if !part.is_empty() {
                pending_blank = true;
            }
            continue;
        }
        if pending_blank {
            flush(&mut cur, &mut part);
            pending_blank = false;
        }
        part.push(t.to_owned());
    }
    flush(&mut cur, &mut part);
    if let Some(s) = cur.take() {
        song.sections.push(s);
    }
    song
}

fn find<'a, 'i>(parent: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    parent
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

/// OpenLyrics 0.8/0.9 (an open XML format, openlyrics.org): title, authors, CCLI number,
/// copyright, `<verse name="v1">` with `<lines>` (lines separated by `<br/>`), `<verseOrder>`.
pub fn parse_openlyrics(xml: &str) -> Result<Song, SongError> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| SongError::OpenLyrics(e.to_string()))?;
    let root = doc.root_element();
    if root.tag_name().name() != "song" {
        return Err(SongError::OpenLyrics("root element is not <song>".into()));
    }
    let props =
        find(root, "properties").ok_or_else(|| SongError::OpenLyrics("no <properties>".into()))?;
    let title = find(props, "titles")
        .and_then(|t| find(t, "title"))
        .and_then(|t| t.text())
        .unwrap_or("Untitled")
        .trim()
        .to_owned();
    let mut song = Song {
        id: slug(&title),
        title,
        ..Default::default()
    };
    if let Some(a) = find(props, "authors") {
        song.authors = a
            .children()
            .filter(|n| n.is_element())
            .filter_map(|n| n.text())
            .map(|s| s.trim().to_owned())
            .collect();
    }
    song.ccli_number = find(props, "ccliNo")
        .and_then(|n| n.text())
        .map(|s| s.trim().to_owned());
    song.copyright = find(props, "copyright")
        .and_then(|n| n.text())
        .unwrap_or("")
        .trim()
        .to_owned();
    song.key = find(props, "key")
        .and_then(|n| n.text())
        .unwrap_or("")
        .trim()
        .to_owned();
    if let Some(order) = find(props, "verseOrder").and_then(|n| n.text()) {
        song.arrangement = order.split_whitespace().map(str::to_owned).collect();
    }
    let lyrics = find(root, "lyrics").ok_or_else(|| SongError::OpenLyrics("no <lyrics>".into()))?;
    for verse in lyrics
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "verse")
    {
        let key = verse.attribute("name").unwrap_or("v1").to_owned();
        let mut parts: Vec<Vec<String>> = Vec::new();
        for lines in verse
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "lines")
        {
            let mut cur = String::new();
            let mut out: Vec<String> = Vec::new();
            for n in lines.descendants() {
                if n.is_text() {
                    cur.push_str(n.text().unwrap_or(""));
                } else if n.is_element() && n.tag_name().name() == "br" {
                    out.push(std::mem::take(&mut cur));
                }
            }
            out.push(cur);
            let out: Vec<String> = out
                .into_iter()
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|l| !l.is_empty())
                .collect();
            if !out.is_empty() {
                parts.push(out);
            }
        }
        let name = pretty_name(&key);
        song.sections.push(Section { key, name, parts });
    }
    Ok(song)
}

fn pretty_name(key: &str) -> String {
    let (letters, digits): (String, String) = key.chars().partition(|c| c.is_alphabetic());
    let base = match letters.as_str() {
        "v" => "Verse",
        "c" => "Chorus",
        "b" => "Bridge",
        "i" => "Intro",
        "e" | "o" => "Ending",
        "p" => "Pre-chorus",
        _ => return key.to_owned(),
    };
    if digits.is_empty() {
        base.into()
    } else {
        format!("{base} {digits}")
    }
}

impl Song {
    /// Sections in singing order; unknown keys in the arrangement are skipped.
    pub fn ordered_sections(&self) -> Vec<&Section> {
        if self.arrangement.is_empty() {
            self.sections.iter().collect()
        } else {
            self.arrangement
                .iter()
                .filter_map(|k| self.sections.iter().find(|s| &s.key == k))
                .collect()
        }
    }

    /// One slide per lyric part, in arrangement order, styled by `look`. `lines_per_slide` splits
    /// longer parts so lyrics stay large.
    pub fn to_slides(&self, look: &Look, lines_per_slide: usize) -> Vec<Slide> {
        let m = look.safe_margin;
        let mut out = Vec::new();
        let per = lines_per_slide.max(1);
        for sec in self.ordered_sections() {
            for (pi, part) in sec.parts.iter().enumerate() {
                for (ci, chunk) in part.chunks(per).enumerate() {
                    let paragraphs = chunk
                        .iter()
                        .map(|l| {
                            let mut r = Run::new(l.clone())
                                .sized(0.08 * look.font_scale)
                                .colored(look.text_color);
                            r.bold = look.bold;
                            Paragraph {
                                runs: vec![r],
                                ..Default::default()
                            }
                        })
                        .collect();
                    let mut tb =
                        TextBox::new(Rect::new(m, m, 1.0 - 2.0 * m, 1.0 - 2.0 * m), paragraphs);
                    tb.autofit = AutoFit::Fill;
                    tb.outline = look.outline;
                    tb.shadow = look.shadow;
                    let mut s = Slide::new(format!("{}-{}-{}-{}", self.id, sec.key, pi, ci));
                    s.label = sec.name.clone();
                    s.group = sec.name.clone();
                    s.background = look.background.clone();
                    s.elements = vec![Element::Text(tb)];
                    out.push(s);
                }
            }
        }
        out
    }
}

/// A look for lyrics over camera: outline and shadow for readability (the overlay render
/// ignores the background).
pub fn lyrics_over_video_look() -> Look {
    let mut l = Look::plain("Lyrics over video");
    l.outline = Some(Outline {
        color: Color(0, 0, 0, 255),
        width: 0.004,
    });
    l
}
