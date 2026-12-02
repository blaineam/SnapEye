fn main() {
    // The app is Windows-only for now; elsewhere this crate is an empty stub so the workspace
    // still builds everywhere. (Build scripts run on the host, so ask for the *target*.)
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        tauri_build::build();
    }
}
