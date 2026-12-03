//! macOS: the plug-in's editor lives in a window of the worker process (a plug-in cannot be embedded
//! in another process's view). Opens the test plug-in's editor through the worker and checks the
//! window exists, its size, that it is painted, that it follows the plug-in's resize request, that
//! the host can hide, show and move it, and that it closes.
#![cfg(target_os = "macos")]

mod common;
use common::*;
use std::path::PathBuf;
use std::time::Duration;

use studio_audio::plugin::PluginInstance;
use studio_vst3::proto::OWN_WINDOW;
use studio_vst3::RemotePlugin;

fn worker() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_studio-vst3-worker"))
}

#[test]
fn an_editor_in_the_worker_has_its_own_window_that_follows_the_host() {
    if !studio_plugin_window::gui_available() {
        // a headless runner: say so, and only fail where a GUI session is promised
        eprintln!("SKIP: no window server in this session");
        assert!(
            std::env::var_os("STUDIO_REQUIRE_GUI").is_none(),
            "STUDIO_REQUIRE_GUI is set but there is no window server"
        );
        return;
    }
    let mut p = RemotePlugin::spawn(
        &worker(),
        &plugin_binary(),
        &gain(),
        48_000,
        Duration::from_secs(10),
    )
    .unwrap();
    assert_eq!(
        p.editor_window_info().map(|i| i.width),
        Some(0),
        "no window yet"
    );
    assert_eq!(p.open_editor(OWN_WINDOW).unwrap(), (320, 200));
    std::thread::sleep(Duration::from_millis(200));
    let i = p.editor_window_info().unwrap();
    assert!(i.visible, "{i:?}");
    assert_eq!((i.width, i.height), (320, 200), "{i:?}");
    assert_eq!(
        (i.child_width, i.child_height),
        (320, 200),
        "the plug-in's view is in it"
    );
    assert!(i.painted, "and it is painted");
    // the host hides, shows and moves it
    p.set_editor_window(false, 50, 600);
    assert!(!p.editor_window_info().unwrap().visible);
    p.set_editor_window(true, 50, 600);
    assert!(p.editor_window_info().unwrap().visible);
    // the plug-in asks for a bigger editor: the worker follows by itself
    p.set_param(3, 1.0).unwrap();
    let mut size = (0, 0);
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        let i = p.editor_window_info().unwrap();
        size = (i.width, i.height);
        if size == (480, 300) {
            break;
        }
    }
    assert_eq!(
        size,
        (480, 300),
        "the window followed the plug-in's resize request"
    );
    assert_eq!(p.param(4), Some(480.0), "and the plug-in was told");
    p.close_editor();
    let i = p.editor_window_info().unwrap();
    assert_eq!(
        (i.width, i.child_width),
        (0, 0),
        "the window is gone: {i:?}"
    );
}
