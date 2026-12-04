//! The autopilot and the show on the Studio protocol (`design/STUDIO-PROTOCOL.md`): a surface the
//! window and the phone remote drive with `press` and `set_option`, and read as one `follow` item.
//!
//! Presses: `follow_load` (arg: the slides, see [`crate::host::LoadSpec`]), `follow_arm` (arg true,
//! false or none to toggle), `follow_undo`, `follow_sensitivity` (arg 0..1, also an option),
//! `slides_action` (arg: a slides `Action`, e.g. `{"type":"next"}`), `slides_next`, `slides_prev`.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use studio_core::time::Micros;
use studio_core::ui::{Control, OptionView, PressError, StateView, Surface};
use studio_slides::show::Action;

use crate::host::{LoadSpec, PilotHost};

pub struct PilotSurface(pub Arc<Mutex<PilotHost>>);

fn refuse(m: impl Into<String>) -> PressError {
    PressError::Refused(m.into())
}

impl Surface for PilotSurface {
    fn state(&self) -> StateView {
        let Ok(h) = self.0.lock() else {
            return StateView::default();
        };
        let mut controls = vec![];
        let mut c = Control::new("follow_arm", "Autopilot");
        c.active = h.armed();
        c.disabled = !h.loaded();
        controls.push(c);
        controls.push(Control::new("follow_undo", "Undo"));
        StateView {
            title: "Autopilot".into(),
            status: h.error.clone(),
            controls,
            options: vec![OptionView {
                id: "follow_sensitivity".into(),
                label: "Autopilot sensitivity".into(),
                kind: "range".into(),
                value: json!(h.sensitivity()),
                choices: vec![],
                min: Some(0.0),
                max: Some(1.0),
                hint: Some("Higher moves sooner, lower waits for more certainty".into()),
            }],
            items: vec![item(&h)],
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        if !(id.starts_with("follow_") || id.starts_with("slides_")) {
            return Err(PressError::Unknown(id.into()));
        }
        let mut h = self.0.lock().map_err(|_| refuse("The engine stopped"))?;
        match id {
            "follow_load" => {
                let spec: LoadSpec = serde_json::from_value(
                    arg.cloned()
                        .ok_or_else(|| refuse("Say which slides to follow"))?,
                )
                .map_err(|e| refuse(e.to_string()))?;
                h.load(&spec).map_err(refuse)
            }
            "follow_arm" => {
                let on = arg.and_then(Value::as_bool).unwrap_or(!h.armed());
                if on {
                    h.arm().map_err(|e| {
                        h.error = e.clone();
                        refuse(e)
                    })
                } else {
                    h.disarm();
                    Ok(())
                }
            }
            "follow_external_speech" => {
                let on = arg
                    .and_then(|a| a.get("on"))
                    .and_then(Value::as_bool)
                    .or_else(|| arg.and_then(Value::as_bool))
                    .ok_or_else(|| refuse("Say {\"on\": true} or {\"on\": false}"))?;
                h.set_external_speech(on);
                Ok(())
            }
            "follow_words" => {
                let a = arg.ok_or_else(|| refuse("Give the words"))?;
                if !h.external_speech() {
                    return Err(refuse(
                        "Turn on external speech first (follow_external_speech)",
                    ));
                }
                let base = a.get("at_ms").and_then(Value::as_f64);
                let list = a
                    .get("words")
                    .and_then(Value::as_array)
                    .ok_or_else(|| refuse("Give a list of words"))?;
                let mut words = vec![];
                for w in list {
                    let text = w.get("text").and_then(Value::as_str).unwrap_or("").trim();
                    if text.is_empty() {
                        continue;
                    }
                    let ms = |k: &str| w.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                    // With `at_ms` the word times are relative to it; without, on the show clock.
                    let off = base.unwrap_or(0.0);
                    let us = |v: f64| ((off + v).max(0.0) * 1000.0) as u64;
                    let conf = w.get("confidence").and_then(Value::as_f64).unwrap_or(0.8) as f32;
                    let fin = w.get("final").and_then(Value::as_bool).unwrap_or(true);
                    words.push((
                        studio_follow::TimedWord::new(
                            text,
                            us(ms("start_ms")),
                            us(ms("end_ms")),
                            conf,
                        ),
                        fin,
                    ));
                }
                h.feed_words(&words);
                Ok(())
            }
            "follow_install" => h.start_install().map_err(refuse),
            "follow_undo" => {
                if h.undo() {
                    Ok(())
                } else {
                    Err(refuse("Nothing recent to undo"))
                }
            }
            "follow_sensitivity" => {
                let v = arg
                    .and_then(Value::as_f64)
                    .ok_or_else(|| refuse("Give a number from 0 to 1"))?;
                h.set_sensitivity(v as f32);
                Ok(())
            }
            "slides_next" => h.apply(&Action::Next).map(|_| ()).map_err(refuse),
            "slides_prev" => h.apply(&Action::Prev).map(|_| ()).map_err(refuse),
            "slides_action" => {
                let a: Action =
                    serde_json::from_value(arg.cloned().ok_or_else(|| refuse("Give the action"))?)
                        .map_err(|e| refuse(e.to_string()))?;
                h.apply(&a).map(|_| ()).map_err(refuse)
            }
            _ => Err(PressError::Unknown(id.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        if id != "follow_sensitivity" {
            return Err(PressError::Unknown(id.into()));
        }
        let v = value
            .as_f64()
            .ok_or_else(|| refuse("Give a number from 0 to 1"))?;
        self.0
            .lock()
            .map_err(|_| refuse("The engine stopped"))?
            .set_sensitivity(v as f32);
        Ok(())
    }
}

fn item(h: &PilotHost) -> Value {
    let Some(p) = h.pilot() else {
        return json!({"kind": "follow", "loaded": false, "hasModel": h.has_model(), "speech": h.speech(), "canInstall": h.can_install(), "install": h.installer.status(), "error": h.error});
    };
    let st = p.status();
    let snap = p.show.snapshot();
    let state = match st.state {
        studio_follow::controller::State::Disarmed => "off",
        studio_follow::controller::State::Armed => "armed",
        studio_follow::controller::State::Paused { .. } => "paused",
    };
    json!({
        "kind": "follow",
        "loaded": true,
        "hasModel": h.has_model(),
        "speech": h.speech(),
        "canInstall": h.can_install(),
        "install": h.installer.status(),
        "mode": match h.mode() { crate::Mode::Songs => "songs", crate::Mode::Speech => "speech" },
        "modeLabel": match h.mode() { crate::Mode::Songs => "Lyrics", crate::Mode::Speech => "Reference quotes and talking points" },
        "state": state,
        "listening": h.listening(),
        "shown": snap.index,
        "total": snap.total,
        "stage": snap.stage_index,
        "audienceInMs": snap.audience_in_ms,
        "believed": p.believed_cue(),
        "line": st.line,
        "confidence": st.confidence,
        "sensitivity": st.sensitivity,
        "undoUntilMs": st.undo_until_us.map(|u| u / 1000),
        "lastMove": st.last_advance.as_ref().map(|a| json!({"to": a.to, "why": a.why, "confidence": a.confidence})),
        "refusal": st.last_refusal,
        "heardWords": h.heard_words,
        "error": h.error,
    })
}
