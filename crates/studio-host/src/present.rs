//! The presentation surface: the slides, lyrics and reference text of `design/STUDIO-UI.md`
//! "Presentation presses" on the real engine. It owns the project library and the playlist, builds
//! the `Show` from them and installs it into the shared [`PilotHost`], so the autopilot
//! (`PilotSurface`) and the screens step the very same show.
//!
//! State: one item `{"kind":"presentation", ...}`. Ids stay internal; every playlist item carries
//! `kind` and `kindLabel` (see `studio_slides::kind_label`), and stage roles `role` and `roleLabel`.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::{json, Value};
use studio_core::time::Micros;
use studio_core::ui::{PressError, StateView, Surface};
use studio_pilot::host::PilotHost;
use studio_pilot::Mode;
use studio_slides::project::{Library, UserBible};
use studio_slides::show::{Action, Event, Layers, Show};
use studio_slides::*;

fn refuse(m: impl Into<String>) -> PressError {
    PressError::Refused(m.into())
}

/// A look as the page edits it: a name, a font family hint, a background and a text colour.
#[derive(Clone, Debug)]
struct UiLook {
    id: String,
    name: String,
    font: String,
    bg: String,
    color: String,
}

impl UiLook {
    fn to_look(&self) -> Look {
        let mut l = Look::plain(&self.name);
        if let Some(c) = Color::parse_hex(&self.bg) {
            l.background = Background::Solid { color: c };
        }
        if let Some(c) = Color::parse_hex(&self.color) {
            l.text_color = c;
        }
        l
    }
}

#[derive(Clone, Debug)]
struct Item {
    id: String,
    item: PlaylistItem,
    name: String,
}

pub struct PresentationSurface {
    host: Arc<Mutex<PilotHost>>,
    lib: Library,
    items: Vec<Item>,
    looks: Vec<UiLook>,
    look: String,
    enabled: bool,
    seq: u32,
    /// Text the operator edited, by slide id, applied again whenever the show is rebuilt.
    edits: HashMap<String, String>,
    /// Why items could not be shown, by item id.
    skipped: HashMap<String, String>,
    import_report: Option<Value>,
    now: Micros,
}

impl PresentationSurface {
    pub fn new(host: Arc<Mutex<PilotHost>>) -> Self {
        PresentationSurface {
            host,
            lib: Library::default(),
            items: vec![],
            looks: vec![
                UiLook {
                    id: "look1".into(),
                    name: "Light on dark".into(),
                    font: "sans".into(),
                    bg: "#14213d".into(),
                    color: "#ffffff".into(),
                },
                UiLook {
                    id: "look2".into(),
                    name: "Dark on light".into(),
                    font: "sans".into(),
                    bg: "#f4f1ea".into(),
                    color: "#1b1b1b".into(),
                },
            ],
            look: "look1".into(),
            enabled: false,
            seq: 0,
            edits: HashMap::new(),
            skipped: HashMap::new(),
            import_report: None,
            now: 0,
        }
    }

    /// The project the operator has open (saved and loaded by the app).
    pub fn library(&self) -> &Library {
        &self.lib
    }

    fn next_id(&mut self, p: &str) -> String {
        self.seq += 1;
        format!("{p}{}", self.seq)
    }

    fn current_look(&self) -> Look {
        self.looks
            .iter()
            .find(|l| l.id == self.look)
            .map(UiLook::to_look)
            .unwrap_or_else(|| Look::plain("Plain"))
    }

    /// Build the show from the playlist and hand it to the shared host, keeping the live position.
    fn rebuild(&mut self) {
        let list = Playlist {
            name: "Playlist".into(),
            items: self.items.iter().map(|i| i.item.clone()).collect(),
        };
        let (mut show, skipped) = Show::load(&self.lib, &list, &self.current_look());
        self.skipped = skipped
            .iter()
            .filter_map(|(i, why)| self.items.get(*i).map(|it| (it.id.clone(), why.clone())))
            .collect();
        for i in 0..show.len() {
            let id = show.cues()[i].slide.id.clone();
            if let Some(text) = self.edits.get(&id) {
                let text = text.clone();
                show.edit_slide(i, |s| set_text(s, &text));
            }
        }
        let (mode, reference) = self.follow_mode();
        let live = self.host.lock().ok().and_then(|h| {
            h.pilot()
                .and_then(|p| p.show.index().map(|i| (i, p.show.cues().len())))
        });
        let mut h = match self.host.lock() {
            Ok(h) => h,
            Err(_) => return,
        };
        h.load_show(show, mode, reference.as_deref());
        // stay on the same slide when the list only grew or changed behind it
        if let (Some((i, n)), Some(p)) = (live, h.pilot_mut()) {
            if n == p.show.cues().len() {
                p.show.apply(&Action::Goto { index: i });
            }
        }
    }

    fn follow_mode(&self) -> (Mode, Option<String>) {
        let reference = self
            .lib
            .bibles
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        (Mode::Songs, (!reference.is_empty()).then_some(reference))
    }

    fn with_show<R>(&self, f: impl FnOnce(&Show) -> R) -> Option<R> {
        let h = self.host.lock().ok()?;
        h.pilot().map(|p| f(&p.show))
    }

    fn act(&mut self, a: &Action) -> Result<(), PressError> {
        let events = {
            let mut h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
            if !h.loaded() {
                drop(h);
                self.rebuild();
                h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
            }
            h.apply(a).map_err(refuse)?
        };
        for e in events {
            if let Event::SongShown { song } = e {
                if let Some(s) = self.lib.songs.iter().find(|s| s.id == song).cloned() {
                    self.lib.log_usage(&s, self.now / 1_000_000);
                }
            }
        }
        Ok(())
    }

    /// Global cue index of `(item id, slide in item)`.
    fn cue_of(&self, item: &str, slide: usize) -> Option<usize> {
        let at = self.items.iter().position(|i| i.id == item)?;
        self.with_show(|s| {
            s.cues()
                .iter()
                .enumerate()
                .filter(|(_, c)| c.item_index == at)
                .nth(slide)
                .map(|(i, _)| i)
        })
        .flatten()
    }

    fn add_item(&mut self, item: PlaylistItem, name: String) -> String {
        let id = self.next_id("i");
        self.items.push(Item {
            id: id.clone(),
            item,
            name,
        });
        self.rebuild();
        id
    }

    fn import(&mut self, arg: &Value) -> Result<(), PressError> {
        let name = arg
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| refuse("Say which file to import"))?
            .to_owned();
        let low = name.to_lowercase();
        let bytes = file_bytes(arg).map_err(refuse)?;
        let title = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(a, _)| a)
            .to_owned();
        let deck = if low.ends_with(".pptx") {
            import::pptx::import(Cursor::new(&bytes), &title).map_err(|e| refuse(e.to_string()))?
        } else if low.ends_with(".pdf") {
            import::flatten::pdf_to_deck(&bytes, &title, 1280).map_err(|e| refuse(e.to_string()))?
        } else {
            return Err(refuse(
                "Studio imports PowerPoint (.pptx) and PDF files. Keynote and Google Slides: export to PowerPoint or PDF first",
            ));
        };
        let mut deck = deck;
        deck.id = self.next_id("deck");
        let mut items: Vec<Value> = deck
            .report
            .iter()
            .map(|r| {
                json!({
                    "severity": match r.status {
                        ReportStatus::Preserved => "Preserved",
                        ReportStatus::Approximated => "Approximated",
                        ReportStatus::Dropped => "Dropped",
                    },
                    "area": r.area, "detail": r.detail, "source": name, "count": 1,
                })
            })
            .collect();
        for w in &deck.warnings {
            items.push(json!({"severity": "Unknown", "area": "Import", "detail": w, "source": name, "count": 1}));
        }
        let count = |s: &str| items.iter().filter(|i| i["severity"] == s).count();
        let counts = json!({"Preserved": count("Preserved"), "Approximated": count("Approximated"), "Dropped": count("Dropped"), "Unknown": count("Unknown")});
        let text = items
            .iter()
            .map(|i| {
                format!(
                    "{}: {}: {} ({})",
                    i["severity"].as_str().unwrap_or(""),
                    i["area"].as_str().unwrap_or(""),
                    i["detail"].as_str().unwrap_or(""),
                    name
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.import_report =
            Some(json!({"name": name, "counts": counts, "items": items, "text": text}));
        for d in &deck.slides {
            let _ = d; // slide ids are unique per deck
        }
        let deck_id = deck.id.clone();
        let label = format!("{} ({name})", deck.title);
        self.lib.decks.push(deck);
        self.add_item(PlaylistItem::Deck { deck: deck_id }, label);
        Ok(())
    }

    fn song_save(&mut self, a: &Value) -> Result<(), PressError> {
        let title = a
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| refuse("Give the song a title"))?
            .to_owned();
        let id = match a.get("id").and_then(Value::as_str) {
            Some(i) if !i.is_empty() => i.to_owned(),
            _ => self.next_id("song"),
        };
        let mut sections = vec![];
        for (k, s) in a
            .get("sections")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            let key = match s.get("id").and_then(Value::as_str) {
                Some(i) if !i.is_empty() => i.to_owned(),
                _ => format!("s{}", k + 1),
            };
            let text = s.get("text").and_then(Value::as_str).unwrap_or("");
            let parts: Vec<Vec<String>> = text
                .split("\n\n")
                .map(|p| {
                    p.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .filter(|p| !p.is_empty())
                .collect();
            sections.push(Section {
                key,
                name: s
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Section")
                    .to_owned(),
                parts,
            });
        }
        let arrangement: Vec<String> = a
            .get("arrangement")
            .and_then(Value::as_array)
            .map(|v| {
                v.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if !arrangement
            .iter()
            .all(|k| sections.iter().any(|s| &s.key == k))
        {
            return Err(refuse("The order uses a section that doesn't exist"));
        }
        let ccli = a
            .get("ccli")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let song = Song {
            id: id.clone(),
            title,
            authors: a
                .get("author")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|s| vec![s.trim().to_owned()])
                .unwrap_or_default(),
            ccli_number: ccli,
            sections,
            arrangement,
            ..Default::default()
        };
        match self.lib.songs.iter().position(|s| s.id == id) {
            Some(i) => self.lib.songs[i] = song,
            None => self.lib.songs.push(song),
        }
        self.rebuild();
        Ok(())
    }

    fn reference_add(&mut self, a: &Value) -> Result<(), PressError> {
        let reference = a
            .get("ref")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        let tr = a.get("translation").and_then(Value::as_str).unwrap_or("");
        let text = self
            .lib
            .bibles
            .iter()
            .find(|b| b.id == tr)
            .ok_or_else(|| refuse("Pick a reference text"))?;
        let parsed = scripture::parse_reference(&reference).map_err(|e| refuse(e.to_string()))?;
        let t = text.parse().map_err(|e| refuse(e.to_string()))?;
        if t.to_slides(&parsed, &self.current_look(), 3).is_empty() {
            return Err(refuse(format!(
                "Couldn't find \"{reference}\" in that reference text. Try a reference like Chapter 3:16"
            )));
        }
        let label = format!("{reference} ({})", tr.to_uppercase());
        self.add_item(
            PlaylistItem::Scripture {
                reference,
                translation: tr.to_owned(),
            },
            label,
        );
        Ok(())
    }

    fn resource_add(&mut self, a: &Value) -> Result<(), PressError> {
        let name = a
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| refuse("Say which file to add"))?
            .to_owned();
        if !name.to_lowercase().ends_with(".txt") && !name.to_lowercase().ends_with(".vpl") {
            return Err(refuse(
                "Add a text file with one passage per line (BOOK chapter:verse text)",
            ));
        }
        let bytes = file_bytes(a).map_err(refuse)?;
        let text = String::from_utf8(bytes).map_err(|_| refuse("The file is not UTF-8 text"))?;
        let id = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(a, _)| a)
            .to_lowercase()
            .replace(' ', "-");
        let b = UserBible {
            id,
            name: name.clone(),
            rights: "Added by the user".into(),
            text,
        };
        b.parse().map_err(|e| refuse(e.to_string()))?;
        self.lib.bibles.retain(|x| x.id != b.id);
        self.lib.bibles.push(b);
        Ok(())
    }

    fn item_json(&self, at: usize, it: &Item, cues: &[(usize, String, String, String)]) -> Value {
        let slides: Vec<Value> = cues
            .iter()
            .filter(|c| c.0 == at)
            .map(|c| json!({"id": c.1, "text": c.2, "notes": c.3}))
            .collect();
        let mut v = json!({
            "id": it.id,
            "kind": it.item.kind(),
            "kindLabel": it.item.kind_label(),
            "name": it.name,
            "slides": slides,
        });
        if let PlaylistItem::Song { song } = &it.item {
            v["songId"] = json!(song);
        }
        if let Some(why) = self.skipped.get(&it.id) {
            v["problem"] = json!(why);
        }
        v
    }

    fn item_json_state(&self) -> Value {
        let cues: Vec<(usize, String, String, String)> = self
            .with_show(|s| {
                s.cues()
                    .iter()
                    .map(|c| {
                        (
                            c.item_index,
                            c.slide.id.clone(),
                            slide_text(&c.slide),
                            c.slide.notes.clone(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let playlist: Vec<Value> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| self.item_json(i, it, &cues))
            .collect();
        let (live, layers, black, countdown) = self
            .with_show(|s| {
                let snap = s.snapshot();
                let live = s.index().and_then(|i| {
                    let c = s.cues().get(i)?;
                    let first = s.cues().iter().position(|x| x.item_index == c.item_index)?;
                    Some((c.item_index, i - first))
                });
                (live, snap.layers, snap.black, snap.countdown)
            })
            .unwrap_or((None, Layers::ALL, false, None));
        let live_json = json!({
            "item": live.and_then(|(i, _)| self.items.get(i)).map(|i| i.id.clone()),
            "slide": live.map(|(_, s)| s),
            "cleared": {"text": !layers.text, "media": !layers.media, "props": !layers.props},
            "black": black,
        });
        let songs: Vec<Value> = self
            .lib
            .songs
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "title": s.title,
                    "author": s.authors.join(", "),
                    "ccli": s.ccli_number.clone().unwrap_or_default(),
                    "sections": s.sections.iter().map(|x| json!({
                        "id": x.key, "name": x.name,
                        "text": x.parts.iter().map(|p| p.join("\n")).collect::<Vec<_>>().join("\n\n"),
                    })).collect::<Vec<_>>(),
                    "arrangement": s.arrangement,
                })
            })
            .collect();
        let triggers: Vec<Value> = self
            .items
            .iter()
            .filter(|i| !self.skipped.contains_key(&i.id))
            .map(|i| json!({"id": i.id, "label": i.name, "item": i.id, "slide": 0}))
            .collect();
        let usage: Vec<Value> = self
            .lib
            .usage
            .iter()
            .map(|u| json!({"item": u.song, "title": u.title, "at": u.at}))
            .collect();
        let mut v = json!({
            "kind": "presentation",
            "available": true,
            "enabled": self.enabled,
            "playlist": playlist,
            "live": live_json,
            "looks": self.looks.iter().map(|l| json!({"id": l.id, "name": l.name, "font": l.font, "bg": l.bg, "color": l.color})).collect::<Vec<_>>(),
            "look": self.look,
            "songs": songs,
            "translations": self.lib.bibles.iter().map(|b| json!({"id": b.id, "name": format!("{} (your file)", b.name)})).collect::<Vec<_>>(),
            "resources": self.lib.bibles.iter().map(|b| json!({"id": b.id, "kind": "bible", "name": b.name})).collect::<Vec<_>>(),
            "triggers": triggers,
            "usage": usage,
            "outputs": [],
            "roles": [],
            "stage": {"elements": []},
            "program": {"on": false, "mode": "lower"},
            "importReport": self.import_report,
        });
        if let Some((_, ms)) = countdown {
            v["countdownLeft"] = json!(ms.max(0));
        }
        v
    }
}

/// Bytes of a file the page named: inline base64 `data`, inline `text`, or a `path` on this computer.
fn file_bytes(a: &Value) -> Result<Vec<u8>, String> {
    if let Some(d) = a.get("data").and_then(Value::as_str) {
        return base64::engine::general_purpose::STANDARD
            .decode(d.trim())
            .map_err(|e| format!("The file data is not valid: {e}"));
    }
    if let Some(t) = a.get("text").and_then(Value::as_str) {
        return Ok(t.as_bytes().to_vec());
    }
    if let Some(p) = a.get("path").and_then(Value::as_str) {
        return std::fs::read(p).map_err(|e| format!("Cannot read {p}: {e}"));
    }
    Err("Give the file's contents (data, text or path)".into())
}

/// All the words on a slide, one line per paragraph.
pub fn slide_text(s: &Slide) -> String {
    let mut out: Vec<String> = vec![];
    for e in &s.elements {
        if let Some(tb) = anim::text_of(e) {
            for p in &tb.paragraphs {
                let t = p.text();
                if !t.trim().is_empty() {
                    out.push(t);
                }
            }
        }
    }
    out.join("\n")
}

/// Replace the words on a slide with `text` (one paragraph per line): the first text box takes them,
/// keeping its first run's look, and the other text boxes are emptied.
fn set_text(s: &mut Slide, text: &str) {
    let mut first = true;
    for e in &mut s.elements {
        if let Element::Text(tb) = e {
            if !first {
                tb.paragraphs.clear();
                continue;
            }
            first = false;
            let style = tb.paragraphs.first().and_then(|p| p.runs.first()).cloned();
            tb.paragraphs = text
                .lines()
                .map(|l| {
                    let mut r = style.clone().unwrap_or_else(|| Run::new(String::new()));
                    r.text = l.to_owned();
                    Paragraph {
                        runs: vec![r],
                        ..Default::default()
                    }
                })
                .collect();
        }
    }
}

impl Surface for PresentationSurface {
    fn state(&self) -> StateView {
        StateView {
            title: "Presentation".into(),
            items: vec![self.item_json_state()],
            ..Default::default()
        }
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        if !id.starts_with("pres_") {
            return Err(PressError::Unknown(id.into()));
        }
        self.now = self.now.max(now);
        let need = |what: &str| arg.ok_or_else(|| refuse(format!("Missing {what}")));
        match id {
            "pres_enable" => {
                self.enabled = arg.and_then(Value::as_bool).unwrap_or(!self.enabled);
                if self.enabled && !self.host.lock().map(|h| h.loaded()).unwrap_or(false) {
                    self.rebuild();
                }
                Ok(())
            }
            "pres_goto" => {
                let a = need("slide")?;
                let item = a.get("item").and_then(Value::as_str).unwrap_or("");
                let slide = a.get("slide").and_then(Value::as_u64).unwrap_or(0) as usize;
                let index = self
                    .cue_of(item, slide)
                    .ok_or_else(|| refuse("No such slide"))?;
                self.act(&Action::Goto { index })
            }
            "pres_step" => {
                let by = need("direction")?.as_i64().unwrap_or(1);
                let (idx, len) = self
                    .with_show(|s| (s.index(), s.len()))
                    .unwrap_or((None, 0));
                if len == 0 {
                    return Err(refuse("Add something to the playlist first"));
                }
                if by < 0 && idx.is_none_or(|i| i == 0) && idx.is_some() {
                    return Err(refuse("That's the first slide"));
                }
                if by > 0 && idx.is_some_and(|i| i + 1 >= len) {
                    return Err(refuse("That was the last slide"));
                }
                self.act(&if by < 0 { Action::Prev } else { Action::Next })
            }
            "pres_clear" => {
                let what = need("layer")?.as_str().unwrap_or("").to_owned();
                let (layers, black) = self
                    .with_show(|s| {
                        let sn = s.snapshot();
                        (sn.layers, sn.black)
                    })
                    .unwrap_or((Layers::ALL, false));
                let a = match what.as_str() {
                    "all" => Action::ClearAll,
                    "black" => Action::Black { on: !black },
                    "text" if layers.text => Action::ClearText,
                    "media" if layers.media => Action::ClearMedia,
                    "props" if layers.props => Action::ClearProps,
                    "text" | "media" | "props" => Action::Restore,
                    _ => return Err(refuse("Clear text, media, props, all or black")),
                };
                self.act(&a)
            }
            "pres_slide_edit" => {
                let a = need("slide")?;
                let item = a.get("item").and_then(Value::as_str).unwrap_or("");
                let slide = a.get("slide").and_then(Value::as_u64).unwrap_or(0) as usize;
                let text: String = a
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(400)
                    .collect();
                let index = self
                    .cue_of(item, slide)
                    .ok_or_else(|| refuse("No such slide"))?;
                let sid = self
                    .with_show(|s| s.cues()[index].slide.id.clone())
                    .unwrap_or_default();
                self.edits.insert(sid, text.clone());
                let mut h = self.host.lock().map_err(|_| refuse("The engine stopped"))?;
                if let Some(p) = h.pilot_mut() {
                    p.show.edit_slide(index, |s| set_text(s, &text));
                }
                Ok(())
            }
            "pres_item_remove" => {
                let rid = need("item")?.as_str().unwrap_or("").to_owned();
                self.items.retain(|i| i.id != rid);
                self.rebuild();
                Ok(())
            }
            "pres_item_move" => {
                let a = need("move")?;
                let index = a.get("index").and_then(Value::as_i64).unwrap_or(-1);
                let by = a.get("by").and_then(Value::as_i64).unwrap_or(0);
                let to = index + by;
                if index < 0 || index as usize >= self.items.len() {
                    return Err(refuse("No such item"));
                }
                if to >= 0 && (to as usize) < self.items.len() {
                    self.items.swap(index as usize, to as usize);
                    self.rebuild();
                }
                Ok(())
            }
            "pres_announce_add" => {
                let text = need("text")?.as_str().unwrap_or("").trim().to_owned();
                if text.is_empty() {
                    return Err(refuse("Type the announcement"));
                }
                let name: String = text.chars().take(40).collect();
                self.add_item(PlaylistItem::Message { text }, name);
                Ok(())
            }
            "pres_import" => self.import(need("file")?),
            "pres_import_dismiss" => {
                self.import_report = None;
                Ok(())
            }
            "pres_song_save" => self.song_save(need("song")?),
            "pres_song_add" => {
                let sid = need("song")?.as_str().unwrap_or("").to_owned();
                let title = self
                    .lib
                    .songs
                    .iter()
                    .find(|s| s.id == sid)
                    .map(|s| s.title.clone())
                    .ok_or_else(|| refuse("No such song"))?;
                self.add_item(PlaylistItem::Song { song: sid }, title);
                Ok(())
            }
            "pres_scripture_add" => self.reference_add(need("reference")?),
            "pres_resource_add" => self.resource_add(need("file")?),
            "pres_resource_remove" => {
                let rid = need("resource")?.as_str().unwrap_or("").to_owned();
                self.lib.bibles.retain(|b| b.id != rid);
                self.items.retain(|i| {
                    !matches!(&i.item, PlaylistItem::Scripture { translation, .. } if *translation == rid)
                });
                self.rebuild();
                Ok(())
            }
            "pres_look_apply" => {
                let lid = need("look")?.as_str().unwrap_or("").to_owned();
                if !self.looks.iter().any(|l| l.id == lid) {
                    return Err(refuse("No such look"));
                }
                self.look = lid;
                self.rebuild();
                Ok(())
            }
            "pres_look_save" => {
                let a = need("look")?;
                let name = a
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| refuse("Name the look"))?
                    .to_owned();
                let text =
                    |k: &str, d: &str| a.get(k).and_then(Value::as_str).unwrap_or(d).to_owned();
                let id = self.next_id("look");
                self.looks.push(UiLook {
                    id: id.clone(),
                    name,
                    font: text("font", "sans"),
                    bg: text("bg", "#000000"),
                    color: text("color", "#ffffff"),
                });
                self.look = id;
                self.rebuild();
                Ok(())
            }
            "pres_trigger" => {
                let tid = need("trigger")?.as_str().unwrap_or("").to_owned();
                let index = self
                    .cue_of(&tid, 0)
                    .ok_or_else(|| refuse("No such trigger"))?;
                self.act(&Action::Goto { index })
            }
            "pres_countdown" => {
                let secs = need("seconds")?.as_f64().unwrap_or(0.0);
                if secs > 0.0 {
                    self.act(&Action::Countdown {
                        seconds: secs as u32,
                        label: "Countdown".into(),
                    })
                } else {
                    self.act(&Action::StopCountdown)
                }
            }
            _ => Err(PressError::Unknown(id.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _value: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}
