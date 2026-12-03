//! The bridge between Studio's control inputs and the presentation engine (`studio-slides`):
//! MIDI notes, Stream Deck keys and remote commands become [`SlideTrigger`]s, and the `slides`
//! command of `POST /api/studio` carries a JSON action. The engine implements [`SlidesSink`]
//! (and decides what a trigger means with its own trigger map); this crate does not depend on it.
//!
//! [`SlideTrigger`] serialises exactly as a derived `Serialize` of `studio_slides::show::Trigger`
//! would (`{"Midi":{"channel":1,"note":36}}`), so the two convert with serde if not directly.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlideTrigger {
    /// A note-on, channel 1 to 16 as on the hardware.
    Midi {
        channel: u8,
        note: u8,
    },
    StreamDeck {
        key: usize,
    },
    /// A named command from a remote (the phone page), such as `next`, `previous`, `blank`.
    Remote {
        command: String,
    },
}

pub trait SlidesSink: Send {
    /// A control input fired. `Ok` even when the trigger map has nothing bound to it.
    fn trigger(&mut self, t: SlideTrigger) -> Result<(), String>;
    /// Run a JSON `Action`; the reply is whatever the engine returns (often `null`).
    fn action(&mut self, action: &Value) -> Result<Value, String>;
}

pub type SlidesHub = Arc<Mutex<dyn SlidesSink>>;

/// Wrap an engine for sharing with the surface controller, MIDI router and Stream Deck.
pub fn hub(sink: impl SlidesSink + 'static) -> SlidesHub {
    Arc::new(Mutex::new(sink))
}

/// A sink that records what it was given (tests).
#[derive(Default)]
pub struct RecordingSink {
    pub triggers: Arc<Mutex<Vec<SlideTrigger>>>,
    pub actions: Arc<Mutex<Vec<Value>>>,
}

impl SlidesSink for RecordingSink {
    fn trigger(&mut self, t: SlideTrigger) -> Result<(), String> {
        self.triggers.lock().unwrap().push(t);
        Ok(())
    }
    fn action(&mut self, a: &Value) -> Result<Value, String> {
        if a.get("bogus").is_some() {
            return Err("that is not a slide action".into());
        }
        self.actions.lock().unwrap().push(a.clone());
        Ok(serde_json::json!({"ran": a}))
    }
}
