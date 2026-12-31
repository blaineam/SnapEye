//! The tray app. It lives in the notification area with no window until it is asked for one:
//! the global shortcuts, the tray menu and the toolbar all end up in `handle_action`. Captures
//! run on their own threads; the small web pages in `ui/` are only the faces on top.

use crate::i18n::{t, tf};
use crate::install;
use serde::Serialize;
use snapeye_core::{
    camera::{CameraChoice, WebcamOptions},
    frame_ops::compose,
    game,
    hotkey::Hotkey,
    recording::{AudioApp, RecordOptions, Recording},
    replay::ReplayBuffer,
    settings::{Destination, ImageFormat, Settings},
    vr::{Eye, VrStatus},
    CaptureTarget, Frame, PickMode, Picked,
};
use snapeye_output::Delivered;
use snapeye_platform::{listen_hotkeys, HotkeyWait};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, Wry,
};

const TOOLBAR_W: f64 = 680.0;
const TOOLBAR_H: f64 = 84.0;
const TOOLBAR_H_OPEN: f64 = 372.0;
/// Extra height of the options panel when it shows the VR row.
const TOOLBAR_VR_ROW: f64 = 46.0;

struct Active {
    rec: Box<dyn Recording>,
    started: Instant,
    /// Live captions, when they are on for this recording.
    captions: Option<snapeye_captions::LiveCaptions>,
}

/// What the little preview window shows after a capture.
#[derive(Clone, Serialize)]
pub(crate) struct Toast {
    /// "image", "video" or "error"
    kind: String,
    title: String,
    detail: String,
    path: Option<String>,
    data_url: Option<String>,
    /// A screenshot the markup window can open (the preview offers "Mark up").
    markable: bool,
}

impl Toast {
    pub(crate) fn image(
        title: &str,
        detail: String,
        path: Option<String>,
        data_url: Option<String>,
    ) -> Toast {
        Toast {
            kind: "image".into(),
            title: title.into(),
            detail,
            path,
            data_url,
            markable: false,
        }
    }
}

/// A short notice in the corner. `kind` is "image", "video" or "error".
pub(crate) fn toast_with(app: &AppHandle, title: &str, detail: &str, kind: &str) {
    toast(
        app,
        Toast {
            kind: kind.into(),
            title: title.into(),
            detail: detail.into(),
            path: None,
            data_url: None,
            markable: false,
        },
    );
}

pub struct AppState {
    settings: Mutex<Settings>,
    recording: Mutex<Option<Active>>,
    toast: Mutex<Option<Toast>>,
    /// Bumped whenever the shortcuts change, so the hotkey thread registers the new ones.
    hotkey_gen: AtomicU64,
    busy: AtomicBool,
    record_item: Mutex<Option<MenuItem<Wry>>>,
    /// The headset's name while SteamVR is running and can be captured; `None` otherwise.
    vr_ready: Mutex<Option<String>>,
    /// The replay buffer while it is running, and the tray item that turns it on and off.
    replay: Mutex<Option<Box<dyn ReplayBuffer>>>,
    replay_item: Mutex<Option<MenuItem<Wry>>>,
    /// The phone remote while it is switched on, and why it could not start if it could not.
    remote: Mutex<Option<snapeye_remote::Remote>>,
    remote_error: Mutex<Option<String>>,
}

pub(crate) fn state(app: &AppHandle) -> tauri::State<'_, AppState> {
    app.state::<AppState>()
}

impl AppState {
    pub(crate) fn settings_clone(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
}

/// Show a message box (the app has no console). Skipped when `SNAPEYE_NO_DIALOG` is set.
#[cfg(target_os = "linux")]
fn say(title: &str, text: &str) {
    if std::env::var_os("SNAPEYE_NO_DIALOG").is_some() {
        return;
    }
    eprintln!("{title}: {text}");
    // A desktop notification where there is a notification service.
    let _ = std::process::Command::new("notify-send")
        .args(["--app-name=SnapEye", title, text])
        .status();
}

#[cfg(windows)]
fn say(title: &str, text: &str) {
    use windows::{
        core::HSTRING,
        Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK},
        },
    };
    if std::env::var_os("SNAPEYE_NO_DIALOG").is_some() {
        return;
    }
    // SAFETY: a plain modal message box.
    unsafe {
        MessageBoxW(
            Some(HWND::default()),
            &HSTRING::from(text),
            &HSTRING::from(title),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

pub fn run() {
    install_panic_log();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    let quiet = has("--quiet");

    if has("--install") {
        match install::install(quiet) {
            Ok(dir) => {
                if !quiet {
                    say(
                        "SnapEye",
                        &format!(
                            "{}\n\n{}",
                            tf("SnapEye is installed in {1}.", &[&dir.display().to_string()]),
                            t("It starts with Windows and lives in the notification area. Press Ctrl+Shift+5 for the toolbar.")
                        ),
                    );
                }
            }
            Err(e) => {
                say(&t("SnapEye could not be installed"), &e);
                std::process::exit(1);
            }
        }
        return;
    }
    if has("--uninstall") {
        if let Err(e) = install::uninstall(has("--keep-data")) {
            say(&t("SnapEye could not be fully removed"), &e);
            std::process::exit(1);
        }
        if !quiet {
            say("SnapEye", &t("SnapEye has been removed."));
        }
        return;
    }
    // Portable: asked for with --portable, or a file named portable.txt sits next to the program
    // (the downloadable zip ships one). Settings then live beside the program, not in the profile.
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        if has("--portable") || dir.join("portable.txt").exists() {
            std::env::set_var("SNAPEYE_DATA_DIR", dir.join("SnapEyeData"));
        }
    }

    let first_run = snapeye_output::settings_path()
        .map(|p| !p.exists())
        .unwrap_or(false);
    let settings = snapeye_output::load_settings();
    if first_run {
        let _ = snapeye_output::save_settings(&settings);
    }
    let show_settings = has("--show-settings") || first_run;

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // Starting SnapEye again (from the Start menu, say) brings up its settings, unless it
            // was asked to open a picture or a recording.
            // The window is opened from another thread: on Windows this runs inside the second
            // copy's blocking message, where a web view cannot be set up reliably (the window
            // sometimes stayed white, its page never loaded).
            let app = app.clone();
            std::thread::spawn(move || {
                if args.iter().any(|a| a == "--studio") {
                    crate::studio::open_studio(&app);
                } else if !crate::edit::handle_args(&app, &args) {
                    open_settings(&app);
                }
            });
        }))
        .manage(crate::edit::EditState::default())
        .manage(crate::studio::new_state())
        .manage(AppState {
            settings: Mutex::new(settings),
            recording: Mutex::new(None),
            toast: Mutex::new(None),
            hotkey_gen: AtomicU64::new(1),
            busy: AtomicBool::new(false),
            record_item: Mutex::new(None),
            vr_ready: Mutex::new(None),
            replay: Mutex::new(None),
            replay_item: Mutex::new(None),
            remote: Mutex::new(None),
            remote_error: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_settings,
            action,
            set_option,
            toolbar_resize,
            get_toast,
            crate::studio::studio_dispatch,
            crate::studio::studio_import,
            crate::studio::studio_login_get,
            crate::studio::studio_login_set,
            crate::studio::studio_log,
            crate::studio::studio_open_url,
            crate::studio::studio_support_info,
            crate::studio::studio_demo,
            crate::plan::plan_plans,
            crate::plan::plan_subscribe,
            crate::plan::plan_restore,
            crate::plan::plan_manage,
            crate::plan::plan_paywall_wanted,
            crate::pick::studio_pick_file,
            crate::edit::markup_state,
            crate::edit::markup_set,
            crate::edit::markup_undo,
            crate::edit::markup_redo,
            crate::edit::markup_finish,
            crate::edit::markup_open_last,
            crate::edit::trim_state,
            crate::edit::trim_plan,
            crate::edit::trim_apply,
            crate::edit::frames_save,
            crate::edit::still_markup,
            crate::edit::trim_open_last,
            reveal,
            list_cameras,
            list_audio_apps,
            get_caption,
            get_remote,
            remote_pair_code,
            remote_cancel_code,
            remote_answer,
            remote_revoke,
            remote_remove_all,
            remote_reset,
        ])
        .setup(move |app| {
            log_line("setup: starting");
            // The engine learns the plan now, with none if there is none: the gate is on from launch.
            crate::plan::start(app.handle());
            build_tray(app.handle())?;
            log_line("setup: tray built");
            start_hotkeys(app.handle().clone());
            watch_vr(app.handle().clone());
            apply_remote(app.handle());
            // Off the event-loop thread: starting the buffer sets up COM as multithreaded, and a
            // thread that did that cannot later create windows (tao needs it single-threaded).
            let replay_app = app.handle().clone();
            std::thread::spawn(move || apply_replay(&replay_app));
            let studio = args.iter().any(|a| a == "--studio");
            if studio {
                crate::studio::open_studio(app.handle());
            }
            let opened = crate::edit::handle_args(app.handle(), &args) || studio;
            if show_settings && !opened {
                log_line("setup: opening settings");
                open_settings(app.handle());
                log_line("setup: settings requested");
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("SnapEye failed to start")
        .run(|app, event| {
            // The app has no window most of the time; closing the last one must not quit it.
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() && app.tray_by_id("main").is_some() {
                    api.prevent_exit();
                }
            }
        });
}

// ---------------------------------------------------------------- tray

/// The tray menu. The VR entries are only in it while SteamVR is running (`vr` is the headset's name).
fn tray_menu(app: &AppHandle, vr: Option<&str>) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let record = item(
        "record",
        if state(app).recording.lock().unwrap().is_some() {
            t("Stop recording")
        } else {
            t("Start recording")
        }
        .as_str(),
    )?;
    let mut entries: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = vec![
        Box::new(item("screen", &t("Capture screen"))?),
        Box::new(item("area", &t("Capture area"))?),
        Box::new(item("window", &t("Capture window"))?),
        Box::new(record.clone()),
        Box::new(PredefinedMenuItem::separator(app)?),
        Box::new(item("studio", &t("Open Studio"))?),
    ];
    if let Some(name) = vr {
        entries.push(Box::new(PredefinedMenuItem::separator(app)?));
        entries.push(Box::new(item(
            "vr_shot_left",
            &tf("Capture {1}: left eye", &[name]),
        )?));
        entries.push(Box::new(item(
            "vr_shot_right",
            &tf("Capture {1}: right eye", &[name]),
        )?));
        entries.push(Box::new(item(
            "vr_record_left",
            &tf("Record {1}: left eye", &[name]),
        )?));
        entries.push(Box::new(item(
            "vr_record_right",
            &tf("Record {1}: right eye", &[name]),
        )?));
        entries.push(Box::new(PredefinedMenuItem::separator(app)?));
    }
    entries.push(Box::new(item(
        "replay_save",
        &t("Save the last seconds (replay)"),
    )?));
    let replay_toggle = item(
        "replay_toggle",
        if state(app).replay.try_lock().is_ok_and(|g| g.is_some()) {
            t("Turn off the replay buffer")
        } else {
            t("Turn on the replay buffer")
        }
        .as_str(),
    )?;
    entries.push(Box::new(replay_toggle.clone()));
    #[cfg(windows)]
    {
        let locked = crate::plan::refuse_quick_vcam(&app.state::<studio_host::StudioState>());
        let text = crate::quick_vcam::menu_text(locked.is_some());
        entries.push(Box::new(item("vcam", &text)?));
    }
    entries.push(Box::new(item("toolbar", &t("Show toolbar"))?));
    entries.push(Box::new(item("markup", &t("Mark up last screenshot"))?));
    entries.push(Box::new(item("trim", &t("Trim last recording"))?));
    entries.push(Box::new(PredefinedMenuItem::separator(app)?));
    entries.push(Box::new(item("settings", &t("Settings..."))?));
    entries.push(Box::new(item("quit", &t("Quit SnapEye"))?));
    let refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = entries.iter().map(|b| b.as_ref()).collect();
    let menu = Menu::with_items(app, &refs)?;
    *state(app).record_item.lock().unwrap() = Some(record);
    *state(app).replay_item.lock().unwrap() = Some(replay_toggle);
    Ok(menu)
}

/// Look for SteamVR every few seconds and add or remove the VR entries as it starts and stops.
fn watch_vr(app: AppHandle) {
    if !snapeye_platform::default_backend().capabilities().vr {
        return;
    }
    std::thread::spawn(move || {
        let mut shown: Option<String> = None;
        loop {
            let now = match snapeye_platform::default_backend().vr_status() {
                VrStatus::Ready { headset } => Some(headset),
                VrStatus::Unavailable(_) => None,
            };
            *state(&app).vr_ready.lock().unwrap() = now.clone();
            if now != shown {
                shown = now;
                if let (Some(tray), Ok(menu)) =
                    (app.tray_by_id("main"), tray_menu(&app, shown.as_deref()))
                {
                    let _ = tray.set_menu(Some(menu));
                }
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

/// Build the tray's menu again, for a line that says something else now.
#[cfg(windows)]
pub fn refresh_tray(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("main") else {
        return; // not built yet (it is built with the current state), or no tray here
    };
    let vr = state(app).vr_ready.lock().unwrap().clone();
    if let Ok(menu) = tray_menu(app, vr.as_deref()) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    // GNOME shows no tray icons without an extension. With nowhere to put the icon, SnapEye is
    // an ordinary window instead: closing it quits (see the exit handler in `run`).
    if !snapeye_platform::tray_available() {
        log_line("no tray on this desktop: opening a window instead");
        open_settings(app);
        return Ok(());
    }
    let menu = tray_menu(app, None)?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("SnapEye")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| handle_action(app, event.id.as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_toolbar(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn set_tray_tooltip(app: &AppHandle, text: &str) {
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(text));
    }
}

// ---------------------------------------------------------------- actions

/// Everything the user can ask for, from the tray, a shortcut, or the toolbar.
fn handle_action(app: &AppHandle, name: &str) {
    match name {
        "screen" => spawn_capture(app, Kind::Screen),
        "area" => spawn_capture(app, Kind::Area),
        "window" => spawn_capture(app, Kind::Window),
        "studio" => crate::studio::open_studio(app),
        "record" => {
            let app = app.clone();
            std::thread::spawn(move || toggle_record(&app));
        }
        "vr_shot_left" => spawn_capture(app, Kind::Vr(Eye::Left)),
        "vr_shot_right" => spawn_capture(app, Kind::Vr(Eye::Right)),
        "vr_record_left" | "vr_record_right" => {
            let eye = if name == "vr_record_left" {
                Eye::Left
            } else {
                Eye::Right
            };
            let app = app.clone();
            std::thread::spawn(move || toggle_record_target(&app, CaptureTarget::VrEye { eye }));
        }
        "replay_save" => {
            let app = app.clone();
            std::thread::spawn(move || save_replay(&app));
        }
        "replay_toggle" => {
            let app = app.clone();
            std::thread::spawn(move || toggle_replay(&app));
        }
        #[cfg(windows)]
        "vcam" => {
            let app = app.clone();
            std::thread::spawn(move || {
                let settings = state(&app).settings.lock().unwrap().clone();
                let gate =
                    || crate::plan::refuse_quick_vcam(&app.state::<studio_host::StudioState>());
                match crate::quick_vcam::toggle(&settings, gate) {
                    Ok(msg) => toast_with(&app, &t("Virtual camera"), &msg, "video"),
                    Err(crate::quick_vcam::Refused::Failed(e)) => {
                        toast_with(&app, &t("Virtual camera"), &e, "error")
                    }
                    Err(crate::quick_vcam::Refused::Plan(no)) => {
                        log_line("virtual camera: it needs the Studio plan");
                        crate::plan::open_paywall(&app, &no);
                    }
                }
                refresh_tray(&app);
            });
        }
        "toolbar" => open_toolbar(app),
        "markup" => crate::edit::open_markup_last(app),
        "trim" => crate::edit::open_trim_last(app),
        "settings" => open_settings(app),
        "quit" => {
            let app = app.clone();
            std::thread::spawn(move || {
                stop_replay(&app);
                #[cfg(windows)]
                crate::quick_vcam::stop();
                finish_recording(&app);
                app.exit(0);
            });
        }
        _ => {}
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Screen,
    Area,
    Window,
    /// One eye of a SteamVR headset.
    Vr(Eye),
}

fn spawn_capture(app: &AppHandle, kind: Kind) {
    let app = app.clone();
    std::thread::spawn(move || {
        // One capture at a time: a second shortcut press while the picker is open is ignored.
        if state(&app).busy.swap(true, Ordering::SeqCst) {
            return;
        }
        close_window(&app, "toolbar");
        let settings = state(&app).settings.lock().unwrap().clone();
        // Give the toolbar a moment to disappear, then the countdown the user chose.
        std::thread::sleep(settings.capture_wait());
        let outcome = capture(kind);
        state(&app).busy.store(false, Ordering::SeqCst);
        match outcome {
            Ok(Some(frame)) => deliver(&app, &frame, &settings),
            Ok(None) => {} // cancelled with Esc
            Err(e) => toast(
                &app,
                Toast {
                    kind: "error".into(),
                    title: t("Couldn't capture"),
                    detail: e,
                    path: None,
                    data_url: None,
                    markable: false,
                },
            ),
        }
    });
}

fn capture(kind: Kind) -> Result<Option<Frame>, String> {
    let mut backend = snapeye_platform::default_backend();
    match kind {
        Kind::Vr(eye) => backend
            .capture_still(&CaptureTarget::VrEye { eye })
            .map(Some)
            .map_err(|e| e.to_string()),
        Kind::Screen => backend
            .capture_still(&CaptureTarget::Screen { monitor: None })
            .map(Some)
            .map_err(|e| e.to_string()),
        Kind::Area => {
            let outcome = backend.pick(PickMode::Region).map_err(|e| e.to_string())?;
            match outcome.picked {
                Picked::Region(rect) => compose(&outcome.frozen, rect)
                    .map(Some)
                    .map_err(|e| e.to_string()),
                _ => Ok(None),
            }
        }
        Kind::Window => {
            let outcome = backend.pick(PickMode::Window).map_err(|e| e.to_string())?;
            match outcome.picked {
                Picked::Window(id) => backend
                    .capture_still(&CaptureTarget::Window { id })
                    .map(Some)
                    .map_err(|e| e.to_string()),
                _ => Ok(None),
            }
        }
    }
}

fn deliver(app: &AppHandle, frame: &Frame, settings: &Settings) {
    match snapeye_output::deliver(frame, settings) {
        Ok(delivered) => {
            crate::edit::remember_shot(
                app,
                frame,
                match &delivered {
                    Delivered::File(p) => Some(p.clone()),
                    Delivered::Clipboard => None,
                },
            );
            if !settings.show_thumbnail {
                return;
            }
            let (title, detail, path) = match &delivered {
                Delivered::File(p) => (
                    t("Screenshot saved"),
                    p.display().to_string(),
                    Some(p.display().to_string()),
                ),
                Delivered::Clipboard => {
                    (t("Copied to the clipboard"), t("Paste it anywhere"), None)
                }
            };
            toast(
                app,
                Toast {
                    kind: "image".into(),
                    title,
                    detail,
                    path,
                    data_url: thumbnail(frame),
                    markable: true,
                },
            );
        }
        Err(e) => toast(
            app,
            Toast {
                kind: "error".into(),
                title: t("Couldn't save"),
                detail: e.to_string(),
                path: None,
                data_url: None,
                markable: false,
            },
        ),
    }
}

/// A small PNG of the capture, as a `data:` URL for the preview window.
pub(crate) fn thumbnail(frame: &Frame) -> Option<String> {
    use base64::Engine;
    let width = 560u32.min(frame.width);
    let height = ((u64::from(frame.height) * u64::from(width)) / u64::from(frame.width.max(1)))
        .max(1) as u32;
    let small = snapeye_core::camera::scale_bgra(
        &frame.data,
        frame.width,
        frame.height,
        width,
        height,
        false,
    );
    let thumb = Frame {
        width,
        height,
        format: frame.format,
        stride: width as usize * 4,
        data: small,
        pts_us: 0,
    };
    let png = snapeye_output::encode(&thumb, ImageFormat::Png).ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

// ---------------------------------------------------------------- recording

fn record_options(settings: &Settings, with_webcam: bool, path: &Path) -> RecordOptions {
    let v = &settings.video;
    let webcam = (with_webcam && v.webcam.overlay).then(|| WebcamOptions {
        camera: CameraChoice::Default,
        corner: v.webcam.corner,
        size_fraction: v.webcam.size_fraction,
        mirror: false,
        separate_file: v.webcam.save_separate_full_res.then(|| {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            path.with_file_name(format!("{stem}-webcam.mp4"))
        }),
    });
    let audio_app = v.audio.app.as_deref().and_then(AudioApp::parse);
    let mut options = RecordOptions {
        fps: v.fps,
        show_cursor: v.show_cursor,
        hardware_encode: v.hardware_encode,
        // One program's sound takes the place of everything the computer plays.
        system_audio: v.audio.system_audio && audio_app.is_none(),
        audio_app,
        microphone: v.audio.microphone,
        clean_microphone: v.audio.clean_microphone,
        separate_tracks: v.audio.separate_tracks,
        // Sound and camera are on by default in settings, not asked for by name each time: a
        // missing microphone or webcam is a note, not a failed recording.
        audio_optional: true,
        webcam,
        ..Default::default()
    };
    if v.game_mode.enabled {
        game::apply(&mut options, &v.game_mode);
    }
    options
}

// ---------------------------------------------------------------- replay buffer

/// Start or stop the buffer to match the settings (on at start-up if it was left on).
fn apply_replay(app: &AppHandle) {
    let settings = state(app).settings.lock().unwrap().clone();
    stop_replay(app);
    if settings.replay.enabled {
        start_replay(app);
    }
}

/// Bring the buffer back after a recording, if the settings have it on.
fn resume_replay(app: &AppHandle) {
    if state(app).settings.lock().unwrap().replay.enabled {
        start_replay(app);
    }
}

fn set_replay_item(app: &AppHandle, on: bool) {
    if let Some(item) = state(app).replay_item.lock().unwrap().as_ref() {
        let _ = item.set_text(if on {
            t("Turn off the replay buffer")
        } else {
            t("Turn on the replay buffer")
        });
    }
}

fn start_replay(app: &AppHandle) {
    if state(app).replay.lock().unwrap().is_some() {
        return;
    }
    let settings = state(app).settings.lock().unwrap().clone();
    let options = record_options(&settings, false, Path::new(""));
    let mut backend = snapeye_platform::default_backend();
    match backend.start_replay(
        &CaptureTarget::Screen { monitor: None },
        &options,
        settings.replay.seconds,
    ) {
        Ok(buffer) => {
            *state(app).replay.lock().unwrap() = Some(buffer);
            set_replay_item(app, true);
        }
        Err(e) => toast(
            app,
            error_toast(&t("Couldn't start the replay buffer"), e.to_string()),
        ),
    }
}

fn stop_replay(app: &AppHandle) {
    let buffer = state(app).replay.lock().unwrap().take();
    if let Some(b) = buffer {
        b.stop();
    }
    set_replay_item(app, false);
}

/// The tray item turns the buffer on or off, and remembers it.
fn toggle_replay(app: &AppHandle) {
    let on = state(app).replay.lock().unwrap().is_some();
    let mut settings = state(app).settings.lock().unwrap().clone();
    settings.replay.enabled = !on;
    if let Err(e) = snapeye_output::save_settings(&settings) {
        log_line(&format!("could not save the replay setting: {e}"));
    }
    *state(app).settings.lock().unwrap() = settings;
    apply_replay(app);
}

/// Write the last seconds to a file. Says so (with the reason) when the buffer is off.
fn save_replay(app: &AppHandle) {
    let settings = state(app).settings.lock().unwrap().clone();
    let path = match snapeye_output::new_file_path(&settings, "mp4") {
        Ok(p) => p,
        Err(e) => {
            return toast(
                app,
                error_toast(&t("Couldn't save the replay"), e.to_string()),
            )
        }
    };
    let result = match state(app).replay.lock().unwrap().as_ref() {
        Some(buffer) => buffer.save(&path, None).map_err(|e| e.to_string()),
        None => Err(t(
            "The replay buffer is off. Turn it on from the tray menu or in Settings.",
        )),
    };
    match result {
        Ok(s) => {
            let mut detail = format!("{:.0}s, {}x{}", s.duration.as_secs_f64(), s.width, s.height);
            if !s.audio_tracks.is_empty() {
                detail = join_parts(&detail, &with_tracks(&s.audio_tracks));
            }
            toast(
                app,
                Toast {
                    kind: "video".into(),
                    title: t("Replay saved"),
                    detail,
                    path: Some(s.path.display().to_string()),
                    data_url: None,
                    markable: false,
                },
            );
        }
        Err(e) => toast(app, error_toast(&t("Couldn't save the replay"), e)),
    }
}

fn toggle_record(app: &AppHandle) {
    toggle_record_target(app, CaptureTarget::Screen { monitor: None });
}

fn toggle_record_target(app: &AppHandle, target: CaptureTarget) {
    if state(app).recording.lock().unwrap().is_some() {
        finish_recording(app);
        return;
    }
    close_window(app, "toolbar");
    std::thread::sleep(Duration::from_millis(250));
    let settings = state(app).settings.lock().unwrap().clone();
    // The recording keeps everything the buffer would, so the buffer rests while it runs (two
    // captures of one screen at once only cost speed) and comes back when the recording ends.
    stop_replay(app);
    let path = match snapeye_output::new_file_path(&settings, "mp4") {
        Ok(p) => p,
        Err(e) => {
            resume_replay(app);
            return toast(
                app,
                error_toast(&t("Couldn't start recording"), e.to_string()),
            );
        }
    };
    let mut backend = snapeye_platform::default_backend();
    let captions = start_captions(app, &settings);
    let tap = captions.as_ref().map(|c| c.tap());
    let options = |webcam: bool| {
        let mut o = record_options(&settings, webcam, &path);
        o.audio_tap = tap.clone();
        o
    };
    let started = match backend.start_recording(&target, &path, &options(true)) {
        Ok(r) => Ok(r),
        // No webcam (or it is blocked): record without it rather than not at all.
        Err(e)
            if settings.video.webcam.overlay && e.to_string().to_lowercase().contains("camera") =>
        {
            toast(
                app,
                error_toast(&t("Recording without the webcam"), e.to_string()),
            );
            backend.start_recording(&target, &path, &options(false))
        }
        Err(e) => Err(e),
    };
    match started {
        Ok(rec) => {
            if captions.is_some() {
                open_captions(app);
            }
            *state(app).recording.lock().unwrap() = Some(Active {
                rec,
                started: Instant::now(),
                captions,
            });
            if let Some(item) = state(app).record_item.lock().unwrap().as_ref() {
                let _ = item.set_text(t("Stop recording"));
            }
            let app2 = app.clone();
            std::thread::spawn(move || tooltip_ticker(&app2));
        }
        Err(e) => {
            resume_replay(app);
            toast(
                app,
                error_toast(&t("Couldn't start recording"), e.to_string()),
            )
        }
    }
}

/// Live captions for this recording, if they are switched on and set up. Says why when they are not.
fn start_captions(app: &AppHandle, settings: &Settings) -> Option<snapeye_captions::LiveCaptions> {
    let c = &settings.captions;
    if !c.enabled {
        return None;
    }
    let (Some(lib), Some(model)) = (&c.library, &c.model) else {
        toast(
            app,
            error_toast(
                &t("Captions are off for this recording"),
                t("Choose the Vosk library and a speech model in Settings first."),
            ),
        );
        return None;
    };
    match snapeye_captions::LiveCaptions::from_vosk(lib, model) {
        Ok(c) => Some(c),
        Err(e) => {
            toast(
                app,
                error_toast(&t("Captions are off for this recording"), e),
            );
            None
        }
    }
}

/// A caption strip over the bottom of the screen while recording. It is shown to you and kept out
/// of the recording itself (the captions are saved beside the video as .srt and .vtt).
fn open_captions(app: &AppHandle) {
    close_window(app, "captions");
    let (ax, ay, aw, ah) = primary_area(app);
    let (w, h) = (1000.0, 110.0);
    let built = crate::studio::debug_args(WebviewWindowBuilder::new(
        app,
        "captions",
        WebviewUrl::App("captions.html".into()),
    ))
    .title(t("SnapEye Captions"))
    .inner_size(w, h)
    .position(ax + (aw - w) / 2.0, ay + ah - h - 70.0)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(false)
    .content_protected(true)
    .build();
    if let Ok(w) = built {
        let _ = w.set_ignore_cursor_events(true);
    }
}

/// The caption showing now (empty when none), for the caption strip.
#[tauri::command]
fn get_caption(state: tauri::State<'_, AppState>) -> String {
    let g = state.recording.lock().unwrap();
    g.as_ref()
        .and_then(|a| {
            a.captions
                .as_ref()
                .map(|c| c.current_text(a.started.elapsed().as_micros() as u64))
        })
        .unwrap_or_default()
}

/// Two parts of a one-line detail, joined the way the language joins them.
fn join_parts(first: &str, second: &str) -> String {
    tf("{1}, {2}", &[first, second])
}

/// "with system sound and microphone": what a saved video holds, from the engine's track names
/// ("system", "microphone", "application", or two joined by " + ").
fn with_tracks(tracks: &[String]) -> String {
    let named: Vec<String> = tracks
        .iter()
        .map(|track| {
            track
                .split(" + ")
                .map(|kind| match kind {
                    "system" => t("system sound"),
                    "microphone" => t("microphone"),
                    "application" => t("application sound"),
                    other => other.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" + ")
        })
        .collect();
    let all = named
        .split_first()
        .map(|(first, rest)| {
            rest.iter()
                .fold(first.clone(), |acc, next| tf("{1} and {2}", &[&acc, next]))
        })
        .unwrap_or_default();
    tf("with {1}", &[&all])
}

fn error_toast(title: &str, detail: String) -> Toast {
    Toast {
        kind: "error".into(),
        title: title.into(),
        detail,
        path: None,
        data_url: None,
        markable: false,
    }
}

/// Keep the tray tooltip showing how long the recording has been going.
fn tooltip_ticker(app: &AppHandle) {
    loop {
        let secs = match state(app).recording.lock().unwrap().as_ref() {
            Some(a) => a.started.elapsed().as_secs(),
            None => return,
        };
        set_tray_tooltip(
            app,
            &tf(
                "SnapEye: recording {1}",
                &[&format!("{}:{:02}", secs / 60, secs % 60)],
            ),
        );
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn finish_recording(app: &AppHandle) {
    let active = state(app).recording.lock().unwrap().take();
    let Some(active) = active else { return };
    if let Some(item) = state(app).record_item.lock().unwrap().as_ref() {
        let _ = item.set_text(t("Start recording"));
    }
    set_tray_tooltip(app, "SnapEye");
    close_window(app, "captions");
    match active.rec.stop() {
        Ok(s) => {
            crate::edit::remember_video(app, s.path.clone());
            let mut detail = format!("{:.0}s, {}x{}", s.duration.as_secs_f64(), s.width, s.height);
            if let Some(c) = &active.captions {
                match c.finish(&s.path) {
                    Ok((_, _, n)) => {
                        let part = tf("{1} captions saved beside it", &[&n.to_string()]);
                        detail = join_parts(&detail, &part);
                    }
                    Err(e) => {
                        let part = tf("captions not saved: {1}", &[&e.to_string()]);
                        detail = join_parts(&detail, &part);
                    }
                }
            }
            if !s.audio_tracks.is_empty() {
                detail = join_parts(&detail, &with_tracks(&s.audio_tracks));
            }
            if let Some(w) = s.warnings.first() {
                detail = tf("{1}. Note: {2}", &[&detail, w]);
            }
            toast(
                app,
                Toast {
                    kind: "video".into(),
                    title: t("Recording saved"),
                    detail,
                    path: Some(s.path.display().to_string()),
                    data_url: None,
                    markable: false,
                },
            );
        }
        Err(e) => toast(app, error_toast(&t("Recording failed"), e.to_string())),
    }
    resume_replay(app);
}

// ---------------------------------------------------------------- shortcuts

fn bindings(settings: &Settings) -> Vec<(u32, Hotkey)> {
    let hk = &settings.hotkeys;
    vec![
        (1, hk.screen.clone()),
        (2, hk.region.clone()),
        (3, hk.window.clone()),
        (4, hk.record.clone()),
        (5, hk.replay.clone()),
    ]
}

/// Register the global shortcuts, and register them again whenever the settings change them.
fn start_hotkeys(app: AppHandle) {
    std::thread::spawn(move || {
        let mut seen = 0u64;
        let mut listener = None;
        loop {
            let gen = state(&app).hotkey_gen.load(Ordering::SeqCst);
            if gen != seen {
                seen = gen;
                listener = None; // drops the old one, which unregisters its shortcuts
                let settings = state(&app).settings.lock().unwrap().clone();
                match listen_hotkeys(&bindings(&settings)) {
                    Ok(l) => listener = Some(l),
                    Err(e) => toast(
                        &app,
                        error_toast(&t("A shortcut is unavailable"), e.to_string()),
                    ),
                }
            }
            match &listener {
                Some(l) => match l.wait(Duration::from_millis(250)) {
                    HotkeyWait::Pressed(1) => handle_action(&app, "screen"),
                    HotkeyWait::Pressed(2) => handle_action(&app, "area"),
                    HotkeyWait::Pressed(3) => handle_action(&app, "toolbar"),
                    HotkeyWait::Pressed(4) => handle_action(&app, "record"),
                    HotkeyWait::Pressed(5) => handle_action(&app, "replay_save"),
                    HotkeyWait::Pressed(_) | HotkeyWait::Timeout => {}
                    HotkeyWait::Closed => listener = None,
                },
                None => std::thread::sleep(Duration::from_millis(500)),
            }
        }
    });
}

// ---------------------------------------------------------------- windows

/// Primary display in logical units: x, y, width, height.
pub(crate) fn primary_area(app: &AppHandle) -> (f64, f64, f64, f64) {
    match app.primary_monitor().ok().flatten() {
        Some(m) => {
            let sf = m.scale_factor();
            let (p, s) = (m.position(), m.size());
            (
                f64::from(p.x) / sf,
                f64::from(p.y) / sf,
                f64::from(s.width) / sf,
                f64::from(s.height) / sf,
            )
        }
        None => (0.0, 0.0, 1920.0, 1080.0),
    }
}

pub(crate) fn close_window(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.close();
    }
}

fn open_toolbar(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("toolbar") {
        let _ = w.set_focus();
        return;
    }
    let (ax, ay, aw, ah) = primary_area(app);
    let (x, y) = (ax + (aw - TOOLBAR_W) / 2.0, ay + ah - TOOLBAR_H - 56.0);
    let _ = crate::studio::debug_args(WebviewWindowBuilder::new(
        app,
        "toolbar",
        WebviewUrl::App("toolbar.html".into()),
    ))
    .title(t("SnapEye Toolbar"))
    .inner_size(TOOLBAR_W, TOOLBAR_H)
    .position(x, y)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(true)
    .build();
}

fn open_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let built = crate::studio::debug_args(WebviewWindowBuilder::new(
        app,
        "settings",
        WebviewUrl::App("settings.html".into()),
    ))
    .title(t("SnapEye Settings"))
    .inner_size(640.0, 760.0)
    .min_inner_size(520.0, 480.0)
    .center()
    .build();
    if let Err(e) = built {
        log_line(&format!("could not open the settings window: {e}"));
    }
}

/// Write every panic (message, place, thread, backtrace) to app.log as well as stderr, so a crash
/// on a machine nobody is watching leaves its reason behind.
fn install_panic_log() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        log_line(&format!(
            "PANIC on thread {}: {info}\n{}",
            thread.name().unwrap_or("(unnamed)"),
            std::backtrace::Backtrace::force_capture()
        ));
        previous(info);
    }));
}

/// Append a line to `app.log` in the data folder (the app has no console to print to).
pub(crate) fn log_line(line: &str) {
    if let Some(dir) = snapeye_output::settings_path()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("app.log"))
        {
            let _ = writeln!(f, "{line}");
        }
    }
}

/// Show the preview/notice window in the corner for a few seconds.
pub(crate) fn toast(app: &AppHandle, t: Toast) {
    *state(app).toast.lock().unwrap() = Some(t);
    close_window(app, "thumb");
    let (ax, ay, aw, ah) = primary_area(app);
    let (w, h) = (340.0, 236.0);
    let _ = crate::studio::debug_args(WebviewWindowBuilder::new(
        app,
        "thumb",
        WebviewUrl::App("thumb.html".into()),
    ))
    .title("SnapEye")
    .inner_size(w, h)
    .position(ax + aw - w - 20.0, ay + ah - h - 64.0)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .focused(false)
    .build();
}

// ---------------------------------------------------------------- commands the web pages call

#[tauri::command]
fn get_state(app: AppHandle, state: tauri::State<'_, AppState>) -> serde_json::Value {
    let settings = state.settings.lock().unwrap().clone();
    serde_json::json!({
        "settings": settings,
        "version": env!("CARGO_PKG_VERSION"),
        "recording": state.recording.lock().unwrap().is_some(),
        "replay": state.replay.try_lock().map(|g| g.is_some()).unwrap_or(true),
        "vr": { "ready": state.vr_ready.lock().unwrap().is_some(), "headset": state.vr_ready.lock().unwrap().clone() },
        "login": install::login_start_enabled(),
        // the recorder's own microphone clean-up exists on Windows and Linux (the Mac app is Swift)
        "micClean": cfg!(any(windows, target_os = "linux")),
        "installed": std::env::current_exe().map(|p| p.starts_with(install::install_dir())).unwrap_or(false),
        "dataDir": snapeye_output::settings_path().ok().and_then(|p| p.parent().map(|d| d.display().to_string())),
        "_": app.package_info().version.to_string(),
    })
}

#[tauri::command]
fn save_settings(app: AppHandle, mut settings: Settings) -> Result<(), String> {
    let old = state(&app).settings.lock().unwrap().remote.clone();
    settings.remote.token = String::new(); // the one shared secret of earlier builds is gone
    snapeye_output::save_settings(&settings).map_err(|e| e.to_string())?;
    let login = settings.start_at_login;
    let remote_changed = (old.enabled, old.port) != (settings.remote.enabled, settings.remote.port);
    let replay_changed = state(&app).settings.lock().unwrap().replay != settings.replay;
    *state(&app).settings.lock().unwrap() = settings;
    if remote_changed {
        apply_remote(&app);
    }
    if replay_changed {
        let app = app.clone();
        std::thread::spawn(move || apply_replay(&app));
    }
    state(&app).hotkey_gen.fetch_add(1, Ordering::SeqCst);
    if let Ok(exe) = std::env::current_exe() {
        // Only an installed copy registers itself to start with Windows.
        if exe.starts_with(install::install_dir()) {
            install::set_login_start(&exe, login)?;
        }
    }
    Ok(())
}

#[tauri::command]
fn action(app: AppHandle, name: String) {
    handle_action(&app, &name);
}

/// Quick options from the toolbar's menu: they change the saved settings straight away.
#[tauri::command]
fn set_option(app: AppHandle, key: String, value: serde_json::Value) -> Result<(), String> {
    let mut settings = state(&app).settings.lock().unwrap().clone();
    let on = value.as_bool().unwrap_or(false);
    match key.as_str() {
        "destination" => {
            settings.destination = match value.as_str() {
                Some("clipboard") => Destination::Clipboard,
                _ => Destination::Desktop,
            }
        }
        "microphone" => settings.video.audio.microphone = on,
        "clean_microphone" => settings.video.audio.clean_microphone = on,
        "system_audio" => settings.video.audio.system_audio = on,
        "webcam" => settings.video.webcam.overlay = on,
        "show_cursor" => settings.video.show_cursor = on,
        "delay" => settings.capture_delay_seconds = value.as_u64().unwrap_or(0).min(30) as u32,
        other => return Err(format!("unknown option {other}")),
    }
    snapeye_output::save_settings(&settings).map_err(|e| e.to_string())?;
    *state(&app).settings.lock().unwrap() = settings;
    Ok(())
}

#[tauri::command]
fn toolbar_resize(app: AppHandle, open: bool) {
    let Some(w) = app.get_webview_window("toolbar") else {
        return;
    };
    let (ax, ay, aw, ah) = primary_area(&app);
    let vr_row = if state(&app).vr_ready.lock().unwrap().is_some() {
        TOOLBAR_VR_ROW
    } else {
        0.0
    };
    let h = if open {
        TOOLBAR_H_OPEN + vr_row
    } else {
        TOOLBAR_H
    };
    let _ = w.set_size(tauri::LogicalSize::new(TOOLBAR_W, h));
    let _ = w.set_position(tauri::LogicalPosition::new(
        ax + (aw - TOOLBAR_W) / 2.0,
        ay + ah - h - 56.0,
    ));
}

#[tauri::command]
fn get_toast(state: tauri::State<'_, AppState>) -> Option<Toast> {
    state.toast.lock().unwrap().clone()
}

/// Show a saved file in Explorer.
#[cfg(windows)]
#[tauri::command]
fn reveal(path: String) {
    let _ = std::process::Command::new("explorer")
        .arg(format!("/select,{path}"))
        .spawn();
}

/// Show a saved file in the file manager (it opens the folder; there is no portable way to
/// select a file in every file manager).
#[cfg(target_os = "linux")]
#[tauri::command]
fn reveal(path: String) {
    let folder = Path::new(&path).parent().unwrap_or(Path::new("/"));
    let _ = std::process::Command::new("xdg-open").arg(folder).spawn();
}

/// Programs whose sound can be recorded alone: the names, those playing now first.
// Async so they run on a worker thread, never on the event-loop thread (see `setup`).
#[tauri::command]
async fn list_audio_apps() -> Vec<serde_json::Value> {
    snapeye_platform::default_backend()
        .audio_apps()
        .into_iter()
        .map(|a| serde_json::json!({"name": a.name, "pid": a.pid, "playing": a.playing}))
        .collect()
}

#[tauri::command]
async fn list_cameras() -> Vec<String> {
    snapeye_platform::default_backend()
        .cameras()
        .into_iter()
        .map(|c| c.name)
        .collect()
}

// ---------------------------------------------------------------- phone remote

/// What the phone page shows and presses.
struct Bridge(AppHandle);

impl snapeye_remote::Controller for Bridge {
    fn state(&self) -> serde_json::Value {
        let elapsed = state(&self.0)
            .recording
            .lock()
            .unwrap()
            .as_ref()
            .map(|a| a.started.elapsed().as_secs());
        let status = match elapsed {
            Some(s) => format!("Recording {}:{:02}", s / 60, s % 60),
            None => "Ready".to_owned(),
        };
        let replay = state(&self.0).settings.lock().unwrap().replay.clone();
        serde_json::json!({
            "title": "SnapEye",
            "status": status,
            "live": elapsed.is_some(),
            "controls": [
                {"id": "screen", "label": "Take a screenshot", "primary": true},
                {"id": "record", "label": if elapsed.is_some() { "Stop recording" } else { "Start recording" }, "active": elapsed.is_some()},
                {"id": "replay", "label": format!("Save the last {} seconds", replay.seconds)},
            ],
        })
    }

    fn press(&self, id: &str) -> Result<(), String> {
        match id {
            "screen" | "record" => {
                handle_action(&self.0, id);
                Ok(())
            }
            "replay" => {
                handle_action(&self.0, "replay_save");
                Ok(())
            }
            other => Err(format!("there is no button called {other}")),
        }
    }

    fn studio(&self, request: &serde_json::Value) -> serde_json::Value {
        // Never starts the engine: Studio runs only once it has been opened on the computer.
        self.0
            .state::<studio_host::StudioState>()
            .handle_if_running(request)
    }
}

/// The remote's files, beside the settings: the paired phones, and the key where there is no keyring.
fn remote_files() -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = snapeye_output::settings_path()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    (dir.join("remote-devices.json"), dir.join("remote-identity"))
}

/// The computer's name, for the phone's list and the `.local` address.
fn host_name() -> Option<String> {
    std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
}

/// Start, restart or stop the phone remote to match the settings.
fn apply_remote(app: &AppHandle) {
    let st = state(app);
    *st.remote.lock().unwrap() = None; // stops the old one and frees its port
    *st.remote_error.lock().unwrap() = None;
    let mut settings = st.settings.lock().unwrap().clone();
    // The one shared secret of earlier builds is forgotten: every phone pairs on its own now.
    if !settings.remote.token.is_empty() {
        settings.remote.token = String::new();
        if let Err(e) = snapeye_output::save_settings(&settings) {
            log_line(&format!("could not remove the old remote secret: {e}"));
        }
        st.settings.lock().unwrap().remote.token = String::new();
    }
    if !settings.remote.enabled {
        return;
    }
    let (devices_file, key_file) = remote_files();
    let name = host_name();
    let options = snapeye_remote::Options {
        addr: std::net::SocketAddr::from(([0, 0, 0, 0], settings.remote.port)),
        devices_file,
        identity: studio_io::remote_identity::remote_identity(key_file),
        computer_name: name.clone().unwrap_or_else(|| "SnapEye".into()),
        local_name: name,
    };
    match snapeye_remote::Remote::start(options, std::sync::Arc::new(Bridge(app.clone()))) {
        Ok(r) => *st.remote.lock().unwrap() = Some(r),
        Err(e) => {
            let msg = tf(
                "The phone remote couldn't start on port {1}: {2}",
                &[&settings.remote.port.to_string(), &e],
            );
            log_line(&msg);
            *st.remote_error.lock().unwrap() = Some(msg);
        }
    }
}

/// What the settings window shows for the remote: who is paired and who is asking.
#[tauri::command]
fn get_remote(app: AppHandle) -> serde_json::Value {
    let st = state(&app);
    let remote = st.remote.lock().unwrap();
    let Some(r) = remote.as_ref() else {
        return serde_json::json!({"running": false, "error": st.remote_error.lock().unwrap().clone()});
    };
    serde_json::json!({
        "running": true,
        "devices": r.devices(),
        "pending": r.pending(),
        "reused": r.take_reused_warning(),
        "keyInFile": studio_io::remote_identity::remote_identity(remote_files().1).in_file(),
    })
}

/// Do something with the running remote.
fn with_remote<T>(
    app: &AppHandle,
    f: impl FnOnce(&snapeye_remote::Remote) -> Result<T, String>,
) -> Result<T, String> {
    match state(app).remote.lock().unwrap().as_ref() {
        Some(r) => f(r),
        None => Err(t("The phone remote is off.")),
    }
}

/// A new pairing code to scan: good once, for two minutes.
#[tauri::command]
fn remote_pair_code(app: AppHandle) -> Result<serde_json::Value, String> {
    with_remote(&app, |r| {
        let code = r.pair_code().map_err(|e| t(&e))?;
        Ok(serde_json::json!({
            "link": code.link,
            "qr": snapeye_remote::qr_svg(&code.link),
            "expiresIn": code.expires_in,
        }))
    })
}

#[tauri::command]
fn remote_cancel_code(app: AppHandle) {
    let _ = with_remote(&app, |r| {
        r.cancel_code();
        Ok(())
    });
}

#[tauri::command]
fn remote_answer(app: AppHandle, number: String, allow: bool) -> Result<(), String> {
    with_remote(&app, |r| {
        r.answer(&number, allow);
        Ok(())
    })
}

#[tauri::command]
fn remote_revoke(app: AppHandle, id: String) -> Result<(), String> {
    with_remote(&app, |r| r.revoke(&id))
}

#[tauri::command]
fn remote_remove_all(app: AppHandle) -> Result<(), String> {
    with_remote(&app, snapeye_remote::Remote::remove_all)
}

/// A new key and no paired phones; also the way out when the saved ones cannot be read.
#[tauri::command]
fn remote_reset(app: AppHandle) -> Result<(), String> {
    if with_remote(&app, snapeye_remote::Remote::reset).is_ok() {
        return Ok(());
    }
    let (devices_file, key_file) = remote_files();
    let identity = studio_io::remote_identity::remote_identity(key_file);
    snapeye_remote::forget_everything(&devices_file, identity.as_ref())?;
    apply_remote(&app);
    Ok(())
}
