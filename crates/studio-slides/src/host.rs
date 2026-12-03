//! A deck as a host app (Swift, Kotlin) uses it: load from bytes, ask for slide N as a PNG at a size,
//! the stage information for slide N as JSON, and the import report. No state beyond the deck, so every
//! call is safe from any thread. The C interface in `studio-host-ffi` is a thin wrapper over this.

use crate::detect::slide_lines;
use crate::import::{flatten, pptx};
use crate::model::*;
use crate::render::render_slide;

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("not a deck this engine can open: {0}")]
    Unrecognised(String),
    #[error("{0}")]
    Import(String),
}

pub struct SlidesHost {
    deck: Deck,
}

impl SlidesHost {
    /// Open a deck from its bytes: a `.pptx` (zip), a PDF, a saved deck (JSON with `slides`) or the small
    /// synthetic form `{"titles": ["One", "Two"], "notes": ["..", ".."]}` used by app tests.
    pub fn load(bytes: &[u8]) -> Result<SlidesHost, HostError> {
        let deck = if bytes.starts_with(b"PK") {
            pptx::import(std::io::Cursor::new(bytes), "Deck")
                .map_err(|e| HostError::Import(e.to_string()))?
        } else if bytes.starts_with(b"%PDF") {
            flatten::pdf_to_deck(bytes, "Deck", 1280)
                .map_err(|e| HostError::Import(e.to_string()))?
        } else if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
            let v: serde_json::Value = serde_json::from_slice(bytes)
                .map_err(|e| HostError::Unrecognised(e.to_string()))?;
            if v.get("slides").is_some() {
                serde_json::from_value(v).map_err(|e| HostError::Import(e.to_string()))?
            } else if let Some(t) = v.get("titles").and_then(|t| t.as_array()) {
                let titles: Vec<String> = t
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect();
                let notes: Vec<String> = v
                    .get("notes")
                    .and_then(|n| n.as_array())
                    .map(|n| {
                        n.iter()
                            .filter_map(|x| x.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                synthetic(&titles, &notes)
            } else {
                return Err(HostError::Unrecognised(
                    "JSON without slides or titles".into(),
                ));
            }
        } else {
            return Err(HostError::Unrecognised(
                "not a .pptx, PDF or deck JSON".into(),
            ));
        };
        Ok(SlidesHost { deck })
    }

    pub fn from_deck(deck: Deck) -> SlidesHost {
        SlidesHost { deck }
    }

    pub fn deck(&self) -> &Deck {
        &self.deck
    }

    pub fn count(&self) -> usize {
        self.deck.slides.len()
    }

    /// Slide `index` (its finished state, animations done) as PNG bytes, `w` x `h` pixels.
    pub fn render_png(&self, index: usize, w: u32, h: u32) -> Option<Vec<u8>> {
        let s = self.deck.slides.get(index)?;
        if w == 0 || h == 0 || w.saturating_mul(h) > 64_000_000 {
            return None;
        }
        Some(render_slide(s, w, h).0.to_png())
    }

    fn title_of(&self, index: usize) -> String {
        let Some(s) = self.deck.slides.get(index) else {
            return String::new();
        };
        slide_lines(s)
            .into_iter()
            .next()
            .or_else(|| (!s.label.is_empty()).then(|| s.label.clone()))
            .unwrap_or_else(|| format!("Slide {}", index + 1))
    }

    /// `{"index":0,"count":3,"title":"..","next":"..|null","notes":"..","clicks":0}`
    pub fn stage_json(&self, index: usize) -> Option<String> {
        let s = self.deck.slides.get(index)?;
        let next = (index + 1 < self.count()).then(|| self.title_of(index + 1));
        Some(
            serde_json::json!({
                "index": index,
                "count": self.count(),
                "title": self.title_of(index),
                "next": next,
                "notes": s.notes,
                "clicks": s.clicks(),
            })
            .to_string(),
        )
    }

    /// `{"title":"..","origin":"..","aspect":1.77,"warnings":[..],"report":[{"status":"preserved|approximated|dropped","area":"..","detail":".."}]}`
    pub fn report_json(&self) -> String {
        serde_json::json!({
            "title": self.deck.title,
            "origin": self.deck.origin,
            "aspect": self.deck.aspect,
            "warnings": self.deck.warnings,
            "report": self.deck.report,
        })
        .to_string()
    }
}

/// A deck of title slides (white text on a distinct dark colour each) for app tests.
pub fn synthetic(titles: &[String], notes: &[String]) -> Deck {
    let palette = [
        Color::rgb(30, 58, 138),
        Color::rgb(21, 94, 117),
        Color::rgb(88, 28, 135),
        Color::rgb(22, 101, 52),
        Color::rgb(127, 29, 29),
    ];
    let slides = titles
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut tb = TextBox::new(
                Rect::new(0.08, 0.2, 0.84, 0.6),
                vec![Paragraph::plain(t.clone())],
            );
            tb.autofit = AutoFit::Fill;
            tb.paragraphs[0].runs[0].color = Color::WHITE;
            tb.paragraphs[0].runs[0].bold = true;
            tb.halign = HAlign::Center;
            tb.valign = VAlign::Middle;
            let mut s = Slide::new(format!("s{}", i + 1));
            s.background = Background::Solid {
                color: palette[i % palette.len()],
            };
            s.elements.push(Element::Text(tb));
            s.notes = notes.get(i).cloned().unwrap_or_default();
            s
        })
        .collect();
    Deck {
        id: "synthetic".into(),
        title: "Synthetic".into(),
        aspect: 16.0 / 9.0,
        slides,
        origin: "Synthetic deck".into(),
        ..Default::default()
    }
}
