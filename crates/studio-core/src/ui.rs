//! The state/press shape every SnapEye client speaks (see `design/ARCHITECTURE.md`, Clients, and
//! `docs/app/engine.js`): read a state, press a control by id, set an option. A surface here is
//! driven the same way by the browser page, a native app, or the phone remote.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::time::Micros;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub disabled: bool,
}

impl Control {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Control {
            id: id.into(),
            label: label.into(),
            ..Default::default()
        }
    }
    pub fn active(mut self, on: bool) -> Self {
        self.active = on;
        self
    }
    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }
    pub fn disabled(mut self, off: bool) -> Self {
        self.disabled = off;
        self
    }
}

/// A setting the page can show: `toggle`, `select`, `range` or `note`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionView {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub value: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl OptionView {
    pub fn toggle(id: &str, label: &str, on: bool) -> Self {
        OptionView {
            id: id.into(),
            label: label.into(),
            kind: "toggle".into(),
            value: json!(on),
            choices: vec![],
            min: None,
            max: None,
            hint: None,
        }
    }
    pub fn select(id: &str, label: &str, value: &str, choices: &[(&str, &str)]) -> Self {
        OptionView {
            id: id.into(),
            label: label.into(),
            kind: "select".into(),
            value: json!(value),
            choices: choices
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            min: None,
            max: None,
            hint: None,
        }
    }
    pub fn range(id: &str, label: &str, value: f64, min: f64, max: f64) -> Self {
        OptionView {
            id: id.into(),
            label: label.into(),
            kind: "range".into(),
            value: json!(value),
            choices: vec![],
            min: Some(min),
            max: Some(max),
            hint: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StateView {
    pub title: String,
    pub status: String,
    pub live: bool,
    pub controls: Vec<Control>,
    pub options: Vec<OptionView>,
    pub items: Vec<Value>,
    pub preview: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PressError {
    #[error("no control called '{0}'")]
    Unknown(String),
    #[error("{0}")]
    Refused(String),
    /// Refused, with a stable `code` the interfaces map to their own words (the message is
    /// English, for logs and for clients that do not know the code).
    #[error("{message}")]
    Coded { code: String, message: String },
}

impl PressError {
    /// The stable code of a refusal that has one.
    pub fn code(&self) -> Option<&str> {
        match self {
            PressError::Coded { code, .. } => Some(code),
            _ => None,
        }
    }
}

/// Something a client can show and drive. `now` is the show clock in microseconds, supplied by
/// the caller so the engine stays deterministic and testable.
pub trait Surface {
    fn state(&self) -> StateView;
    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError>;
    fn set_option(&mut self, now: Micros, id: &str, value: &Value) -> Result<(), PressError>;
}

/// Handle one request in the wire format of `design/STUDIO-PROTOCOL.md` and return the reply.
///
/// Requests: `{"op":"state"}`, `{"op":"press","id":"take","arg":null}`,
/// `{"op":"set_option","id":"duration_ms","value":500}`.
/// Replies: `{"ok":true,"state":{...}}` or `{"ok":false,"error":"..."}`.
pub fn dispatch(surface: &mut dyn Surface, now: Micros, request: &Value) -> Value {
    let id = request.get("id").and_then(Value::as_str).unwrap_or("");
    let result = match request.get("op").and_then(Value::as_str) {
        Some("state") | Some("catalog") => Ok(()),
        Some("press") => surface.press(now, id, request.get("arg").filter(|a| !a.is_null())),
        Some("set_option") => match request.get("value") {
            Some(v) => surface.set_option(now, id, v),
            None => Err(PressError::Refused("set_option needs a value".into())),
        },
        Some(other) => Err(PressError::Refused(format!("unknown op '{other}'"))),
        None => Err(PressError::Refused("missing op".into())),
    };
    match result {
        Ok(()) if request["op"] == "catalog" => {
            let full = serde_json::to_value(surface.state()).unwrap_or(Value::Null);
            crate::catalog::reply(full, request["name"].as_str().unwrap_or(""))
        }
        // `slim: true` leaves out what rarely changes (see `catalog`); without it the state is whole.
        Ok(()) if request["slim"] == true => {
            let mut state = serde_json::to_value(surface.state()).unwrap_or(Value::Null);
            crate::catalog::split(&mut state);
            json!({"ok": true, "state": state})
        }
        Ok(()) => json!({"ok": true, "state": surface.state()}),
        Err(e) => {
            let mut r = json!({"ok": false, "error": e.to_string()});
            if let Some(c) = e.code() {
                r["code"] = json!(c);
            }
            r
        }
    }
}

/// A surface that is a part of something else: the app owns one engine (a mixer, the video engine
/// with its studio) behind a lock, and the control door needs to reach the part that is a surface.
/// Clone the `Arc` for each project; the lock is held only for the call.
pub struct Projected<T, S> {
    inner: std::sync::Arc<std::sync::Mutex<T>>,
    get: fn(&T) -> &S,
    get_mut: fn(&mut T) -> &mut S,
}

impl<T, S> Projected<T, S> {
    pub fn new(
        inner: std::sync::Arc<std::sync::Mutex<T>>,
        get: fn(&T) -> &S,
        get_mut: fn(&mut T) -> &mut S,
    ) -> Self {
        Projected {
            inner,
            get,
            get_mut,
        }
    }
}

impl<T, S: Surface> Surface for Projected<T, S> {
    fn state(&self) -> StateView {
        match self.inner.lock() {
            Ok(g) => (self.get)(&g).state(),
            Err(_) => StateView {
                status: "The engine stopped".into(),
                ..Default::default()
            },
        }
    }
    fn press(&mut self, now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| PressError::Refused("The engine stopped".into()))?;
        (self.get_mut)(&mut g).press(now, id, arg)
    }
    fn set_option(&mut self, now: Micros, id: &str, value: &Value) -> Result<(), PressError> {
        let mut g = self
            .inner
            .lock()
            .map_err(|_| PressError::Refused("The engine stopped".into()))?;
        (self.get_mut)(&mut g).set_option(now, id, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(u32);
    impl Surface for Fake {
        fn state(&self) -> StateView {
            StateView {
                title: "Fake".into(),
                status: format!("{}", self.0),
                controls: vec![Control::new("inc", "Add").primary()],
                ..Default::default()
            }
        }
        fn press(&mut self, _: Micros, id: &str, _: Option<&Value>) -> Result<(), PressError> {
            if id == "inc" {
                self.0 += 1;
                Ok(())
            } else {
                Err(PressError::Unknown(id.into()))
            }
        }
        fn set_option(&mut self, _: Micros, _: &str, v: &Value) -> Result<(), PressError> {
            self.0 = v
                .as_u64()
                .ok_or(PressError::Refused("number please".into()))? as u32;
            Ok(())
        }
    }

    #[test]
    fn dispatch_speaks_the_wire_format() {
        let mut f = Fake(0);
        let r = dispatch(&mut f, 0, &json!({"op": "press", "id": "inc"}));
        assert_eq!(r["ok"], true);
        assert_eq!(r["state"]["status"], "1");
        assert_eq!(r["state"]["controls"][0]["primary"], true);
        let r = dispatch(&mut f, 0, &json!({"op": "press", "id": "zzz"}));
        assert_eq!(r, json!({"ok": false, "error": "no control called 'zzz'"}));
        assert_eq!(
            dispatch(
                &mut f,
                0,
                &json!({"op": "set_option", "id": "x", "value": 7})
            )["state"]["status"],
            "7"
        );
        assert_eq!(
            dispatch(&mut f, 0, &json!({"op": "set_option", "id": "x"}))["ok"],
            false
        );
        assert_eq!(dispatch(&mut f, 0, &json!({"op": "fly"}))["ok"], false);
        assert_eq!(dispatch(&mut f, 0, &json!({}))["ok"], false);
        assert_eq!(
            dispatch(&mut f, 0, &json!({"op": "state"}))["state"]["title"],
            "Fake"
        );
    }

    #[test]
    fn a_projected_surface_reaches_into_a_shared_engine() {
        struct Engine {
            part: Fake,
            other: u32,
        }
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Engine {
            part: Fake(0),
            other: 9,
        }));
        let mut p = Projected::new(
            shared.clone(),
            |e: &Engine| &e.part,
            |e: &mut Engine| &mut e.part,
        );
        assert_eq!(
            dispatch(&mut p, 0, &json!({"op": "press", "id": "inc"}))["state"]["status"],
            "1"
        );
        assert_eq!(
            shared.lock().unwrap().part.0,
            1,
            "the engine itself changed"
        );
        assert_eq!(shared.lock().unwrap().other, 9);
        let poisoner = shared.clone();
        let _ = std::thread::spawn(move || {
            let _g = poisoner.lock().unwrap();
            panic!("plugin crashed");
        })
        .join();
        assert_eq!(
            dispatch(&mut p, 0, &json!({"op": "press", "id": "inc"}))["ok"],
            false
        );
        assert_eq!(p.state().status, "The engine stopped");
    }

    #[test]
    fn options_serialise_the_way_the_page_reads_them() {
        let o = OptionView::select(
            "t",
            "Transition",
            "fade",
            &[("cut", "Cut"), ("fade", "Fade")],
        );
        let v = serde_json::to_value(&o).unwrap();
        assert_eq!(v["type"], "select");
        assert_eq!(v["choices"][1], json!(["fade", "Fade"]));
        assert!(v.get("min").is_none());
    }
}
