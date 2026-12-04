//! The joint between the autopilot and the slides: [`ShowPilot`] owns a [`Show`] and an
//! [`Autopilot`], feeds recognised words in, performs the slide changes it decides on
//! (`AdvanceTo`, so the stage view runs ahead by the configured lead), and treats every trigger
//! the operator makes (key, clicker, remote, rundown) as a manual override.
//!
//! What it follows comes only from the user's own deck: song lines from the slides' text, reference
//! citations and key points from slide text and notes, quoted passages from a reference text file the user added.

pub mod host;
pub mod installer;
pub mod surface;

use studio_follow::controller::{Advance, Autopilot, AutopilotConfig, Status};
use studio_follow::reference::find_references;
use studio_follow::song::{SongTracker, TrackerConfig};
use studio_follow::speech::{ReferenceText, SpeechConfig, SpeechFollower, SpeechSlide};
use studio_follow::teleprompter::Teleprompter;
use studio_follow::{Micros, Section, SectionKind, TimedWord};
use studio_slides::detect::{self, DetectedSection};
use studio_slides::show::{Action, Event, Show};
use studio_slides::{Deck, Slide};

/// What the autopilot follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Lyrics: lines on the song slides (other slides are skipped over).
    Songs,
    /// A talk: reference citations, quoted passages and key points on every slide.
    Speech,
}

enum Inner {
    Song(Box<Autopilot<SongTracker>>),
    Speech(Box<Autopilot<SpeechFollower>>),
}

pub struct ShowPilot {
    pub show: Show,
    synced: bool,
    inner: Inner,
    /// Follower index -> cue (slide) index.
    map: Vec<usize>,
    clock_us: Micros,
    prompter: Option<Teleprompter>,
    last_event_refusals: usize,
}

fn song_kind(k: detect::SectionKind) -> SectionKind {
    use detect::SectionKind as D;
    match k {
        D::Chorus => SectionKind::Chorus,
        D::Bridge => SectionKind::Bridge,
        D::PreChorus => SectionKind::PreChorus,
        D::Intro => SectionKind::Intro,
        D::Outro => SectionKind::Outro,
        D::Tag => SectionKind::Tag,
        _ => SectionKind::Verse,
    }
}

/// The user's reference text (`JOH 3:16 For God so loved...` or `John 3:16 For God...`, one verse a line).
pub fn reference_from_text(text: &str) -> ReferenceText {
    let fixed: Vec<String> = text
        .lines()
        .map(|l| {
            let l = l.trim();
            match l.split_once(char::is_whitespace) {
                Some((code, rest)) if code.len() <= 3 => {
                    match studio_slides::scripture::book_name(&code.to_uppercase()) {
                        Some(name) => format!("{name} {rest}"),
                        None => l.to_string(),
                    }
                }
                _ => l.to_string(),
            }
        })
        .collect();
    ReferenceText::from_lines(&fixed.join("\n"))
}

impl ShowPilot {
    /// `reference_text` is the user's own reference text, if they added one.
    pub fn new(
        show: Show,
        mode: Mode,
        reference_text: Option<&str>,
        cfg: AutopilotConfig,
    ) -> ShowPilot {
        let deck = Deck {
            id: "show".into(),
            slides: show.cues().iter().map(|c| c.slide.clone()).collect(),
            ..Deck::default()
        };
        let found = detect::detect(&deck);
        let (inner, map) = match mode {
            Mode::Songs => {
                let songs: Vec<&DetectedSection> =
                    found.iter().filter(|s| s.kind.is_song()).collect();
                let sections: Vec<Section> = songs
                    .iter()
                    .map(|s| Section {
                        id: s.slide_id.clone(),
                        kind: song_kind(s.kind),
                        lines: s.lines.clone(),
                        group: s.group,
                    })
                    .collect();
                let map = songs.iter().map(|s| s.slide_index).collect();
                (
                    Inner::Song(Box::new(Autopilot::new(
                        SongTracker::new(&sections, TrackerConfig::default()),
                        cfg,
                    ))),
                    map,
                )
            }
            Mode::Speech => {
                let slides: Vec<SpeechSlide> = detect::speech_slides(&deck, &found)
                    .into_iter()
                    .map(|s| {
                        let mut f = SpeechSlide::new(&s.id, &s.text, &s.notes);
                        f.reference = s
                            .reference
                            .as_deref()
                            .and_then(|r| find_references(r).into_iter().next())
                            .map(|f| f.reference);
                        f
                    })
                    .collect();
                let map = found.iter().map(|s| s.slide_index).collect();
                let reference_text = reference_text.map(reference_from_text).unwrap_or_default();
                (
                    Inner::Speech(Box::new(Autopilot::new(
                        SpeechFollower::new(&slides, reference_text, None, SpeechConfig::default()),
                        cfg,
                    ))),
                    map,
                )
            }
        };
        ShowPilot {
            show,
            inner,
            map,
            synced: false,
            clock_us: 0,
            prompter: None,
            last_event_refusals: 0,
        }
    }

    /// Scroll a script (the notes) along with the presenter.
    pub fn set_script(&mut self, script: &str) {
        self.prompter = Some(Teleprompter::new(script));
    }

    /// Where the teleprompter is (a sentence index, smoothed), if a script was set.
    pub fn prompter_scroll(&mut self) -> Option<f32> {
        let now = self.clock_us;
        self.prompter.as_mut().map(|p| p.scroll(now))
    }

    fn cue_of(&self, follower_idx: usize) -> Option<usize> {
        self.map.get(follower_idx).copied()
    }

    /// The follower slide nearest at or before a cue (cues the follower does not know about, such
    /// as an announcement between songs, count as the song before them).
    fn follower_of(&self, cue: usize) -> Option<usize> {
        let p = self.map.partition_point(|&c| c <= cue);
        p.checked_sub(1)
            .or(if self.map.is_empty() { None } else { Some(0) })
    }

    pub fn arm(&mut self) {
        let shown = self.show.index().and_then(|c| self.follower_of(c));
        match &mut self.inner {
            Inner::Song(a) => a.arm(shown),
            Inner::Speech(a) => a.arm(shown),
        }
    }

    pub fn disarm(&mut self) {
        match &mut self.inner {
            Inner::Song(a) => a.disarm(),
            Inner::Speech(a) => a.disarm(),
        }
    }

    /// Hold the autopilot for `ms` (or until [`Self::resume`]); it keeps listening but does not move.
    pub fn hold(&mut self, ms: Option<u32>) {
        let now = self.clock_us;
        match &mut self.inner {
            Inner::Song(a) => a.hold(now, ms),
            Inner::Speech(a) => a.hold(now, ms),
        }
    }

    /// End a pause or hold now.
    pub fn resume(&mut self) {
        match &mut self.inner {
            Inner::Song(a) => a.resume(),
            Inner::Speech(a) => a.resume(),
        }
    }

    pub fn set_sensitivity(&mut self, s: f32) {
        match &mut self.inner {
            Inner::Song(a) => a.set_sensitivity(s),
            Inner::Speech(a) => a.set_sensitivity(s),
        }
    }

    pub fn status(&self) -> Status {
        match &self.inner {
            Inner::Song(a) => a.status(self.clock_us),
            Inner::Speech(a) => a.status(self.clock_us),
        }
    }

    /// The cue the autopilot believes the people on stage are at (may be ahead of the screens).
    pub fn believed_cue(&self) -> Option<usize> {
        self.status().believed.and_then(|b| self.cue_of(b))
    }

    /// A trigger from the operator: the show does it, autopilot steps aside and resumes later.
    pub fn apply(&mut self, a: &Action) -> Vec<Event> {
        let before = (self.show.index(), self.status().state);
        let ev = self.show.apply(a);
        let manual_move = !matches!(
            a,
            Action::AdvanceTo { .. } | Action::SetLead { .. } | Action::Black { .. }
        );
        let after = self.show.index();
        if manual_move && after.is_some() && after != before.0 {
            if let Some(f) = after.and_then(|c| self.follower_of(c)) {
                let now = self.clock_us;
                match &mut self.inner {
                    Inner::Song(a) => a.manual(f, now),
                    Inner::Speech(a) => a.manual(f, now),
                }
            }
        }
        ev
    }

    fn perform(&mut self, moves: Vec<Advance>) -> Vec<Advance> {
        let mut done = vec![];
        for m in moves {
            if let Some(cue) = self.cue_of(m.to) {
                self.show.apply(&Action::AdvanceTo { index: cue });
                done.push(m);
            }
        }
        done
    }

    /// Recognised words (timestamps on the show clock). Returns the slide changes made.
    pub fn on_words(&mut self, words: &[TimedWord]) -> Vec<Advance> {
        let now = words
            .iter()
            .map(|w| w.end_us)
            .max()
            .unwrap_or(self.clock_us)
            .max(self.clock_us);
        self.clock_us = now;
        if let Some(p) = &mut self.prompter {
            for w in words {
                p.push(w);
            }
        }
        let moves = match &mut self.inner {
            Inner::Song(a) => a.on_words(words, now),
            Inner::Speech(a) => a.on_words(words, now),
        };
        self.perform(moves)
    }

    /// Move the pilot's clock to `now_us` (the show clock the words are stamped on): the first call
    /// only sets it, later calls tick the show and the autopilot forward by the difference.
    pub fn sync(&mut self, now_us: Micros) -> Vec<Advance> {
        if now_us <= self.clock_us && self.synced {
            return vec![];
        }
        if !self.synced {
            self.synced = true;
            self.clock_us = now_us;
            return vec![];
        }
        let dt = ((now_us - self.clock_us) / 1000) as i64;
        let moved = self.tick(dt);
        self.clock_us = self.clock_us.max(now_us);
        moved
    }

    /// Time passes: the show's lead timer and countdowns, and the autopilot's own waiting.
    pub fn tick(&mut self, dt_ms: i64) -> Vec<Advance> {
        self.clock_us += dt_ms.max(0) as u64 * 1000;
        self.show.tick(dt_ms);
        let now = self.clock_us;
        let moves = match &mut self.inner {
            Inner::Song(a) => a.tick(now),
            Inner::Speech(a) => a.tick(now),
        };
        self.perform(moves)
    }

    /// Take back the last automatic move if it is recent: the slide shows again at once.
    pub fn undo(&mut self) -> bool {
        let now = self.clock_us;
        let f = match &mut self.inner {
            Inner::Song(a) => a.undo(now),
            Inner::Speech(a) => a.undo(now),
        };
        match f.and_then(|f| self.cue_of(f)) {
            Some(cue) => {
                self.show.apply(&Action::Goto { index: cue });
                true
            }
            None => false,
        }
    }

    /// Refusals so far are reported through [`ShowPilot::status`]; this is the count of new ones.
    pub fn refusals_seen(&mut self) -> usize {
        let n = usize::from(self.status().last_refusal.is_some());
        let new = n.saturating_sub(self.last_event_refusals);
        self.last_event_refusals = n;
        new
    }
}

/// What the Studio window (or a remote) sends the autopilot, as JSON: `{"type":"arm"}`,
/// `{"type":"sensitivity","value":0.7}`, `{"type":"undo"}`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    Arm,
    Disarm,
    Sensitivity { value: f32 },
    Undo,
}

impl ShowPilot {
    /// Run a JSON command; returns the status afterwards as JSON, or an error message.
    pub fn command(&mut self, json: &str) -> Result<String, String> {
        match serde_json::from_str::<Command>(json).map_err(|e| e.to_string())? {
            Command::Arm => self.arm(),
            Command::Disarm => self.disarm(),
            Command::Sensitivity { value } => self.set_sensitivity(value),
            Command::Undo => {
                self.undo();
            }
        }
        self.status_json()
    }

    /// The autopilot status for the operator and stage views.
    pub fn status_json(&self) -> Result<String, String> {
        serde_json::to_string(&self.status()).map_err(|e| e.to_string())
    }
}

/// Convenience: a slide with text lines, for tests and tools.
pub fn text_slide(id: &str, group: &str, lines: &[&str]) -> Slide {
    text_slide_notes(id, group, lines, "")
}

/// A slide with text lines and presenter notes.
pub fn text_slide_notes(id: &str, group: &str, lines: &[&str], notes: &str) -> Slide {
    use studio_slides::{Element, Paragraph, Rect, Run, TextBox};
    let mut s = Slide::new(id);
    s.group = group.into();
    s.notes = notes.into();
    let paras = lines
        .iter()
        .map(|l| Paragraph {
            runs: vec![Run::new(*l)],
            ..Default::default()
        })
        .collect();
    s.elements.push(Element::Text(TextBox::new(
        Rect::new(0.05, 0.1, 0.9, 0.8),
        paras,
    )));
    s
}
