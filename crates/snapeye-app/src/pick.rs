//! The system's own "open a file" window for Studio: a logo, a video, a deck, a plugin. Windows
//! uses the Common Item Dialog, Linux GTK's native chooser (which goes through the desktop portal
//! inside a sandbox). The page keeps a path box too, so a file can always be typed.
//!
//! For tests there is a hook: when `SNAPEYE_PICK_FILE` is set, the command answers with its value
//! (paths separated by `;`, empty meaning the person cancelled) and opens no window.

use tauri::{AppHandle, WebviewWindow};

/// Which files a kind of pick offers: (label, extensions without the dot).
fn filters(kind: &str) -> Result<(&'static str, &'static [&'static str]), String> {
    Ok(match kind {
        "image" => ("Pictures (PNG, SVG, WebP)", &["png", "svg", "webp"]),
        "media" => (
            "Video and sound",
            &[
                "mp4", "mov", "m4v", "mkv", "webm", "avi", "mp3", "wav", "m4a", "aac", "flac",
            ],
        ),
        "deck" => (
            "Slides and songs",
            &[
                "pdf",
                "pptx",
                "pro",
                "pro6",
                "pro7",
                "probundle",
                "proplaylist",
            ],
        ),
        "plugin" => ("Audio plug-ins (VST3)", &["vst3"]),
        other => return Err(format!("'{other}' is not something Studio can ask for")),
    })
}

/// What the test hook (`SNAPEYE_PICK_FILE`) answers: its paths, or none for a cancel.
fn hook_answer(fixed: &str) -> Vec<String> {
    fixed
        .split(';')
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect()
}

/// Ask for a file (or several). An empty list means the person cancelled.
#[tauri::command]
pub async fn studio_pick_file(
    app: AppHandle,
    window: WebviewWindow,
    kind: String,
    multiple: bool,
) -> Result<Vec<String>, String> {
    let (label, exts) = filters(&kind)?;
    if let Ok(fixed) = std::env::var("SNAPEYE_PICK_FILE") {
        return Ok(hook_answer(&fixed));
    }
    let _ = &app;
    #[cfg(windows)]
    {
        let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
        tauri::async_runtime::spawn_blocking(move || windows_dialog(hwnd, label, exts, multiple))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(target_os = "linux")]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        window
            .run_on_main_thread(move || {
                let _ = tx.send(linux_dialog(label, exts, multiple));
            })
            .map_err(|e| e.to_string())?;
        tauri::async_runtime::spawn_blocking(move || rx.recv().map_err(|e| e.to_string())?)
            .await
            .map_err(|e| e.to_string())?
    }
}

#[cfg(windows)]
fn windows_dialog(
    hwnd: isize,
    label: &'static str,
    exts: &'static [&'static str],
    multiple: bool,
) -> Result<Vec<String>, String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM,
        FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
    };
    let fail = |e: windows::core::Error| format!("The file window could not open: {e}");
    // SAFETY: ordinary use of the shell's file dialog on a thread that owns its COM apartment.
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let owns = init.is_ok();
        let result = (|| -> Result<Vec<String>, String> {
            if init.is_err() && init != RPC_E_CHANGED_MODE {
                return Err(format!("The file window could not open: {init:?}"));
            }
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
            let name = HSTRING::from(label);
            let spec = HSTRING::from(
                exts.iter()
                    .map(|e| format!("*.{e}"))
                    .collect::<Vec<_>>()
                    .join(";"),
            );
            let filter = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()),
                pszSpec: PCWSTR(spec.as_ptr()),
            }];
            dialog.SetFileTypes(&filter).map_err(fail)?;
            let mut opts = dialog.GetOptions().map_err(fail)?;
            opts |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
            if multiple {
                opts |= FOS_ALLOWMULTISELECT;
            }
            dialog.SetOptions(opts).map_err(fail)?;
            // Cancelling is an error code from Show; it means "no file", not a failure.
            if dialog.Show(Some(HWND(hwnd as _))).is_err() {
                return Ok(vec![]);
            }
            let items = dialog.GetResults().map_err(fail)?;
            let mut out = Vec::new();
            for i in 0..items.GetCount().map_err(fail)? {
                let item = items.GetItemAt(i).map_err(fail)?;
                let p = item.GetDisplayName(SIGDN_FILESYSPATH).map_err(fail)?;
                out.push(p.to_string().map_err(|e| e.to_string())?);
                CoTaskMemFree(Some(p.0 as *const _));
            }
            Ok(out)
        })();
        if owns {
            CoUninitialize();
        }
        result
    }
}

#[cfg(target_os = "linux")]
fn linux_dialog(
    label: &'static str,
    exts: &'static [&'static str],
    multiple: bool,
) -> Result<Vec<String>, String> {
    use gtk::prelude::*;
    let dialog = gtk::FileChooserNative::new(
        Some("Choose a file"),
        None::<&gtk::Window>,
        gtk::FileChooserAction::Open,
        Some("Choose"),
        Some("Cancel"),
    );
    dialog.set_select_multiple(multiple);
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(label));
    for e in exts {
        filter.add_pattern(&format!("*.{e}"));
        filter.add_pattern(&format!("*.{}", e.to_uppercase()));
    }
    dialog.add_filter(filter);
    let answer = dialog.run();
    let out = if answer == gtk::ResponseType::Accept {
        dialog
            .filenames()
            .into_iter()
            .filter_map(|p| p.to_str().map(String::from))
            .collect()
    } else {
        vec![]
    };
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::filters;

    #[test]
    fn each_kind_offers_its_own_files_and_an_unknown_kind_is_refused() {
        assert!(filters("image").unwrap().1.contains(&"png"));
        assert!(filters("media").unwrap().1.contains(&"mp4"));
        assert!(filters("deck").unwrap().1.contains(&"pdf"));
        assert_eq!(filters("plugin").unwrap().1, ["vst3"]);
        assert!(filters("secrets").unwrap_err().contains("not something"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_the_page_asks_for_has_filters_and_others_are_refused_in_words() {
        for kind in ["image", "media", "deck", "plugin"] {
            let (label, exts) = filters(kind).expect(kind);
            assert!(!label.is_empty() && !exts.is_empty(), "{kind}");
        }
        let e = filters("secrets").unwrap_err();
        assert!(e.contains("not something Studio can ask for"), "{e}");
        assert!(filters("deck").unwrap().1.contains(&"pptx"));
    }

    #[test]
    fn the_test_hook_answers_with_its_paths_or_a_cancel() {
        assert!(hook_answer("").is_empty(), "empty means cancelled");
        assert_eq!(hook_answer("a.png;b.png"), vec!["a.png", "b.png"]);
        assert_eq!(hook_answer(";;c.mp4;"), vec!["c.mp4"]);
    }
}
