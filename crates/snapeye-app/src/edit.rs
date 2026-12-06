//! Editing what was just captured: the markup window for screenshots and the trim window for
//! recordings. All the work (the shapes and how they are drawn, the cut and how it is made) lives
//! in `snapeye-core` and `snapeye-platform`; this file hands them to the two web pages.

use crate::app::{close_window, primary_area, thumbnail, toast, toast_with, AppState, Toast};
use crate::i18n::{t, tf};
use serde::Serialize;
use snapeye_core::{
    annotate::{Document, Editor},
    settings::ImageFormat,
    trim::{plan, Method, TrimRequest},
    Frame,
};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

struct Markup {
    base: Frame,
    path: Option<PathBuf>,
    editor: Editor,
}

#[derive(Default)]
pub struct EditState {
    /// The last screenshot and the file it was saved to, if it was saved.
    shot: Mutex<Option<(Frame, Option<PathBuf>)>>,
    markup: Mutex<Option<Markup>>,
    /// The last recording.
    video: Mutex<Option<PathBuf>>,
    /// The video the trim window is showing.
    trimming: Mutex<Option<PathBuf>>,
}

fn st(app: &AppHandle) -> tauri::State<'_, EditState> {
    app.state::<EditState>()
}

pub fn remember_shot(app: &AppHandle, frame: &Frame, path: Option<PathBuf>) {
    *st(app).shot.lock().unwrap() = Some((frame.clone(), path));
}

pub fn remember_video(app: &AppHandle, path: PathBuf) {
    *st(app).video.lock().unwrap() = Some(path);
}

fn window(app: &AppHandle, label: &str, page: &str, title: &str, w: f64, h: f64) {
    if let Some(win) = app.get_webview_window(label) {
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }
    let (ax, ay, aw, ah) = primary_area(app);
    let (w, h) = (w.min(aw - 40.0), h.min(ah - 80.0));
    let _ = crate::studio::debug_args(WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::App(page.into()),
    ))
    .title(title)
    .inner_size(w, h)
    .min_inner_size(640.0, 460.0)
    .position(ax + (aw - w) / 2.0, ay + (ah - h) / 2.0)
    .focused(true)
    .build();
}

/// Open the markup window on the last screenshot.
pub fn open_markup_last(app: &AppHandle) {
    let Some((frame, path)) = st(app).shot.lock().unwrap().clone() else {
        toast_with(
            app,
            &t("Nothing to mark up yet"),
            &t("Take a screenshot first."),
            "error",
        );
        return;
    };
    open_markup(app, frame, path);
}

fn open_markup(app: &AppHandle, base: Frame, path: Option<PathBuf>) {
    *st(app).markup.lock().unwrap() = Some(Markup {
        base,
        path,
        editor: Editor::new(),
    });
    close_window(app, "thumb");
    if app.get_webview_window("markup").is_some() {
        // Already open on an older picture: start over with the new one.
        close_window(app, "markup");
    }
    window(
        app,
        "markup",
        "markup.html",
        &t("SnapEye Markup"),
        1180.0,
        800.0,
    );
}

/// Open the trim window on the last recording.
pub fn open_trim_last(app: &AppHandle) {
    let Some(path) = st(app).video.lock().unwrap().clone() else {
        toast_with(
            app,
            &t("Nothing to trim yet"),
            &t("Record something first."),
            "error",
        );
        return;
    };
    open_trim(app, path);
}

fn open_trim(app: &AppHandle, path: PathBuf) {
    *st(app).trimming.lock().unwrap() = Some(path);
    close_window(app, "thumb");
    close_window(app, "trim");
    window(app, "trim", "trim.html", &t("SnapEye Trim"), 1040.0, 760.0);
}

/// `--markup FILE` and `--trim FILE` on the command line (also what a second launch passes on).
/// True when the arguments asked for one of them.
pub fn handle_args(app: &AppHandle, args: &[String]) -> bool {
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
    };
    if let Some(p) = value("--markup") {
        match snapeye_output::load_image(&p) {
            Ok(frame) => open_markup(app, frame, Some(p)),
            Err(e) => toast_with(
                app,
                &t("Couldn't open the picture"),
                &e.to_string(),
                "error",
            ),
        }
        return true;
    }
    if let Some(p) = value("--trim") {
        open_trim(app, p);
        return true;
    }
    false
}

// ---------------------------------------------------------------- markup commands

fn png_data_url(frame: &Frame) -> Result<String, String> {
    use base64::Engine;
    let png = snapeye_output::encode(frame, ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

#[derive(Serialize)]
pub struct History {
    can_undo: bool,
    can_redo: bool,
    doc: Document,
}

fn history(m: &Markup) -> History {
    History {
        can_undo: m.editor.can_undo(),
        can_redo: m.editor.can_redo(),
        doc: m.editor.document().clone(),
    }
}

#[tauri::command]
pub fn markup_state(app: AppHandle) -> Result<serde_json::Value, String> {
    let es = st(&app);
    let guard = es.markup.lock().unwrap();
    let m = guard
        .as_ref()
        .ok_or_else(|| t("there is no picture to mark up"))?;
    Ok(serde_json::json!({
        "width": m.base.width,
        "height": m.base.height,
        "image": png_data_url(&m.base)?,
        "name": m.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()),
        "glyphs": snapeye_core::annotate::GLYPHS.to_vec(),
        "history": history(m),
    }))
}

/// The page sends the whole document after each change; the editor keeps the undo history.
#[tauri::command]
pub fn markup_set(app: AppHandle, doc: String) -> Result<History, String> {
    let doc = Document::from_json(&doc)?;
    let es = st(&app);
    let mut guard = es.markup.lock().unwrap();
    let m = guard
        .as_mut()
        .ok_or_else(|| t("there is no picture to mark up"))?;
    m.editor.replace(doc);
    Ok(history(m))
}

#[tauri::command]
pub fn markup_undo(app: AppHandle) -> Result<History, String> {
    let es = st(&app);
    let mut guard = es.markup.lock().unwrap();
    let m = guard
        .as_mut()
        .ok_or_else(|| t("there is no picture to mark up"))?;
    m.editor.undo();
    Ok(history(m))
}

#[tauri::command]
pub fn markup_redo(app: AppHandle) -> Result<History, String> {
    let es = st(&app);
    let mut guard = es.markup.lock().unwrap();
    let m = guard
        .as_mut()
        .ok_or_else(|| t("there is no picture to mark up"))?;
    m.editor.redo();
    Ok(history(m))
}

/// Burn the markup in and save a copy next to the original, or copy it to the clipboard.
#[tauri::command]
pub async fn markup_finish(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    action: String,
) -> Result<(), String> {
    let (rendered, path) = {
        let es = st(&app);
        let guard = es.markup.lock().unwrap();
        let m = guard
            .as_ref()
            .ok_or_else(|| t("there is no picture to mark up"))?;
        (m.editor.document().render(&m.base), m.path.clone())
    };
    let settings = state.settings_clone();
    match action.as_str() {
        "copy" => {
            snapeye_output::copy_to_clipboard(&rendered).map_err(|e| e.to_string())?;
            toast_with(&app, &t("Markup copied"), &t("Paste it anywhere"), "image");
        }
        "save" => {
            let dir = snapeye_output::target_dir(&settings).map_err(|e| e.to_string())?;
            let saved = snapeye_output::save_edited(
                path.as_deref(),
                &dir,
                " markup",
                &rendered,
                settings.image_format,
            )
            .map_err(|e| e.to_string())?;
            toast(
                &app,
                Toast::image(
                    &t("Markup saved"),
                    saved.display().to_string(),
                    Some(saved.display().to_string()),
                    thumbnail(&rendered),
                ),
            );
        }
        other => return Err(format!("unknown action {other}")),
    }
    *st(&app).markup.lock().unwrap() = None;
    close_window(&app, "markup");
    Ok(())
}

// ---------------------------------------------------------------- trim commands

#[tauri::command]
pub fn trim_state(app: AppHandle) -> Result<serde_json::Value, String> {
    let path = st(&app)
        .trimming
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| t("there is no recording to trim"))?;
    // The page plays the file through the asset protocol, which may serve only what we allow.
    app.asset_protocol_scope()
        .allow_file(&path)
        .map_err(|e| e.to_string())?;
    let info = cached_info(&path)?;
    Ok(serde_json::json!({
        "path": path.display().to_string(),
        "name": path.file_name().map(|n| n.to_string_lossy().into_owned()),
        "duration_us": info.duration_us,
        "fps_num": info.fps_num,
        "fps_den": info.fps_den,
        "keyframes_us": info.keyframes_us,
        "width": info.width,
        "height": info.height,
        "audio_tracks": info.audio_tracks,
    }))
}

fn method_name(m: Method) -> &'static str {
    match m {
        Method::Copy => "copy",
        Method::Reencode => "reencode",
    }
}

/// How the cut would be made, for the hint under the timeline.
#[tauri::command]
pub fn trim_plan(app: AppHandle, start_us: u64, end_us: u64) -> Result<serde_json::Value, String> {
    let path = st(&app)
        .trimming
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| t("there is no recording to trim"))?;
    let info = cached_info(&path)?;
    let p = plan(&info, TrimRequest { start_us, end_us }).map_err(|e| e.to_string())?;
    crate::app::log_line(&format!(
        "trim plan: asked {start_us}..{end_us} us of {} us, will cut {}..{} us ({})",
        info.duration_us,
        p.start_us,
        p.end_us,
        method_name(p.method)
    ));
    Ok(serde_json::json!({
        "method": method_name(p.method),
        "start_us": p.start_us,
        "end_us": p.end_us,
        "length_us": p.duration_us(),
    }))
}

static INFO: Mutex<Option<(PathBuf, snapeye_core::trim::VideoInfo)>> = Mutex::new(None);

fn cached_info(path: &Path) -> Result<snapeye_core::trim::VideoInfo, String> {
    let mut g = INFO.lock().unwrap();
    if let Some((p, i)) = g.as_ref() {
        if p == path {
            return Ok(i.clone());
        }
    }
    let info = snapeye_platform::inspect_video(path).map_err(|e| e.to_string())?;
    *g = Some((path.to_path_buf(), info.clone()));
    Ok(info)
}

/// Make the trimmed copy next to the original.
#[tauri::command]
pub async fn trim_apply(
    app: AppHandle,
    start_us: u64,
    end_us: u64,
) -> Result<serde_json::Value, String> {
    let path = st(&app)
        .trimming
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| t("there is no recording to trim"))?;
    let job = tauri::async_runtime::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let info = cached_info(&path)?;
        let p = plan(&info, TrimRequest { start_us, end_us }).map_err(|e| e.to_string())?;
        if p.duration_us() < 250_000.min(info.duration_us) {
            return Err(tf(
                "the clip would be only {1} s long; set where it starts and ends first",
                &[&format!("{:.2}", p.duration_us() as f64 / 1e6)],
            ));
        }
        crate::app::log_line(&format!(
            "trim apply: asked {start_us}..{end_us} us of {} us, cutting {}..{} us ({})",
            info.duration_us,
            p.start_us,
            p.end_us,
            method_name(p.method)
        ));
        let dir = path.parent().map(PathBuf::from).unwrap_or_default();
        let name = snapeye_core::trim::trimmed_name(
            &path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            |n| dir.join(n).exists(),
        );
        let out = dir.join(name);
        let started = std::time::Instant::now();
        snapeye_platform::trim_video(&path, &out, &p).map_err(|e| e.to_string())?;
        Ok(serde_json::json!({
            "method": method_name(p.method),
            "path": out.display().to_string(),
            "length_us": p.duration_us(),
            "seconds": started.elapsed().as_secs_f64(),
        }))
    });
    let result = job.await.map_err(|e| e.to_string())??;
    if let Some(p) = result["path"].as_str() {
        remember_video(&app, PathBuf::from(p));
    }
    Ok(result)
}

/// Save the pictures at these moments of the recording being trimmed as full-size stills next to it,
/// numbered in order (`Clip frame 01.png`, ...). Returns where each went.
#[tauri::command]
pub async fn frames_save(app: AppHandle, times_us: Vec<u64>) -> Result<serde_json::Value, String> {
    let path = st(&app)
        .trimming
        .lock()
        .unwrap()
        .clone()
        .ok_or("there is no recording to take pictures from")?;
    if times_us.is_empty() {
        return Err("mark at least one moment first".into());
    }
    let job = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<String>, String> {
        let info = cached_info(&path)?;
        let dir = path.parent().map(PathBuf::from).unwrap_or_default();
        let stem = path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut times: Vec<u64> = times_us
            .iter()
            .map(|t| snapeye_core::trim::still_frame(&info, *t).1)
            .collect();
        times.sort_unstable();
        times.dedup();
        let names = snapeye_core::trim::still_names(&stem, times.len(), |n| dir.join(n).exists());
        let mut saved = Vec::new();
        for (t, name) in times.iter().zip(names) {
            let frame = snapeye_platform::extract_frame(&path, *t).map_err(|e| e.to_string())?;
            let png = snapeye_output::encode(&frame, snapeye_core::settings::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            let out = dir.join(name);
            std::fs::write(&out, png).map_err(|e| e.to_string())?;
            crate::app::log_line(&format!(
                "trim still: {} at {t} us ({}x{})",
                out.display(),
                frame.width,
                frame.height
            ));
            saved.push(out.display().to_string());
        }
        Ok(saved)
    });
    let saved = job.await.map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "paths": saved }))
}

/// Open the markup window on a still saved next to the recording being trimmed.
#[tauri::command]
pub fn still_markup(app: AppHandle, path: String) -> Result<(), String> {
    let video = st(&app)
        .trimming
        .lock()
        .unwrap()
        .clone()
        .ok_or("there is no recording")?;
    let p = PathBuf::from(&path);
    if p.parent() != video.parent() || p.extension().is_none_or(|e| e != "png") || !p.is_file() {
        return Err("that is not a picture saved from this recording".into());
    }
    let frame = snapeye_output::load_image(&p).map_err(|e| e.to_string())?;
    open_markup(&app, frame, Some(p));
    Ok(())
}

#[tauri::command]
pub async fn markup_open_last(app: AppHandle) {
    open_markup_last(&app);
}

#[tauri::command]
pub async fn trim_open_last(app: AppHandle) {
    open_trim_last(&app);
}
