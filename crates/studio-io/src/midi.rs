//! MIDI control: notes, controllers and program changes from a control surface (a keyboard with
//! pads, a Behringer or Korg fader box) mapped to Studio's presses and options.
//!
//! The mapping is plain JSON the user can edit; the input port is behind [`MidiSource`] so tests
//! use a fake port and the app uses the `midir` backend (feature `midi-hw`).

use crate::surface::SurfaceController;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiMsg {
    NoteOn { ch: u8, note: u8, vel: u8 },
    NoteOff { ch: u8, note: u8 },
    Cc { ch: u8, cc: u8, value: u8 },
    Program { ch: u8, program: u8 },
}

/// Parse one complete MIDI message (running status is not used by ports, which deliver whole
/// messages). Anything else, including system messages, is `None`.
pub fn parse(b: &[u8]) -> Option<MidiMsg> {
    let (&s, rest) = b.split_first()?;
    let ch = s & 0x0f;
    let d = |i: usize| rest.get(i).copied().filter(|v| *v < 0x80);
    Some(match s & 0xf0 {
        0x90 => match (d(0)?, d(1)?) {
            (note, 0) => MidiMsg::NoteOff { ch, note },
            (note, vel) => MidiMsg::NoteOn { ch, note, vel },
        },
        0x80 => MidiMsg::NoteOff { ch, note: d(0)? },
        0xB0 => MidiMsg::Cc {
            ch,
            cc: d(0)?,
            value: d(1)?,
        },
        0xC0 => MidiMsg::Program { ch, program: d(0)? },
        _ => return None,
    })
}

/// What sets an action off. `channel` counts from 1 as on the hardware; omitted means any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    Note {
        note: u8,
        #[serde(default)]
        channel: Option<u8>,
    },
    Cc {
        cc: u8,
        #[serde(default)]
        channel: Option<u8>,
    },
    Program {
        program: u8,
        #[serde(default)]
        channel: Option<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Press a control. From a controller, it fires when the value rises through the middle.
    Press {
        id: String,
        #[serde(default)]
        arg: Option<Value>,
    },
    /// Set an option from a controller (0 to 127 scaled to `min..=max`) or a note velocity.
    Option { id: String, min: f64, max: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub on: Trigger,
    pub then: Action,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MidiMap {
    pub bindings: Vec<Binding>,
}

impl MidiMap {
    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("The MIDI mapping is not valid: {e}"))
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

fn chan_ok(want: Option<u8>, ch: u8) -> bool {
    want.is_none_or(|w| w.saturating_sub(1) == ch)
}

fn scale(v: u8, min: f64, max: f64) -> f64 {
    min + (max - min) * f64::from(v) / 127.0
}

/// Applies incoming messages to the surface.
pub struct MidiRouter {
    map: MidiMap,
    ctl: SurfaceController,
    last_cc: [[u8; 128]; 16],
    slides: Option<crate::slides::SlidesHub>,
    /// What the last message did, for a "MIDI monitor" line (`None` when it matched nothing).
    pub last_result: Option<Result<(), String>>,
}

impl MidiRouter {
    pub fn new(map: MidiMap, ctl: SurfaceController) -> Self {
        Self {
            map,
            ctl,
            last_cc: [[0; 128]; 16],
            slides: None,
            last_result: None,
        }
    }

    /// Also hand every note-on to the presentation engine (its own trigger map decides what, if
    /// anything, a note means; channel is 1 to 16).
    pub fn with_slides(mut self, hub: crate::slides::SlidesHub) -> Self {
        self.slides = Some(hub);
        self
    }

    /// Handle raw bytes from a port. Returns how many bindings fired.
    pub fn on_bytes(&mut self, bytes: &[u8]) -> usize {
        match parse(bytes) {
            Some(m) => self.on_message(m),
            None => 0,
        }
    }

    pub fn on_message(&mut self, m: MidiMsg) -> usize {
        if let (Some(h), MidiMsg::NoteOn { ch, note, .. }) = (&self.slides, m) {
            let _ = h
                .lock()
                .unwrap()
                .trigger(crate::slides::SlideTrigger::Midi {
                    channel: ch + 1,
                    note,
                });
        }
        let mut fired = 0;
        let mut result = None;
        // Rising edge through the middle for press-from-controller, so a button that sends 127
        // then 0 presses once, and a fader sweep presses at most once.
        let rising = if let MidiMsg::Cc { ch, cc, value } = m {
            let prev = std::mem::replace(&mut self.last_cc[ch as usize][cc as usize], value);
            prev < 64 && value >= 64
        } else {
            false
        };
        for b in &self.map.bindings {
            let r = match (&b.on, m, &b.then) {
                (Trigger::Note { note, channel }, MidiMsg::NoteOn { ch, note: n, vel }, a)
                    if n == *note && chan_ok(*channel, ch) =>
                {
                    Some(self.run(a, vel))
                }
                (Trigger::Cc { cc, channel }, MidiMsg::Cc { ch, cc: c, value }, a)
                    if c == *cc && chan_ok(*channel, ch) =>
                {
                    match a {
                        Action::Press { .. } if !rising => None,
                        _ => Some(self.run(a, value)),
                    }
                }
                (Trigger::Program { program, channel }, MidiMsg::Program { ch, program: p }, a)
                    if p == *program && chan_ok(*channel, ch) =>
                {
                    Some(self.run(a, 127))
                }
                _ => None,
            };
            if let Some(r) = r {
                fired += 1;
                result = Some(r);
            }
        }
        self.last_result = result;
        fired
    }

    fn run(&self, a: &Action, value: u8) -> Result<(), String> {
        match a {
            Action::Press { id, arg } => self.ctl.press(id, arg.clone()),
            Action::Option { id, min, max } => self
                .ctl
                .set_option(id, &serde_json::json!(scale(value, *min, *max))),
        }
    }
}

/// Receives whole MIDI messages.
pub type MidiSink = Box<dyn FnMut(&[u8]) + Send>;

/// A source of MIDI messages: a hardware port, or a fake.
pub trait MidiSource: Send {
    /// Start delivering whole messages to `on_message` until dropped.
    fn connect(&mut self, on_message: MidiSink) -> Result<(), String>;
}

/// Connect a router to a source; returns the shared router so the UI can read `last_result`.
pub fn attach(
    source: &mut dyn MidiSource,
    router: MidiRouter,
) -> Result<Arc<Mutex<MidiRouter>>, String> {
    let shared = Arc::new(Mutex::new(router));
    let r = shared.clone();
    source.connect(Box::new(move |b| {
        r.lock().unwrap().on_bytes(b);
    }))?;
    Ok(shared)
}

/// A scripted port for tests.
#[derive(Default)]
pub struct FakeMidiPort {
    sink: Option<MidiSink>,
}

impl FakeMidiPort {
    pub fn send(&mut self, bytes: &[u8]) {
        if let Some(f) = self.sink.as_mut() {
            f(bytes);
        }
    }
}

impl MidiSource for FakeMidiPort {
    fn connect(&mut self, on_message: MidiSink) -> Result<(), String> {
        self.sink = Some(on_message);
        Ok(())
    }
}

#[cfg(feature = "midi-hw")]
pub mod hw {
    //! The real ports, through `midir` (WinMM on Windows, CoreMIDI on macOS, ALSA on Linux).
    use super::{MidiSink, MidiSource};

    pub fn input_names() -> Vec<String> {
        midir::MidiInput::new("SnapEye Studio")
            .map(|m| {
                m.ports()
                    .iter()
                    .filter_map(|p| m.port_name(p).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub struct MidirPort {
        name: String,
        conn: Option<midir::MidiInputConnection<()>>,
    }

    impl MidirPort {
        /// Open the first port whose name contains `name` (empty matches the first port).
        pub fn named(name: &str) -> Self {
            Self {
                name: name.to_owned(),
                conn: None,
            }
        }
    }

    impl MidiSource for MidirPort {
        fn connect(&mut self, mut on_message: MidiSink) -> Result<(), String> {
            let input = midir::MidiInput::new("SnapEye Studio").map_err(|e| e.to_string())?;
            let port = input
                .ports()
                .into_iter()
                .find(|p| input.port_name(p).is_ok_and(|n| n.contains(&self.name)))
                .ok_or_else(|| "No MIDI device found. Plug it in and try again.".to_owned())?;
            let conn = input
                .connect(
                    &port,
                    "SnapEye Studio in",
                    move |_, bytes, _| on_message(bytes),
                    (),
                )
                .map_err(|e| e.to_string())?;
            self.conn = Some(conn);
            Ok(())
        }
    }
}
