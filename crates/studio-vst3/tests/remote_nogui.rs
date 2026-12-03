//! macOS without a window server (a headless runner): asking a worker for its own editor window is
//! a clean error, not a crash, and the plug-in keeps working. The absence is simulated with
//! `STUDIO_FORCE_NO_GUI`, which the worker inherits.
#![cfg(target_os = "macos")]

mod common;
use common::*;
use std::path::PathBuf;
use std::time::Duration;

use studio_audio::plugin::PluginInstance;
use studio_vst3::proto::OWN_WINDOW;
use studio_vst3::RemotePlugin;

#[test]
fn without_a_window_server_the_worker_refuses_cleanly_and_keeps_processing() {
    // SAFETY: this test binary has only this test, so nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("STUDIO_FORCE_NO_GUI", "1") };
    let worker = PathBuf::from(env!("CARGO_BIN_EXE_studio-vst3-worker"));
    let mut p = RemotePlugin::spawn(
        &worker,
        &plugin_binary(),
        &gain(),
        48_000,
        Duration::from_secs(10),
    )
    .unwrap();
    let e = p.open_editor(OWN_WINDOW).unwrap_err().to_string();
    assert!(e.contains("no display"), "{e}");
    assert!(p.failure().is_none(), "the worker is still alive");
    let mut b = vec![1.0f32; 64];
    p.process(&mut b).unwrap();
    assert!(b.iter().all(|x| x.is_finite()));
}
