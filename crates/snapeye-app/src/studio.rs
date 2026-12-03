//! Studio mode in the tray app: the window and the settings the engine needs from this app.
//!
//! The engine itself is the `studio-host` crate (shared with the other desktop apps). Nothing runs
//! until Studio is opened (tray "Open Studio", the Start menu, or `SnapEye.exe --studio`): the engine
//! is created by the first request from the Studio window and dropped again when the window closes,
//! so quick mode pays nothing for it. The page (`ui/studio/`) speaks `design/STUDIO-PROTOCOL.md`.

use std::sync::Arc;

use serde_json::Value;
use studio_host::{handle, HostConfig, StudioState};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

#[cfg(windows)]
pub(crate) use studio_host::CamHandle;

/// What this app tells the engine: where the key map lives, where recordings go, where to log.
pub fn host_config() -> HostConfig {
    HostConfig {
        keys_file: snapeye_output::settings_path()
            .ok()
            .map(|p| p.with_file_name("studio-keys.json")),
        recordings: Arc::new(|| {
            let settings = snapeye_output::load_settings();
            snapeye_output::new_file_path(&settings, "studio")
                .map(|base| base.with_extension(""))
                .map_err(|e| e.to_string())
        }),
        log: Arc::new(crate::app::log_line),
        on_tick: None,
        on_audio: None,
        // Same default the host uses: any local interface, a port the OS picks.
        phone_bind: HostConfig::default().phone_bind,
    }
}

/// The engine state the app manages.
pub fn new_state() -> StudioState {
    StudioState::new(host_config())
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
                    app.state::<StudioState>().stop();
                }
            });
        }
        Err(e) => crate::app::log_line(&format!("studio window failed: {e}")),
    }
}

/// A line from the Studio page for the app's log (its own errors, when it can't start).
#[tauri::command]
pub fn studio_log(line: String) {
    crate::app::log_line(&line.chars().take(400).collect::<String>());
}
