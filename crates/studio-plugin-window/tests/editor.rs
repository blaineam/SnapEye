//! Opens the test plug-in's editor in a real window: the window is the size the plug-in asks for,
//! the plug-in's own child window is created and painted, and a repaint request is painted again.
#![cfg(windows)]

#[path = "../../studio-vst3/tests/common/mod.rs"]
mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use studio_plugin_window::EditorWindow;
use studio_vst3::scan::parse_class_id;
use studio_vst3::{Instance, Module};

const PAINTS: u32 = 2;

#[test]
fn the_editor_is_sized_painted_and_repainted_in_a_real_window() {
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
    let first = p.param(PAINTS).unwrap();
    assert!(first >= 1.0, "the view painted at least once: {first}");
    w.invalidate();
    w.pump(Duration::from_millis(300));
    assert!(
        p.param(PAINTS).unwrap() > first,
        "and painted again on request"
    );
    // the plug-in asks for a bigger editor: the window follows, and the plug-in is told
    p.set_param(3, 1.0);
    let (rw, rh) = p
        .take_resize_request()
        .expect("the editor asked for a size");
    assert_eq!((rw, rh), (480, 300));
    w.resize_client(rw, rh);
    p.editor_resized(rw, rh);
    w.pump(Duration::from_millis(100));
    assert_eq!(w.client_size(), (480, 300));
    assert_eq!(p.param(4), Some(480.0));
    p.close_editor();
    w.pump(Duration::from_millis(50));
    assert_eq!(w.child_size(), None, "the view is gone");
}
