//! Installing and uninstalling the single-file app, per user, with no administrator prompt.
//!
//! `SnapEye.exe --install` copies itself (and the command-line tool, if it sits beside it) into
//! `%LOCALAPPDATA%\Programs\SnapEye`, adds a Start menu shortcut, an entry in Settings > Apps, the
//! folder on the user's PATH, and a "start with Windows" entry, then runs the installed copy.
//! `--uninstall` removes every one of those and finally the folder itself.

use crate::i18n::{t, tf};
use snapeye_platform::envpath;
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use windows::{
    core::{w, Interface, HSTRING, PCWSTR},
    Win32::{
        Foundation::{LPARAM, WPARAM},
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
                COINIT_APARTMENTTHREADED,
            },
            Registry::{
                RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
                HKEY_CURRENT_USER, REG_DWORD, REG_EXPAND_SZ, REG_SZ, RRF_NOEXPAND,
                RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
            },
        },
        UI::{
            Shell::{IShellLinkW, ShellLink},
            WindowsAndMessaging::{
                SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
            },
        },
    },
};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SnapEye";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED: u32 = 0x0000_0008;

pub fn install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"));
    base.join("Programs").join("SnapEye")
}

fn start_menu_link() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default();
    base.join(r"Microsoft\Windows\Start Menu\Programs")
        .join("SnapEye.lnk")
}

fn studio_link() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default();
    base.join(r"Microsoft\Windows\Start Menu\Programs")
        .join("SnapEye Studio.lnk")
}

fn ok(code: windows::Win32::Foundation::WIN32_ERROR) -> Result<(), String> {
    if code.0 == 0 {
        Ok(())
    } else {
        Err(tf("Windows error {1}", &[&code.0.to_string()]))
    }
}

fn set_string(
    subkey: &str,
    name: &str,
    value: &str,
    kind: windows::Win32::System::Registry::REG_VALUE_TYPE,
) -> Result<(), String> {
    let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the buffer is valid for its stated length for the call.
    ok(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            &HSTRING::from(name),
            kind.0,
            Some(wide.as_ptr().cast()),
            (wide.len() * 2) as u32,
        )
    })
}

fn set_dword(subkey: &str, name: &str, value: u32) -> Result<(), String> {
    // SAFETY: a 4-byte value for a DWORD.
    ok(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            &HSTRING::from(name),
            REG_DWORD.0,
            Some((&value as *const u32).cast()),
            4,
        )
    })
}

fn get_string(subkey: &str, name: &str) -> Option<String> {
    let mut size = 0u32;
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    // SAFETY: first call asks for the size, second fills a buffer of that size.
    unsafe {
        if RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            &HSTRING::from(name),
            flags,
            None,
            None,
            Some(&mut size),
        )
        .0 != 0
        {
            return None;
        }
        let mut buf = vec![0u16; size as usize / 2 + 1];
        if RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            &HSTRING::from(name),
            flags,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .0 != 0
        {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

fn delete_value(subkey: &str, name: &str) {
    // SAFETY: deleting a value that may not exist is harmless.
    unsafe {
        let _ = RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            &HSTRING::from(name),
        );
    }
}

/// Start with Windows (or stop doing so) for the copy of the app at `exe`.
pub fn set_login_start(exe: &Path, on: bool) -> Result<(), String> {
    if on {
        set_string(
            RUN_KEY,
            "SnapEye",
            &format!("\"{}\" --background", exe.display()),
            REG_SZ,
        )
    } else {
        delete_value(RUN_KEY, "SnapEye");
        Ok(())
    }
}

/// Open Studio when signing in to Windows (instead of the tray alone).
pub fn set_studio_login(exe: &Path, on: bool) -> Result<(), String> {
    if on {
        set_string(
            RUN_KEY,
            "SnapEyeStudio",
            &format!("\"{}\" --studio", exe.display()),
            REG_SZ,
        )
    } else {
        delete_value(RUN_KEY, "SnapEyeStudio");
        Ok(())
    }
}

pub fn studio_login_enabled() -> bool {
    get_string(RUN_KEY, "SnapEyeStudio").is_some()
}

pub fn login_start_enabled() -> bool {
    get_string(RUN_KEY, "SnapEye").is_some()
}

fn tell_windows_the_environment_changed() {
    // SAFETY: broadcast of a documented message with a static string.
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("Environment").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            3000,
            None,
        );
    }
}

fn make_shortcut(link: &Path, target: &Path, args: &str, description: &str) -> Result<(), String> {
    // SAFETY: ordinary COM use of the shell's link object.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        shell
            .SetPath(&HSTRING::from(target.as_os_str()))
            .map_err(|e| e.to_string())?;
        shell
            .SetDescription(&HSTRING::from(description))
            .map_err(|e| e.to_string())?;
        shell
            .SetArguments(&HSTRING::from(args))
            .map_err(|e| e.to_string())?;
        if let Some(dir) = target.parent() {
            shell
                .SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
                .map_err(|e| e.to_string())?;
        }
        if let Some(parent) = link.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let file: IPersistFile = shell.cast().map_err(|e| e.to_string())?;
        file.Save(&HSTRING::from(link.as_os_str()), true)
            .map_err(|e| e.to_string())
    }
}

/// The Media Foundation source Windows loads for the virtual camera (`studio-vcam-mf`).
const CAMERA_DLL: &str = "studio_vcam_mf.dll";

pub fn install(quiet: bool) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = install_dir();
    std::fs::create_dir_all(&dir).map_err(|e| {
        tf(
            "could not create {1}: {2}",
            &[&dir.display().to_string(), &e.to_string()],
        )
    })?;
    let target = dir.join("SnapEye.exe");
    if me != target {
        // A running copy can't be overwritten; ask it to quit first (an upgrade).
        stop_other_copies();
        std::thread::sleep(std::time::Duration::from_millis(600));
        std::fs::copy(&me, &target)
            .map_err(|e| tf("could not copy the app: {1}", &[&e.to_string()]))?;
    }
    // The command-line tool, if it came along.
    let has_cli = match me.parent().map(|p| p.join("snapeye-cli.exe")) {
        Some(cli) if cli.exists() => {
            std::fs::copy(&cli, dir.join("snapeye-cli.exe")).map_err(|e| {
                tf(
                    "could not copy the command-line tool: {1}",
                    &[&e.to_string()],
                )
            })?;
            true
        }
        _ => dir.join("snapeye-cli.exe").exists(),
    };
    // The licences travel with the program.
    for name in ["LICENSE", "THIRD-PARTY-NOTICES.txt"] {
        let found = me.parent().map(|p| p.join(name));
        if let Some(from) = found.filter(|f| f.is_file() && *f != dir.join(name)) {
            let _ = std::fs::copy(&from, dir.join(name));
        }
    }
    // The virtual camera's component, if it came along. Windows may still have the old one loaded (a
    // meeting app is showing the camera): a loaded file can't be written over, but it can be renamed.
    if let Some(dll) = me.parent().map(|p| p.join(CAMERA_DLL)) {
        let (to, old) = (dir.join(CAMERA_DLL), dir.join(format!("{CAMERA_DLL}.old")));
        let _ = std::fs::remove_file(&old);
        if dll.exists() && dll != to {
            std::fs::copy(&dll, &to)
                .or_else(|_| {
                    std::fs::rename(&to, &old)?;
                    std::fs::copy(&dll, &to)
                })
                .map_err(|e| tf("could not copy the app: {1}", &[&e.to_string()]))?;
        }
    }

    let version = env!("CARGO_PKG_VERSION");
    let q = format!("\"{}\" --uninstall", target.display());
    set_string(UNINSTALL_KEY, "DisplayName", "SnapEye", REG_SZ)?;
    set_string(UNINSTALL_KEY, "DisplayVersion", version, REG_SZ)?;
    set_string(UNINSTALL_KEY, "Publisher", "Blaine Miller", REG_SZ)?;
    set_string(
        UNINSTALL_KEY,
        "InstallLocation",
        &dir.display().to_string(),
        REG_SZ,
    )?;
    set_string(
        UNINSTALL_KEY,
        "DisplayIcon",
        &target.display().to_string(),
        REG_SZ,
    )?;
    set_string(UNINSTALL_KEY, "UninstallString", &q, REG_SZ)?;
    set_string(
        UNINSTALL_KEY,
        "QuietUninstallString",
        &format!("{q} --quiet"),
        REG_SZ,
    )?;
    set_dword(UNINSTALL_KEY, "NoModify", 1)?;
    set_dword(UNINSTALL_KEY, "NoRepair", 1)?;

    make_shortcut(
        &start_menu_link(),
        &target,
        "",
        &t("SnapEye: screenshots and screen recording"),
    )?;
    make_shortcut(
        &studio_link(),
        &target,
        "--studio",
        &t("SnapEye Studio: switch cameras, mix sound, stream and record"),
    )?;
    set_login_start(&target, true)?;
    if has_cli {
        let current = get_string("Environment", "Path").unwrap_or_default();
        set_string(
            "Environment",
            "Path",
            &envpath::add(&current, &dir.display().to_string()),
            REG_EXPAND_SZ,
        )?;
        tell_windows_the_environment_changed();
    }
    if !quiet {
        let _ = Command::new(&target)
            .arg("--show-settings")
            .creation_flags(DETACHED)
            .spawn();
    }
    Ok(dir)
}

/// Quit every other running SnapEye (not this process).
fn stop_other_copies() {
    let me = std::process::id();
    let _ = Command::new("taskkill")
        .args(["/IM", "SnapEye.exe", "/F", "/FI", &format!("PID ne {me}")])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

pub fn uninstall(keep_data: bool) -> Result<(), String> {
    stop_other_copies();
    set_login_start(Path::new(""), false)?;
    // SAFETY: deleting our own key tree.
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(UNINSTALL_KEY));
    }
    let _ = std::fs::remove_file(start_menu_link());
    let _ = std::fs::remove_file(studio_link());
    delete_value(RUN_KEY, "SnapEyeStudio");
    let dir = install_dir();
    let current = get_string("Environment", "Path").unwrap_or_default();
    if envpath::contains(&current, &dir.display().to_string()) {
        set_string(
            "Environment",
            "Path",
            &envpath::remove(&current, &dir.display().to_string()),
            REG_EXPAND_SZ,
        )?;
        tell_windows_the_environment_changed();
    }
    if !keep_data {
        if let Some(settings) = snapeye_output::settings_path()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
        {
            let _ = std::fs::remove_dir_all(settings);
        }
    }
    // An exe can't delete itself while it runs: a hidden shell removes the folder a moment after we exit.
    // The command line is passed as written, because cmd has its own rules about quotes.
    let _ = Command::new("cmd")
        .raw_arg(format!(
            "/C ping 127.0.0.1 -n 3 >nul & rmdir /s /q \"{}\"",
            dir.display()
        ))
        // Not inside the folder it is about to delete, or the folder could not be removed.
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let _ = PCWSTR::null();
    Ok(())
}
