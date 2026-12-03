//! The graphics smoke test as CI uses it: every adapter on the machine, each tried in its own
//! process, printed (a crashing driver shows up as CRASHED here instead of killing a test run).

#[test]
fn every_adapter_is_listed_and_the_smoke_run_itself_never_fails() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_studio-gpu-smoke"))
        .output()
        .expect("the smoke binary runs");
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    eprintln!("{text}");
    assert!(out.status.success(), "{text}");
    let listed = studio_video::gpu::list_adapters();
    assert!(
        text.starts_with(&format!("{} adapters", listed.len())),
        "{text}"
    );
    for (i, name, _, _) in &listed {
        assert!(text.contains(&format!("adapter {i}: {name}")), "{text}");
    }
}
