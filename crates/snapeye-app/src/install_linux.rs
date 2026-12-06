//! Installing the app for one user on Linux, with no administrator rights: the AppImage (or any
//! loose binary) copies itself to `~/.local/share/snapeye`, adds a menu entry, an icon and the
//! command-line tool on `~/.local/bin`. Distribution packages (deb, rpm, Flatpak, AUR) do not use
//! this; they put the same files where the package manager wants them.

use crate::i18n::tf;
use std::path::{Path, PathBuf};

const ICON: &[u8] = include_bytes!("../icons/128x128.png");

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn dir_from_env(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(fallback))
}

fn data_home() -> PathBuf {
    dir_from_env("XDG_DATA_HOME", ".local/share")
}

fn config_home() -> PathBuf {
    dir_from_env("XDG_CONFIG_HOME", ".config")
}

pub fn install_dir() -> PathBuf {
    data_home().join("snapeye")
}

fn menu_entry() -> PathBuf {
    data_home().join("applications/snapeye.desktop")
}

fn icon_file() -> PathBuf {
    data_home().join("icons/hicolor/128x128/apps/snapeye.png")
}

fn autostart_entry() -> PathBuf {
    config_home().join("autostart/snapeye.desktop")
}

fn cli_link() -> PathBuf {
    home().join(".local/bin/snapeye-cli")
}

/// The text of a freedesktop `.desktop` file for the app at `exe`.
pub fn desktop_entry(exe: &Path, background: bool) -> String {
    // Exec lines need spaces and a few characters escaped; quote the path.
    let quoted = format!(
        "\"{}\"",
        exe.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$")
            .replace('`', "\\`")
    );
    format!(
        "[Desktop Entry]\nType=Application\nName=SnapEye\nComment=Screenshots and screen recording\n\
         Exec={quoted}{}\nIcon=snapeye\nCategories=Utility;Graphics;\nTerminal=false\nStartupWMClass=SnapEye\n{}",
        if background { " --background" } else { "" },
        if background {
            "X-GNOME-Autostart-enabled=true\n"
        } else {
            ""
        }
    )
}

fn write(path: &Path, contents: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, contents).map_err(|e| format!("{}: {e}", path.display()))
}

/// Start with the desktop session (or stop doing so) for the copy of the app at `exe`.
pub fn set_login_start(exe: &Path, on: bool) -> Result<(), String> {
    if on {
        write(&autostart_entry(), desktop_entry(exe, true).as_bytes())
    } else {
        let _ = std::fs::remove_file(autostart_entry());
        Ok(())
    }
}

pub fn login_start_enabled() -> bool {
    autostart_entry().exists()
}

/// The program to copy: the AppImage file itself when running from one (its mount disappears
/// when it exits), otherwise this binary.
fn source_exe() -> Result<PathBuf, String> {
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .map_or_else(|| std::env::current_exe().map_err(|e| e.to_string()), Ok)
}

pub fn install(_quiet: bool) -> Result<PathBuf, String> {
    let me = source_exe()?;
    let dir = install_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dest = dir.join("SnapEye");
    if me != dest {
        let _ = std::fs::remove_file(&dest); // a running copy can't be overwritten, but can be unlinked
        std::fs::copy(&me, &dest).map_err(|e| {
            tf(
                "could not copy to {1}: {2}",
                &[&dest.display().to_string(), &e.to_string()],
            )
        })?;
    }
    if let Some(cli) = me
        .parent()
        .map(|p| p.join("snapeye-cli"))
        .filter(|p| p.is_file())
    {
        let to = dir.join("snapeye-cli");
        let _ = std::fs::remove_file(&to);
        std::fs::copy(&cli, &to).map_err(|e| e.to_string())?;
        let link = cli_link();
        if let Some(parent) = link.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&to, &link).map_err(|e| format!("{}: {e}", link.display()))?;
    }
    write(&icon_file(), ICON)?;
    write(&menu_entry(), desktop_entry(&dest, false).as_bytes())?;
    let _ = std::process::Command::new("update-desktop-database")
        .arg(data_home().join("applications"))
        .status();
    // Run the installed copy and let this one finish.
    let _ = std::process::Command::new(&dest)
        .arg("--background")
        .stdin(std::process::Stdio::null())
        .spawn();
    Ok(dir)
}

pub fn uninstall(keep_data: bool) -> Result<(), String> {
    let _ = set_login_start(Path::new(""), false);
    let _ = std::fs::remove_file(menu_entry());
    let _ = std::fs::remove_file(icon_file());
    let link = cli_link();
    if std::fs::read_link(&link).is_ok_and(|t| t.starts_with(install_dir())) {
        let _ = std::fs::remove_file(link);
    }
    let dir = install_dir();
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if !keep_data {
        if let Some(data) = snapeye_output::settings_path()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
        {
            let _ = std::fs::remove_dir_all(data);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entries_quote_the_program() {
        let e = desktop_entry(Path::new("/home/a b/SnapEye"), false);
        assert!(e.contains("Exec=\"/home/a b/SnapEye\"\n"));
        assert!(e.contains("Icon=snapeye"));
        assert!(!e.contains("Autostart"));
        let a = desktop_entry(Path::new("/x/SnapEye"), true);
        assert!(a.contains("Exec=\"/x/SnapEye\" --background"));
        assert!(a.contains("X-GNOME-Autostart-enabled=true"));
    }
}
