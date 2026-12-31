//! Studio mode in the tray app: the window and the settings the engine needs from this app.
//!
//! The engine itself is the `studio-host` crate (shared with the other desktop apps). Nothing runs
//! until Studio is opened (tray "Open Studio", the Start menu, or `SnapEye.exe --studio`): the engine
//! is created by the first request from the Studio window and dropped again when the window closes,
//! so quick mode pays nothing for it. The page (`ui/studio/`) speaks `design/STUDIO-PROTOCOL.md`.

use crate::i18n::{t, tf};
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
        on_monitor: None,
        // the app captures the inputs its channels are bound to
        capture_inputs: true,
        monitor_playback: true,
        // Same default the host uses: any local interface, a port the OS picks.
        phone_bind: HostConfig::default().phone_bind,
        // A person's Studio starts blank. The scripted checks drive the engine's colour test rig
        // by its ids (`SNAPEYE_NO_DEMO`, see scripts/ci/windows-app.ps1).
        starter_rig: std::env::var_os("SNAPEYE_NO_DEMO").is_some(),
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
        let (index, width, height) = (
            (m.index + 1).to_string(),
            m.rect.width.to_string(),
            m.rect.height.to_string(),
        );
        let name = if m.primary {
            tf("Monitor {1} ({2}x{3}), main", &[&index, &width, &height])
        } else {
            tf("Monitor {1} ({2}x{3})", &[&index, &width, &height])
        };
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
        // wry's own default arguments stay, then the port, then the language asked for.
        let lang = std::env::var("SNAPEYE_LANG")
            .ok()
            .filter(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphabetic() || c == '-'))
            .map(|l| format!(" --lang={l}"))
            .unwrap_or_default();
        return b.additional_browser_args(&format!(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --remote-debugging-port={port}{lang}"
        ));
    }
    b
}

/// Dispatch from the Studio window.
#[tauri::command]
pub fn studio_dispatch(state: tauri::State<'_, StudioState>, request: Value) -> Value {
    handle(&state, &request)
}

/// As [`studio_dispatch`], on a thread of its own: for adding a video, which reads the file first (seconds for a large one)
/// and would hold every window of the app still meanwhile.
#[tauri::command(async)]
pub fn studio_import(state: tauri::State<'_, StudioState>, request: Value) -> Value {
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
        Err(t(
            "Starting Studio at sign-in is not available on this system yet",
        ))
    }
}

/// The few places the Support page may send a person: the developer's own pages and this project's repository.
const OPEN_ALLOWED: [&str; 3] = [
    "https://wemiller.com/",
    "https://github.com/blaineam/SnapEye",
    "https://github.com/sponsors/blaineam",
];

/// Whether a link may be opened from the page: https, one of the places above, and nothing a shell could misread.
pub(crate) fn url_allowed(url: &str) -> bool {
    OPEN_ALLOWED.iter().any(|p| {
        url.starts_with(p)
            && (url.len() == p.len()
                || p.ends_with('/')
                || matches!(url.as_bytes()[p.len()], b'/' | b'?' | b'#'))
    }) && url.bytes().all(|b| {
        b.is_ascii_graphic() && !matches!(b, b'"' | b'^' | b'<' | b'>' | b'|' | b'`' | b'\\' | b'%')
    })
}

/// Open a link in the system browser. Only the places in `OPEN_ALLOWED`.
#[tauri::command]
pub fn studio_open_url(url: String) -> Result<(), String> {
    if !url_allowed(&url) {
        return Err(t("That link is not one this app opens"));
    }
    open_browser(&url)
}

/// Hand an address to the system browser. The caller has decided the address is one to open.
pub(crate) fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("rundll32.exe");
        c.args(["url.dll,FileProtocolHandler", url])
            .creation_flags(0x0800_0000);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| tf("Could not open the browser: {1}", &[&e.to_string()]))
}

/// What this build may show on the Support page. `funding`: false in the Microsoft Store package,
/// whose policy does not allow a link to outside funding.
#[derive(serde::Serialize)]
pub struct SupportInfo {
    pub funding: bool,
}

#[tauri::command]
pub fn studio_support_info() -> SupportInfo {
    SupportInfo {
        funding: !store_package(),
    }
}

/// Running from an installed Microsoft Store (MSIX) package: its files live under `WindowsApps`.
fn store_package() -> bool {
    cfg!(windows)
        && std::env::current_exe()
            .map(|p| {
                p.to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("\\windowsapps\\")
            })
            .unwrap_or(false)
}

/// The sample studio (design/demo-studio), carried in the program and written beside the settings
/// the first time it is needed.
macro_rules! pack {
    ($($f:literal),+ $(,)?) => {
        &[$(($f, include_bytes!(concat!("../../../design/demo-studio/", $f)) as &[u8])),+]
    };
}
const DEMO_FILES: &[(&str, &[u8])] = pack![
    "demo-studio.json",
    "cameras/wide.jpg",
    "cameras/host.jpg",
    "cameras/guest.jpg",
    "cameras/desk.jpg",
    "graphics/lower-third.png",
    "graphics/name-strap.png",
    "graphics/logo-bug.png",
    "graphics/title-card.jpg",
    "graphics/slide.jpg",
    "media/clip.mp4",
];

fn data_dir() -> Result<std::path::PathBuf, String> {
    let settings = snapeye_output::settings_path().map_err(|e| e.to_string())?;
    Ok(settings.parent().ok_or("no settings folder")?.to_path_buf())
}

fn demo_dir() -> Result<std::path::PathBuf, String> {
    let dir = data_dir()?.join("demo-studio");
    for (name, bytes) in DEMO_FILES {
        let path = dir.join(name);
        if std::fs::read(&path).ok().as_deref() != Some(*bytes) {
            std::fs::create_dir_all(path.parent().ok_or("no folder")?)
                .map_err(|e| e.to_string())?;
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(dir)
}

/// The sample studio is in a set-up only when the person asked for it. `load` is that choice (the
/// welcome's "Load the sample project"); `clear` removes every sample and nothing else; `auto`, sent
/// when Studio opens, loads nothing by itself: it gives a reopened session that holds the samples
/// its pictures back. Answers whether samples are in. A capture asks for them by name with
/// `SNAPEYE_DEMO_STUDIO=1` (no welcome); `SNAPEYE_NO_DEMO` is the scripted checks' switch for the
/// engine's colour test rig.
#[tauri::command(async)]
pub fn studio_demo(state: tauri::State<'_, StudioState>, action: String) -> Result<bool, String> {
    use studio_host::demo;
    // The engine keeps the choice (and takes the samples out of a session nobody chose them for).
    let samples = |on: bool| -> Result<(), String> {
        let r = handle(
            &state,
            &serde_json::json!({"op": "press", "id": "project_samples", "arg": {"on": on}}),
        );
        if r["ok"] == true {
            Ok(())
        } else {
            Err(r["error"].as_str().unwrap_or("refused").to_string())
        }
    };
    match action.as_str() {
        "clear" => {
            samples(false)?;
            return Ok(false);
        }
        // the person's choice: "Load the sample project"
        "load" => samples(true)?,
        // Opening Studio: nothing is loaded unasked. A session that holds the samples (the person
        // chose them) gets its pictures back below; a capture that names the samples
        // (`SNAPEYE_DEMO_STUDIO`) gets them without the welcome.
        "auto" => {
            if std::env::var_os("SNAPEYE_DEMO_STUDIO").is_some()
                && std::env::var_os("SNAPEYE_NO_DEMO").is_none()
            {
                samples(true)?;
                let _ = handle(
                    &state,
                    &serde_json::json!({"op": "press", "id": "project_first_run", "arg": {"done": true}}),
                );
            } else if !demo::loaded(&state) {
                return Ok(false);
            }
        }
        // whether the page marks samples (the capture-only switch hides banner and tags)
        "marks" => return Ok(std::env::var_os("SNAPEYE_HIDE_SAMPLE_MARKS").is_none()),
        other => return Err(format!("unknown action '{other}'")),
    }
    let pack = demo::Pack::load(&demo_dir()?)?;
    if demo::loaded(&state) {
        // The person asked for them where some are already in (a session where they made a sample
        // their own): the rest is added, nothing there is touched.
        if action == "load" {
            for problem in demo::load_missing(&state, &pack)? {
                crate::app::log_line(&format!("studio samples: {problem}"));
            }
        }
        // a saved project brings its sample sources back without their pictures
        demo::refresh_pictures(&state, &pack);
        return Ok(true);
    }
    for problem in demo::load(&state, &pack, &Default::default())? {
        crate::app::log_line(&format!("studio samples: {problem}"));
    }
    Ok(true)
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
    // Both lines are for a window that stays white: they say whether building it ever finished.
    crate::app::log_line("studio window: opening");
    let built = crate::studio::debug_args(WebviewWindowBuilder::new(
        app,
        "studio",
        WebviewUrl::App("studio/index.html".into()),
    ))
    .title(t("SnapEye Studio"))
    .inner_size(1360.0, 860.0)
    .min_inner_size(900.0, 600.0)
    .build();
    match built {
        Ok(w) => {
            crate::app::log_line("studio window: built");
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

#[cfg(test)]
mod open_tests {
    use super::url_allowed;

    #[test]
    fn only_the_developers_pages_open() {
        for ok in [
            "https://wemiller.com/support/",
            "https://wemiller.com/tools/snapeye/faq/",
            "https://wemiller.com/apps/",
            "https://github.com/blaineam/SnapEye",
            "https://github.com/blaineam/SnapEye/issues/new",
        ] {
            assert!(url_allowed(ok), "{ok}");
        }
        for bad in [
            "http://wemiller.com/",
            "https://wemiller.com.evil.example/",
            "https://evil.example/https://wemiller.com/",
            "https://github.com/blaineam/SnapEyeX",
            "file:///etc/passwd",
            "https://wemiller.com/a b",
            "https://wemiller.com/\"&calc",
            "https://wemiller.com/%0a",
            "javascript:alert(1)",
            "",
        ] {
            assert!(!url_allowed(bad), "{bad}");
        }
    }
}
