fn main() {
    // The app runs on Windows and Linux; elsewhere this crate is an empty stub so the workspace
    // still builds everywhere. (Build scripts run on the host, so ask for the *target*.)
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("windows" | "linux")
    ) {
        tauri_build::build();
    }
}
