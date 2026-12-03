//! macOS: opens Apple's AUDelay view in a real window and checks it has a size. AppKit needs the
//! main thread, so this test has its own `main` (no test harness).

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use std::time::Duration;

    use studio_au::AuHost;
    if !studio_plugin_window::gui_available() {
        // a headless runner: say so, and only fail where a GUI session is promised
        println!("SKIP: no window server in this session");
        assert!(
            std::env::var_os("STUDIO_REQUIRE_GUI").is_none(),
            "STUDIO_REQUIRE_GUI is set but there is no window server"
        );
        return;
    }
    use studio_audio::plugin::{ChainSpec, PluginHost, SlotSpec};
    use studio_plugin_window::EditorWindow;

    let mut h = AuHost::new();
    let id = h
        .scan()
        .into_iter()
        .find(|p| p.name == "AUDelay")
        .expect("AUDelay")
        .id;
    let mut chain = studio_audio::plugin::Chain::build(
        &ChainSpec {
            slots: vec![SlotSpec {
                plugin: id,
                bypass: false,
                state: None,
            }],
        },
        &mut h,
        48_000,
    );
    assert!(chain.problems().is_empty());
    let w = EditorWindow::create("AUDelay", 100, 100).unwrap();
    let (pw, ph) = chain.open_editor(0, w.handle()).unwrap();
    assert!(pw > 50 && ph > 50, "the view has a size: {pw} x {ph}");
    w.resize_client(pw, ph);
    w.pump(Duration::from_millis(300));
    let child = w.child_size().expect("the view is in the window");
    assert!(child.0 > 50 && child.1 > 50, "{child:?}");
    chain.close_editor(0);
    w.pump(Duration::from_millis(100));
    assert_eq!(w.child_size(), None, "the view is gone");
    println!("PASS: AUDelay view {pw} x {ph}");
}
