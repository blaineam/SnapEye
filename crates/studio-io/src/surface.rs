//! Joining Studio's parts into one surface, and offering it to control surfaces and the phone
//! remote.

use serde_json::Value;
use snapeye_remote::Controller;
use std::sync::{Arc, Mutex};
use studio_core::time::Micros;
use studio_core::ui::{dispatch, PressError, StateView, Surface};

/// Several surfaces (the switcher, the mixer, the auto-director) presented as one: states are
/// merged, and a press or option goes to the first part that knows its id.
#[derive(Default)]
pub struct CompositeSurface {
    parts: Vec<Box<dyn Surface + Send>>,
}

impl CompositeSurface {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with(mut self, part: impl Surface + Send + 'static) -> Self {
        self.parts.push(Box::new(part));
        self
    }
}

impl Surface for CompositeSurface {
    fn state(&self) -> StateView {
        let mut out = StateView::default();
        for (i, p) in self.parts.iter().enumerate() {
            let s = p.state();
            if i == 0 {
                out.title = s.title;
                out.status = s.status;
            }
            out.live |= s.live;
            out.controls.extend(s.controls);
            out.options.extend(s.options);
            out.items.extend(s.items);
            if out.preview.is_none() {
                out.preview = s.preview;
            }
        }
        out
    }

    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        for p in &mut self.parts {
            match p.press(now, id, arg) {
                Err(PressError::Unknown(_)) => continue,
                other => return other,
            }
        }
        Err(PressError::Unknown(id.into()))
    }

    fn set_option(&mut self, now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        for p in &mut self.parts {
            match p.set_option(now, id, value) {
                Err(PressError::Unknown(_)) => continue,
                other => return other,
            }
        }
        Err(PressError::Unknown(id.into()))
    }
}

type Clock = Arc<dyn Fn() -> Micros + Send + Sync>;

/// The one door every outside control comes through: the phone remote, MIDI, a Stream Deck, the
/// app's own windows. It owns the clock, so the engine never reads the time.
#[derive(Clone)]
pub struct SurfaceController {
    surface: Arc<Mutex<dyn Surface + Send>>,
    clock: Clock,
    slides: Option<crate::slides::SlidesHub>,
}

impl SurfaceController {
    pub fn new(
        surface: Arc<Mutex<dyn Surface + Send>>,
        clock: impl Fn() -> Micros + Send + Sync + 'static,
    ) -> Self {
        Self {
            surface,
            clock: Arc::new(clock),
            slides: None,
        }
    }

    /// Route `slides` requests and slide triggers to the presentation engine.
    pub fn with_slides(mut self, hub: crate::slides::SlidesHub) -> Self {
        self.slides = Some(hub);
        self
    }

    /// A control input for the presentation engine (MIDI, Stream Deck, remote). With no
    /// presentation engine attached it is quietly ignored.
    pub fn slide_trigger(&self, t: crate::slides::SlideTrigger) -> Result<(), String> {
        match &self.slides {
            Some(h) => h.lock().unwrap().trigger(t),
            None => Ok(()),
        }
    }

    pub fn state(&self) -> StateView {
        self.surface.lock().unwrap().state()
    }

    /// One request in the protocol of `design/STUDIO-PROTOCOL.md`.
    pub fn request(&self, request: &Value) -> Value {
        // Presentation requests: {"op":"slides","action":{..}} and {"op":"slides_remote","command":".."}.
        match request.get("op").and_then(Value::as_str) {
            Some("slides") => {
                let Some(h) = &self.slides else {
                    return serde_json::json!({"ok": false, "error": "no presentation is open"});
                };
                let Some(action) = request.get("action") else {
                    return serde_json::json!({"ok": false, "error": "slides needs an action"});
                };
                return match h.lock().unwrap().action(action) {
                    Ok(r) => serde_json::json!({"ok": true, "result": r, "state": self.state()}),
                    Err(e) => serde_json::json!({"ok": false, "error": e}),
                };
            }
            Some("slides_remote") => {
                let cmd = request.get("command").and_then(Value::as_str).unwrap_or("");
                if cmd.is_empty() {
                    return serde_json::json!({"ok": false, "error": "slides_remote needs a command"});
                }
                return match self.slide_trigger(crate::slides::SlideTrigger::Remote {
                    command: cmd.to_owned(),
                }) {
                    Ok(()) => serde_json::json!({"ok": true, "state": self.state()}),
                    Err(e) => serde_json::json!({"ok": false, "error": e}),
                };
            }
            _ => {}
        }
        let now = (self.clock)();
        dispatch(&mut *self.surface.lock().unwrap(), now, request)
    }

    pub fn press(&self, id: &str, arg: Option<Value>) -> Result<(), String> {
        let now = (self.clock)();
        self.surface
            .lock()
            .unwrap()
            .press(now, id, arg.as_ref())
            .map_err(|e| e.to_string())
    }

    pub fn set_option(&self, id: &str, value: &Value) -> Result<(), String> {
        let now = (self.clock)();
        self.surface
            .lock()
            .unwrap()
            .set_option(now, id, value)
            .map_err(|e| e.to_string())
    }
}

impl Controller for SurfaceController {
    fn state(&self) -> Value {
        serde_json::to_value(SurfaceController::state(self)).unwrap_or(Value::Null)
    }
    fn press(&self, id: &str) -> Result<(), String> {
        // `/api/press` is a phone's door too: the same list decides.
        let request = serde_json::json!({"op": "press", "id": id});
        if let Some(why) = studio_core::remote_policy::refusal(&request) {
            return Err(why.into());
        }
        SurfaceController::press(self, id, None)
    }
    fn studio(&self, request: &Value) -> Value {
        self.request(request)
    }
}
