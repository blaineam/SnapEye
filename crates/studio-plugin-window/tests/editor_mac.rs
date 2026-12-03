//! macOS: opens the test plug-in's editor in a real NSWindow. AppKit needs the main thread, so this
//! test has its own `main` (no test harness).
#![allow(clippy::needless_return)]

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
#[path = "../../studio-vst3/tests/common/mod.rs"]
mod common;

#[cfg(target_os = "macos")]
fn main() {
    use std::sync::Arc;
    use std::time::Duration;

    use common::*;
    if !studio_plugin_window::gui_available() {
        // a headless runner: say so, and only fail where a GUI session is promised
        println!("SKIP: no window server in this session");
        assert!(
            std::env::var_os("STUDIO_REQUIRE_GUI").is_none(),
            "STUDIO_REQUIRE_GUI is set but there is no window server"
        );
        return;
    }
    use studio_plugin_window::EditorWindow;
    use studio_vst3::scan::parse_class_id;
    use studio_vst3::{Instance, Module};

    let module = Arc::new(Module::load(&plugin_binary()).unwrap());
    let mut p = Instance::new(module, &parse_class_id(&gain()).unwrap(), 48_000, 256).unwrap();
    let w = EditorWindow::create("Studio test editor", 100, 100).unwrap();
    let (pw, ph) = p.open_editor(w.handle()).unwrap();
    assert_eq!((pw, ph), (320, 200));
    w.resize_client(pw, ph);
    w.pump(Duration::from_millis(200));
    assert_eq!(
        w.client_size(),
        (320, 200),
        "the window is the plug-in's size"
    );
    assert_eq!(
        w.child_size(),
        Some((320, 200)),
        "the plug-in made its view"
    );
    assert!(w.child_has_painted_layer(), "and it has a painted layer");
    w.invalidate();
    w.pump(Duration::from_millis(100));
    p.set_param(3, 1.0);
    let (rw, rh) = p
        .take_resize_request()
        .expect("the editor asked for a size");
    assert_eq!((rw, rh), (480, 300));
    w.resize_client(rw, rh);
    p.editor_resized(rw, rh);
    w.pump(Duration::from_millis(100));
    assert_eq!(w.client_size(), (480, 300));
    p.close_editor();
    w.pump(Duration::from_millis(100));
    assert_eq!(w.child_size(), None, "the view is gone");
    println!("PASS: editor window on macOS");
}
