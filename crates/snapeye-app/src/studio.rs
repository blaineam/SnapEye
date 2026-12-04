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

/// Slides on the other monitors (Windows): every monitor is offered to the Outputs panel as a
/// screen; turning one on opens a borderless window that covers it, turning it off closes it. The
/// list follows monitors being plugged in and out.
#[cfg(windows)]
pub fn refresh_displays() {
    use std::sync::Mutex;
    static LISTED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let monitors = snapeye_platform::default_backend().monitors();
    let mut now = Vec::new();
    for m in monitors {
        // The OS's own name for the display keeps the id steady when others come and go.
        let id = format!("display:{}", m.name);
        let name = format!(
            "Monitor {} ({}x{}){}",
            m.index + 1,
            m.rect.width,
            m.rect.height,
            if m.primary { ", main" } else { "" }
        );
        let monitor = m.clone();
        studio_host::present::register_screen(
            &id,
            &name,
            "display",
            "slides",
            Box::new(move || {
                studio_slides_out::display::DisplayOutput::open(&monitor)
                    .map(|d| Box::new(d) as Box<dyn studio_slides::output::PresentationOutput>)
                    .map_err(|e| e.to_string())
            }),
        );
        now.push(id);
    }
    if let Ok(mut listed) = LISTED.lock() {
        for gone in listed.iter().filter(|old| !now.contains(old)) {
            studio_host::present::unregister_screen(gone);
        }
        *listed = now;
    }
}

/// Keep the list of monitors current while Studio is open.
#[cfg(windows)]
fn watch_displays() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| loop {
        refresh_displays();
        std::thread::sleep(std::time::Duration::from_secs(4));
    });
}

/// The web view's arguments for every window of this process. WebView2 starts one browser process
/// per set of arguments, so every window must pass the same ones. Tests set
/// `SNAPEYE_WEBVIEW_DEBUG_PORT` to open a debugging port the test script can talk to (the
/// environment variable WebView2 reads for this is overridden by the arguments wry passes itself,
/// so it has to be given here); normally nothing changes.
pub(crate) fn debug_args<'a, R: tauri::Runtime, M: tauri::Manager<R>>(
    b: tauri::WebviewWindowBuilder<'a, R, M>,
) -> tauri::WebviewWindowBuilder<'a, R, M> {
    #[cfg(windows)]
    if let Some(port) = std::env::var("SNAPEYE_WEBVIEW_DEBUG_PORT")
        .ok()
        .filter(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty())
    {
        // wry's own default arguments stay, then the port.
        return b.additional_browser_args(&format!(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --remote-debugging-port={port}"
        ));
    }
    b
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
    #[cfg(windows)]
    watch_displays();
    if let Some(w) = app.get_webview_window("studio") {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let built = crate::studio::debug_args(WebviewWindowBuilder::new(
        app,
        "studio",
        WebviewUrl::App("studio/index.html".into()),
    ))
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
