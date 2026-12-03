//! SnapEye, the tray app: invisible until you need it. The command-line tool (`snapeye-cli`)
//! shares the same engine.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod edit;
#[cfg(windows)]
mod install;

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The SnapEye app is Windows-only for now. Use `snapeye-cli` on this system.");
    std::process::exit(2);
}
