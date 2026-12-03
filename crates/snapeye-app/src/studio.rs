//! Studio mode in the tray app: the window, and the engine behind it.
//!
//! Studio is a mode of SnapEye, not a second program. Nothing here runs until Studio is opened
//! (tray "Open Studio", the Start menu, or `SnapEye.exe --studio`): the engine is created by the
//! first request from the Studio window and dropped again when the window closes, so quick mode
//! pays nothing for it. The page (`ui/studio/`) speaks `design/STUDIO-PROTOCOL.md`.

use std::sync::Mutex;
use std::time::Instant;

use serde_json::Value;
use studio_audio::mixer::{Bus, Channel, Mixer};
use studio_auto::{AutoStudio, DirectorConfig, Grammar};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Micros;
use studio_core::ui::{dispatch, PressError, StateView, Surface};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

/// The switcher (with the auto-director) and the mixer presented as one surface: states are merged
/// and a press goes to the first part that knows the id. (`studio-io` has the same join for the
/// control surfaces; it is not linked here because it brings in the network stack, which Studio's
/// window does not need yet.)
#[derive(Default)]
pub struct CompositeSurface {
    parts: Vec<Box<dyn Surface + Send>>,
}

impl CompositeSurface {
    fn with(mut self, part: impl Surface + Send + 'static) -> Self {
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
                out.preview = s.preview;
            }
            out.live |= s.live;
            out.controls.extend(s.controls);
            out.options.extend(s.options);
            out.items.extend(s.items);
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

/// The engine and its clock (the show clock starts when the engine does).
#[derive(Default)]
pub struct StudioState(Mutex<Option<(CompositeSurface, Instant)>>);

impl StudioState {
    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }
}

/// A first project so Studio is usable the moment it opens: three scenes over test-colour
/// sources. The setup page replaces them with the real cameras.
pub fn starter_project() -> Project {
    let mut p = Project::new("My show");
    let colour = |id: &str, name: &str, rgba: [u8; 4]| Source {
        id: id.into(),
        name: name.into(),
        kind: SourceKind::Color { rgba },
    };
    p.sources = vec![
        colour("cam1", "Camera 1", [59, 111, 214, 255]),
        colour("cam2", "Camera 2", [43, 154, 138, 255]),
        colour("standby", "Standby card", [74, 85, 104, 255]),
    ];
    let scene = |id: &str, name: &str, src: &str| Scene {
        id: id.into(),
        name: name.into(),
        layers: vec![Layer::full(src)],
    };
    p.scenes = vec![
        scene("wide", "Wide", "cam2"),
        scene("pulpit", "Pulpit", "cam1"),
        scene("standby", "Please stand by", "standby"),
    ];
    p
}

fn new_engine() -> CompositeSurface {
    let mut studio = Studio::new(starter_project());
    let _ = studio.set_preview("wide");
    let _ = studio.cut(0, studio_core::edit::Origin::Manual);
    let _ = studio.set_preview("pulpit");
    let cameras = vec![studio_auto::Camera {
        scene: "pulpit".into(),
        mic: "cam1".into(),
    }];
    let auto = AutoStudio::new(
        studio,
        DirectorConfig::new(cameras, "wide"),
        Grammar::default(),
        studio_core::time::secs(6),
    );
    // The mixer starts with the microphones a church usually has; the setup page renames them.
    let mixer = Mixer::new(
        48_000,
        vec![
            Channel::new("mic1", "Pulpit mic", "master"),
            Channel::new("mic2", "Room mic", "master"),
        ],
        vec![Bus::new("master", "Master")],
    );
    CompositeSurface::default().with(auto).with(mixer)
}

/// Run one request of the wire format against the engine, starting it if this is the first.
pub fn handle(state: &StudioState, request: &Value) -> Value {
    let mut guard = state.0.lock().unwrap();
    let (engine, start) = guard.get_or_insert_with(|| (new_engine(), Instant::now()));
    let now = start.elapsed().as_micros() as u64;
    dispatch(engine, now, request)
}

impl StudioState {
    /// For the phone remote: answer only if Studio is already open.
    pub fn handle_if_running(&self, request: &Value) -> Value {
        if self.0.lock().unwrap().is_none() {
            return serde_json::json!({"ok": false, "error": "Studio isn't open on the computer. Open it from the SnapEye tray menu."});
        }
        handle(self, request)
    }
}

/// Dispatch from the Studio window.
#[tauri::command]
pub fn studio_dispatch(state: tauri::State<'_, StudioState>, request: Value) -> Value {
    handle(&state, &request)
}

/// Whether Studio opens at sign-in; `None` where that is not supported.
#[tauri::command]
pub fn studio_login_get() -> Option<bool> {
    #[cfg(windows)]
    return Some(crate::install::studio_login_enabled());
    #[cfg(not(windows))]
    None
}

/// Turn "open Studio when I sign in" on or off.
#[tauri::command]
pub fn studio_login_set(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        crate::install::set_studio_login(&exe, on)
    }
    #[cfg(not(windows))]
    {
        let _ = on;
        Err("Starting Studio at sign-in is not available on this system yet".into())
    }
}

/// Open the Studio window (or bring it forward). The engine starts with its first request.
pub fn open_studio(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("studio") {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let built =
        WebviewWindowBuilder::new(app, "studio", WebviewUrl::App("studio/index.html".into()))
            .title("SnapEye Studio")
            .inner_size(1360.0, 860.0)
            .min_inner_size(900.0, 600.0)
            .build();
    match built {
        Ok(w) => {
            let app = app.clone();
            w.on_window_event(move |e| {
                if matches!(e, tauri::WindowEvent::Destroyed) {
                    // Leaving Studio returns the app to the tray: stop the engine.
                    *app.state::<StudioState>().0.lock().unwrap() = None;
                }
            });
        }
        Err(e) => crate::app::log_line(&format!("studio window failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_engine_starts_on_the_first_request_and_answers_the_protocol() {
        let s = StudioState::default();
        assert!(!s.running(), "idle until Studio is opened");
        let r = handle(&s, &json!({"op": "state"}));
        assert!(s.running());
        assert_eq!(r["ok"], true);
        assert_eq!(r["state"]["preview"]["program"], "wide");
        let r = handle(&s, &json!({"op": "press", "id": "take"}));
        assert_eq!(r["state"]["preview"]["program"], "pulpit");
        let r = handle(&s, &json!({"op": "press", "id": "auto"}));
        assert_eq!(r["state"]["preview"]["auto"]["on"], true);
        assert_eq!(
            handle(&s, &json!({"op": "press", "id": "nope"}))["ok"],
            false
        );
    }
}
