//! Opens the test plug-in's editor under X (CI runs this under Xvfb): the X window exists with the
//! size the plug-in asked for, the plug-in's child window is in it and painted (red), the window
//! follows a resize request, and the view is gone after closing.
#![cfg(all(unix, not(target_os = "macos")))]

#[path = "../../studio-vst3/tests/common/mod.rs"]
mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use studio_plugin_window::EditorWindow;
use studio_vst3::scan::parse_class_id;
use studio_vst3::{Instance, Module};

#[test]
fn the_editor_is_sized_and_painted_in_a_real_x_window() {
    if std::env::var_os("DISPLAY").is_none() {
        eprintln!("no DISPLAY: run under xvfb-run");
        assert!(
            std::env::var_os("STUDIO_REQUIRE_X11").is_none(),
            "STUDIO_REQUIRE_X11 is set but there is no display"
        );
        return;
    }
    let module = Arc::new(Module::load(&plugin_binary()).unwrap());
    let mut p = Instance::new(module, &parse_class_id(&gain()).unwrap(), 48_000, 256).unwrap();
    let w = EditorWindow::create("Studio test editor", 100, 100).unwrap();
    let (pw, ph) = p.open_editor(w.handle()).unwrap();
    assert_eq!((pw, ph), (320, 200));
    w.resize_client(pw, ph);
    w.pump(Duration::from_millis(300));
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
    assert_eq!(
        w.child_pixel(10, 10),
        Some(0x00FF_0000),
        "and it is painted red"
    );
    w.invalidate();
    w.pump(Duration::from_millis(100));
    assert_eq!(
        w.child_pixel(300, 190),
        Some(0x00FF_0000),
        "still painted after a repaint"
    );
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
}
