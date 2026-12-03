//! The presentation engine that the control surfaces talk to: a [`Show`], its [`OutputHub`], the
//! trigger map and the usage log, behind `studio_io::slides::SlidesSink` so MIDI notes, Stream Deck
//! keys, the phone remote and `POST /api/studio` all drive it the same way.

use serde_json::Value;
use studio_io::slides::{SlideTrigger, SlidesSink};
use studio_slides::output::OutputHub;
use studio_slides::project::Library;
use studio_slides::show::{Action, Event, Show, Trigger, TriggerMap};

pub struct SlidesEngine {
    pub show: Show,
    pub hub: OutputHub,
    pub triggers: TriggerMap,
    pub library: Library,
    /// Seconds since the epoch and milliseconds since midnight, supplied by the app each call.
    pub now_s: u64,
    pub clock_ms: i64,
}

impl SlidesEngine {
    pub fn new(show: Show, hub: OutputHub) -> Self {
        SlidesEngine {
            show,
            hub,
            triggers: TriggerMap::default(),
            library: Library::default(),
            now_s: 0,
            clock_ms: 0,
        }
    }

    pub fn run(&mut self, a: &Action) {
        for e in self.show.apply(a) {
            if let Event::SongShown { song } = e {
                if let Some(s) = self.library.songs.iter().find(|s| s.id == song).cloned() {
                    self.library.log_usage(&s, self.now_s);
                }
            }
        }
        self.hub.publish(&self.show.snapshot(), self.clock_ms);
    }

    /// Advance timers and redraw what changed (the app calls this about every 100 ms).
    pub fn tick(&mut self, dt_ms: i64) {
        self.clock_ms += dt_ms;
        self.show.tick(dt_ms);
        self.hub.publish(&self.show.snapshot(), self.clock_ms);
    }
}

pub fn to_trigger(t: SlideTrigger) -> Trigger {
    match t {
        SlideTrigger::Midi { channel, note } => Trigger::Midi { channel, note },
        SlideTrigger::StreamDeck { key } => Trigger::StreamDeck {
            key: key.min(255) as u8,
        },
        SlideTrigger::Remote { command } => Trigger::Remote { command },
    }
}

impl SlidesSink for SlidesEngine {
    fn trigger(&mut self, t: SlideTrigger) -> Result<(), String> {
        if let Some(a) = self.triggers.action_for(&to_trigger(t)).cloned() {
            self.run(&a);
        }
        Ok(())
    }

    fn action(&mut self, action: &Value) -> Result<Value, String> {
        let a: Action = serde_json::from_value(action.clone())
            .map_err(|e| format!("not a slide action: {e}"))?;
        self.run(&a);
        Ok(Value::Null)
    }
}
