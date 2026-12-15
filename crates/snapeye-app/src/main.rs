//! SnapEye, the tray app: invisible until you need it. The command-line tool (`snapeye-cli`)
//! shares the same engine.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(any(windows, target_os = "linux"))]
mod app;
#[cfg(any(windows, target_os = "linux"))]
mod edit;
#[cfg(any(windows, target_os = "linux", test))]
mod i18n;
#[cfg(windows)]
mod install;
#[cfg(target_os = "linux")]
#[path = "install_linux.rs"]
mod install;
#[cfg(any(windows, target_os = "linux"))]
mod pick;
#[cfg(any(windows, target_os = "linux"))]
mod plan;
#[cfg(windows)]
mod quick_vcam;
#[cfg(any(windows, target_os = "linux"))]
mod studio;

#[cfg(any(windows, target_os = "linux"))]
fn main() {
    app::run();
}

#[cfg(not(any(windows, target_os = "linux")))]
fn main() {
    eprintln!("The SnapEye app is not available on this system yet. Use `snapeye-cli`.");
    std::process::exit(2);
}
