//! Running the show: the playlist flattened into a cue list of slides, stepping, clear layers,
//! black, messages, countdown and clock, live edit, and the trigger map that turns keys, clicker
//! buttons, phone-remote commands, MIDI notes and Stream Deck buttons into the same actions.
//! Pure state (no clock, no threads): callers pass the time in, so tests are exact.

use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::project::Library;
use crate::scripture;

/// What each layer of the output currently shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layers {
    pub text: bool,
    pub media: bool,
    pub props: bool,
}

impl Layers {
    pub const ALL: Layers = Layers {
        text: true,
        media: true,
        props: true,
    };
}

#[derive(Clone, Debug, PartialEq)]
struct Countdown {
    label: String,
    /// Remaining milliseconds when last ticked.
    remaining_ms: i64,
    running: bool,
}

/// One entry of the flattened cue list.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub slide: Slide,
    /// "Song: Amazing Grace", "Deck: Announcements", "Scripture: John 3:16"...
    pub item: String,
    /// Index of the playlist item it came from.
    pub item_index: usize,
    /// Set when showing this cue counts as using a song (for the usage log).
    pub song: Option<String>,
    /// First cue of its playlist item.
    pub starts_item: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Next,
    Prev,
    Goto {
        index: usize,
    },
    NextItem,
    PrevItem,
    ClearText,
    ClearMedia,
    ClearProps,
    ClearAll,
    /// Bring everything back after a clear.
    Restore,
    Black {
        on: bool,
    },
    Message {
        text: Option<String>,
    },
    Countdown {
        seconds: u32,
        label: String,
    },
    StopCountdown,
    /// Show a slide that is not in the playlist (a quick scripture or announcement), then step on.
    Insert {
        slide_json: String,
    },
    /// Move to a position, the stage first: the audience follows after the lead time. The autopilot
    /// calls this.
    AdvanceTo {
        index: usize,
    },
    /// Set the lead: the stage shows a slide this many milliseconds before the audience.
    SetLead {
        ms: u32,
    },
}

/// Something worth recording that happened while applying an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    SongShown { song: String },
    Changed,
}

/// Everything an output needs to draw a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// Bumps on every visible change; outputs skip frames whose `seq` they already drew.
    pub seq: u64,
    pub current: Option<Slide>,
    pub next: Option<Slide>,
    pub notes: String,
    pub item: String,
    pub index: usize,
    pub total: usize,
    pub layers: Layers,
    pub black: bool,
    pub message: Option<String>,
    pub countdown: Option<(String, i64)>,
    /// What the stage display shows: it can be ahead of the audience (see [`Show::advance_to`]).
    pub stage_index: Option<usize>,
    pub stage_current: Option<Slide>,
    pub stage_next: Option<Slide>,
    pub stage_after: Option<Slide>,
    /// Notes of the slide the stage is on.
    pub stage_notes: String,
    /// Milliseconds until the audience screens catch up with the stage, when the stage is ahead.
    pub audience_in_ms: Option<i64>,
    /// Label of the stage slide's part ("Chorus") from its group or label, for the position marker.
    pub stage_label: String,
    /// Animation clicks played on the current slide, and ms since the latest one started.
    pub build_step: u32,
    pub build_ms: i64,
    /// The current picture of a motion background, when a player is registered for it.
    pub backdrop: Option<std::sync::Arc<crate::frame::Frame>>,
}

#[derive(Debug, Default)]
pub struct Show {
    cues: Vec<Cue>,
    index: usize,
    started: bool,
    layers: Option<Layers>,
    black: bool,
    message: Option<String>,
    countdown: Option<Countdown>,
    seq: u64,
    /// When the current slide asked to auto-advance: remaining ms.
    auto_ms: Option<i64>,
    /// The stage is ahead of the audience: (target index, ms until the audience gets there).
    pending: Option<(usize, i64)>,
    stage_idx: Option<usize>,
    /// How long the stage shows a slide before the audience advances to it (0 = together).
    lead_ms: i64,
    /// Animation clicks played on the current slide, and ms since the latest one started.
    build_step: u32,
    build_ms: i64,
    /// Motion backgrounds by source name, and how long the current slide has been up (for the loop).
    motion: MotionMap,
    motion_ms: i64,
}

/// The registered motion sources (a `dyn` trait object is not `Debug`).
#[derive(Default, Clone)]
struct MotionMap(
    std::collections::HashMap<String, std::sync::Arc<dyn crate::motion::MotionSource>>,
);

impl std::fmt::Debug for MotionMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ShowError {
    #[error("playlist item {0}: {1}")]
    Item(usize, String),
}

/// A playlist item that could not be turned into slides: reported, not fatal.
pub type Skipped = (usize, String);

impl Show {
    pub fn new() -> Show {
        Show::default()
    }

    /// Flatten a playlist against the library. Items that cannot be resolved are returned so the
    /// UI can show them in red; the rest still load.
    pub fn load(lib: &Library, list: &Playlist, look: &Look) -> (Show, Vec<Skipped>) {
        let mut cues = Vec::new();
        let mut skipped = Vec::new();
        for (i, item) in list.items.iter().enumerate() {
            let mut add = |item_name: String, song: Option<String>, slides: Vec<Slide>| {
                for (k, s) in slides.into_iter().enumerate() {
                    cues.push(Cue {
                        slide: s,
                        item: item_name.clone(),
                        item_index: i,
                        song: song.clone().filter(|_| k == 0),
                        starts_item: k == 0,
                    });
                }
            };
            match item {
                PlaylistItem::Deck { deck } => match lib.decks.iter().find(|d| &d.id == deck) {
                    Some(d) => add(format!("Deck: {}", d.title), None, d.slides.clone()),
                    None => skipped.push((i, format!("deck \"{deck}\" is not in the library"))),
                },
                PlaylistItem::Song { song } => match lib.songs.iter().find(|s| &s.id == song) {
                    Some(s) => add(
                        format!("Song: {}", s.title),
                        Some(s.id.clone()),
                        s.to_slides(look, 4),
                    ),
                    None => skipped.push((i, format!("song \"{song}\" is not in the library"))),
                },
                PlaylistItem::Scripture {
                    reference,
                    translation,
                } => {
                    let bible = lib.bibles.iter().find(|b| &b.id == translation);
                    match (scripture::parse_reference(reference), bible) {
                        (Ok(r), Some(b)) => match b.parse() {
                            Ok(t) => {
                                let slides = t.to_slides(&r, look, 3);
                                if slides.is_empty() {
                                    skipped.push((i, format!("{reference} is not in {translation}")));
                                } else {
                                    add(format!("Scripture: {reference}"), None, slides)
                                }
                            }
                            Err(e) => skipped.push((i, e.to_string())),
                        },
                        (Err(e), _) => skipped.push((i, e.to_string())),
                        (_, None) => skipped.push((
                            i,
                            format!("no Bible file named \"{translation}\" has been added (SnapEye includes no scripture; add your own file)"),
                        )),
                    }
                }
                PlaylistItem::Message { text } => {
                    let mut s = Slide::new(format!("msg-{i}"));
                    s.background = look.background.clone();
                    let mut tb = TextBox::new(
                        Rect::new(0.05, 0.05, 0.9, 0.9),
                        vec![Paragraph::plain(text.clone())],
                    );
                    tb.autofit = AutoFit::Fill;
                    tb.shadow = look.shadow;
                    s.elements.push(Element::Text(tb));
                    add("Message".into(), None, vec![s]);
                }
                PlaylistItem::Countdown { seconds, label } => {
                    let mut s = Slide::new(format!("cd-{i}"));
                    s.background = look.background.clone();
                    s.label = format!("Countdown {label}");
                    s.notes = format!("Countdown of {seconds} seconds: {label}");
                    s.auto_advance_s = None;
                    add(format!("Countdown: {label}"), None, vec![s]);
                }
                PlaylistItem::Media { path } => {
                    let mut s = Slide::new(format!("media-{i}"));
                    s.background = Background::Motion {
                        source: path.clone(),
                        fallback: Color::BLACK,
                    };
                    s.label = path.rsplit('/').next().unwrap_or(path).to_owned();
                    add(format!("Media: {path}"), None, vec![s]);
                }
            }
        }
        (
            Show {
                cues,
                ..Show::default()
            },
            skipped,
        )
    }

    pub fn from_slides(slides: Vec<Slide>) -> Show {
        let cues = slides
            .into_iter()
            .map(|s| Cue {
                slide: s,
                item: "Slides".into(),
                item_index: 0,
                song: None,
                starts_item: false,
            })
            .collect();
        Show {
            cues,
            ..Show::default()
        }
    }

    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }

    pub fn len(&self) -> usize {
        self.cues.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cues.is_empty()
    }

    /// The live slide index, `None` before the first trigger.
    pub fn index(&self) -> Option<usize> {
        self.started.then_some(self.index)
    }

    fn bump(&mut self) {
        self.seq += 1;
    }

    fn goto(&mut self, i: usize, events: &mut Vec<Event>) {
        if self.cues.is_empty() {
            return;
        }
        let i = i.min(self.cues.len() - 1);
        self.index = i;
        self.started = true;
        self.stage_idx = Some(i);
        self.pending = None;
        self.build_step = 0;
        self.build_ms = 0;
        self.motion_ms = 0;
        self.black = false;
        self.layers = None;
        self.auto_ms = self.cues[i]
            .slide
            .auto_advance_s
            .map(|s| (s * 1000.0) as i64);
        if let Some(song) = &self.cues[i].song {
            events.push(Event::SongShown { song: song.clone() });
        }
        // a countdown item starts its own timer
        if let Some(t) = self.cues[i].slide.notes.strip_prefix("Countdown of ") {
            if let Some(secs) = t.split(' ').next().and_then(|n| n.parse::<i64>().ok()) {
                let label = t
                    .split_once(": ")
                    .map(|x| x.1.to_owned())
                    .unwrap_or_default();
                self.countdown = Some(Countdown {
                    label,
                    remaining_ms: secs * 1000,
                    running: true,
                });
            }
        } else {
            self.countdown = None;
        }
        self.bump();
    }

    /// Show `index` on the stage now and on the audience screens after the lead time (at once when
    /// the lead is 0). A later `advance_to` replaces one still waiting; the audience never skips
    /// back and forth.
    fn advance_to(&mut self, index: usize, ev: &mut Vec<Event>) {
        if self.cues.is_empty() {
            return;
        }
        let i = index.min(self.cues.len() - 1);
        if self.lead_ms == 0 || !self.started {
            self.goto(i, ev);
            return;
        }
        if self.started && i == self.index && self.pending.is_none() {
            return;
        }
        self.stage_idx = Some(i);
        self.pending = Some((i, self.lead_ms));
        self.bump();
    }

    /// Register the player for a motion background: `source` is the name a slide's
    /// `Background::Motion { source }` carries.
    pub fn set_motion(
        &mut self,
        source: impl Into<String>,
        player: std::sync::Arc<dyn crate::motion::MotionSource>,
    ) {
        self.motion.0.insert(source.into(), player);
        self.bump();
    }

    fn current_motion(&self) -> Option<&std::sync::Arc<dyn crate::motion::MotionSource>> {
        let cue = self.started.then(|| self.cues.get(self.index)).flatten()?;
        match &cue.slide.background {
            Background::Motion { source, .. } => self.motion.0.get(source),
            _ => None,
        }
    }

    pub fn lead_ms(&self) -> i64 {
        self.lead_ms
    }

    pub fn apply(&mut self, a: &Action) -> Vec<Event> {
        let mut ev = Vec::new();
        match a {
            Action::Next => {
                let clicks = self
                    .started
                    .then(|| self.cues.get(self.index))
                    .flatten()
                    .map(|c| c.slide.clicks())
                    .unwrap_or(0);
                if self.started && self.build_step < clicks {
                    // the next click plays the next animation on this slide
                    self.build_step += 1;
                    self.build_ms = 0;
                    self.bump();
                } else if !self.started {
                    self.goto(0, &mut ev);
                } else if self.index + 1 < self.cues.len() {
                    self.goto(self.index + 1, &mut ev);
                }
            }
            Action::Prev => {
                if self.started && self.build_step > 0 {
                    self.build_step -= 1;
                    self.build_ms = i64::MAX / 4; // the earlier state, finished
                    self.bump();
                } else if self.started && self.index > 0 {
                    self.goto(self.index - 1, &mut ev);
                }
            }
            Action::Goto { index } => self.goto(*index, &mut ev),
            Action::AdvanceTo { index } => self.advance_to(*index, &mut ev),
            Action::SetLead { ms } => {
                self.lead_ms = *ms as i64;
                self.bump();
            }
            Action::NextItem => {
                let cur = self
                    .cues
                    .get(self.index)
                    .map(|c| c.item_index)
                    .filter(|_| self.started);
                let target = self
                    .cues
                    .iter()
                    .position(|c| c.starts_item && cur.map(|ci| c.item_index > ci).unwrap_or(true));
                if let Some(t) = target {
                    self.goto(t, &mut ev);
                }
            }
            Action::PrevItem => {
                if let Some(c) = self.cues.get(self.index).filter(|_| self.started) {
                    // first press goes to the start of this item, second to the previous item
                    let start = self
                        .cues
                        .iter()
                        .position(|x| x.item_index == c.item_index)
                        .unwrap_or(0);
                    let target = if start < self.index {
                        start
                    } else {
                        self.cues
                            .iter()
                            .rposition(|x| x.item_index < c.item_index && x.starts_item)
                            .unwrap_or(0)
                    };
                    self.goto(target, &mut ev);
                }
            }
            Action::ClearText => self.set_layers(|l| l.text = false),
            Action::ClearMedia => self.set_layers(|l| l.media = false),
            Action::ClearProps => self.set_layers(|l| l.props = false),
            Action::ClearAll => {
                self.set_layers(|l| {
                    *l = Layers {
                        text: false,
                        media: false,
                        props: false,
                    }
                });
                self.message = None;
            }
            Action::Restore => {
                self.layers = None;
                self.bump();
            }
            Action::Black { on } => {
                self.black = *on;
                self.bump();
            }
            Action::Message { text } => {
                self.message = text.clone().filter(|t| !t.trim().is_empty());
                self.bump();
            }
            Action::Countdown { seconds, label } => {
                self.countdown = Some(Countdown {
                    label: label.clone(),
                    remaining_ms: *seconds as i64 * 1000,
                    running: true,
                });
                self.bump();
            }
            Action::StopCountdown => {
                self.countdown = None;
                self.bump();
            }
            Action::Insert { slide_json } => {
                if let Ok(s) = serde_json::from_str::<Slide>(slide_json) {
                    let at = if self.started { self.index + 1 } else { 0 };
                    self.cues.insert(
                        at,
                        Cue {
                            slide: s,
                            item: "Inserted".into(),
                            item_index: usize::MAX,
                            song: None,
                            starts_item: false,
                        },
                    );
                    self.goto(at, &mut ev);
                }
            }
        }
        ev.push(Event::Changed);
        ev
    }

    fn set_layers(&mut self, f: impl FnOnce(&mut Layers)) {
        let mut l = self.layers.unwrap_or(Layers::ALL);
        f(&mut l);
        self.layers = Some(l);
        self.bump();
    }

    /// Advance time by `dt_ms`: countdown, auto-advance. Returns events (auto-advance fired).
    pub fn tick(&mut self, dt_ms: i64) -> Vec<Event> {
        let mut ev = Vec::new();
        let mut visible_change = false;
        if let Some(c) = &mut self.countdown {
            if c.running {
                let before = (c.remaining_ms + 999) / 1000;
                c.remaining_ms = (c.remaining_ms - dt_ms).max(0);
                if (c.remaining_ms + 999) / 1000 != before {
                    visible_change = true;
                }
            }
        }
        if let Some((target, ms)) = self.pending {
            let left = ms - dt_ms;
            if left <= 0 {
                self.goto(target, &mut ev);
                ev.push(Event::Changed);
            } else {
                if (left + 999) / 1000 != (ms + 999) / 1000 {
                    visible_change = true;
                }
                self.pending = Some((target, left));
            }
        }
        if self.current_motion().is_some() {
            // the background moves: every tick is a new picture
            self.motion_ms += dt_ms;
            visible_change = true;
        }
        if self.started {
            if let Some(c) = self.cues.get(self.index) {
                if !c.slide.builds.is_empty()
                    && self.build_ms < c.slide.build_end_ms(self.build_step)
                {
                    self.build_ms += dt_ms;
                    visible_change = true;
                }
            }
        }
        if visible_change {
            self.bump();
        }
        if let Some(ms) = &mut self.auto_ms {
            *ms -= dt_ms;
            if *ms <= 0 {
                self.auto_ms = None;
                if self.index + 1 < self.cues.len() {
                    self.goto(self.index + 1, &mut ev);
                    ev.push(Event::Changed);
                }
            }
        }
        ev
    }

    /// Live edit: replace a slide's content in place; screens update immediately.
    pub fn edit_slide(&mut self, index: usize, f: impl FnOnce(&mut Slide)) -> bool {
        match self.cues.get_mut(index) {
            Some(c) => {
                f(&mut c.slide);
                self.bump();
                true
            }
            None => false,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let cur = self.started.then(|| self.cues.get(self.index)).flatten();
        let next = self
            .started
            .then(|| self.cues.get(self.index + 1))
            .flatten()
            .or(if self.started {
                None
            } else {
                self.cues.first()
            });
        let sidx = self.stage_idx.filter(|_| self.started);
        let scue = sidx.and_then(|i| self.cues.get(i));
        let snext = match sidx {
            Some(i) => self.cues.get(i + 1),
            None => self.cues.first(),
        };
        let safter = sidx.and_then(|i| self.cues.get(i + 2));
        Snapshot {
            seq: self.seq,
            current: cur.map(|c| c.slide.clone()),
            next: next.map(|c| c.slide.clone()),
            notes: cur.map(|c| c.slide.notes.clone()).unwrap_or_default(),
            item: cur.map(|c| c.item.clone()).unwrap_or_default(),
            index: self.index,
            total: self.cues.len(),
            layers: self.layers.unwrap_or(Layers::ALL),
            black: self.black,
            message: self.message.clone(),
            countdown: self
                .countdown
                .as_ref()
                .map(|c| (c.label.clone(), c.remaining_ms)),
            stage_index: sidx,
            stage_current: scue.map(|c| c.slide.clone()),
            stage_next: snext.map(|c| c.slide.clone()),
            stage_after: safter.map(|c| c.slide.clone()),
            stage_notes: scue.map(|c| c.slide.notes.clone()).unwrap_or_default(),
            audience_in_ms: self.pending.map(|p| p.1),
            build_step: self.build_step,
            build_ms: self.build_ms,
            backdrop: self
                .current_motion()
                .and_then(|m| m.frame_at(self.motion_ms)),
            stage_label: scue
                .map(|c| {
                    if c.slide.group.is_empty() {
                        c.slide.label.clone()
                    } else {
                        c.slide.group.clone()
                    }
                })
                .unwrap_or_default(),
        }
    }
}

/// "12:05" for 725 seconds; hours are folded into minutes up to 99.
pub fn format_clock(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// What can press a button.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    /// A key name as the shell reports it: "ArrowRight", "PageDown", "b", " ".
    Key { name: String },
    /// MIDI note-on (channel 1-16).
    Midi { channel: u8, note: u8 },
    /// A Stream Deck key by index.
    StreamDeck { key: u8 },
    /// A command from the phone remote page.
    Remote { command: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TriggerMap {
    pub bindings: Vec<(Trigger, Action)>,
}

impl Default for TriggerMap {
    /// Keys a presentation clicker sends (Page Up and Page Down, sometimes arrows, B for black),
    /// plus the phone remote's commands.
    fn default() -> Self {
        let k = |n: &str| Trigger::Key { name: n.into() };
        let r = |n: &str| Trigger::Remote { command: n.into() };
        TriggerMap {
            bindings: vec![
                (k("ArrowRight"), Action::Next),
                (k("PageDown"), Action::Next),
                (k(" "), Action::Next),
                (k("Enter"), Action::Next),
                (k("ArrowLeft"), Action::Prev),
                (k("PageUp"), Action::Prev),
                (k("Backspace"), Action::Prev),
                (k("ArrowDown"), Action::NextItem),
                (k("ArrowUp"), Action::PrevItem),
                (k("b"), Action::Black { on: true }),
                (k("."), Action::Black { on: true }),
                (k("c"), Action::ClearAll),
                (k("t"), Action::ClearText),
                (k("Escape"), Action::Restore),
                (r("next"), Action::Next),
                (r("previous"), Action::Prev),
                (r("blank"), Action::Black { on: true }),
                (r("unblank"), Action::Black { on: false }),
                (r("prev"), Action::Prev),
                (r("next_item"), Action::NextItem),
                (r("prev_item"), Action::PrevItem),
                (r("black"), Action::Black { on: true }),
                (r("unblack"), Action::Black { on: false }),
                (r("clear"), Action::ClearAll),
                (r("restore"), Action::Restore),
            ],
        }
    }
}

impl TriggerMap {
    pub fn action_for(&self, t: &Trigger) -> Option<&Action> {
        self.bindings.iter().find(|(b, _)| b == t).map(|(_, a)| a)
    }
    pub fn bind(&mut self, t: Trigger, a: Action) {
        self.bindings.retain(|(b, _)| b != &t);
        self.bindings.push((t, a));
    }
}
