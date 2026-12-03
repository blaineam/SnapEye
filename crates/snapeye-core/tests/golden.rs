//! Golden values shared with the Swift macOS app (`apple/macOS`): both sides assert against the
//! same file, so the ported naming, hotkey, audio and settings code cannot drift apart.
//! Regenerate the settings part with `UPDATE_GOLDEN=1 cargo test -p snapeye-core --test golden`.

use serde_json::{json, Value};
use snapeye_core::{
    audio,
    hotkey::Hotkey,
    naming::{file_name, Stamp},
    Settings,
};
use std::path::PathBuf;

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../apple/macOS/Tests/SnapEyeMacCoreTests/Golden/core.json")
}

fn r6(v: &[f32]) -> Vec<f64> {
    v.iter()
        .map(|x| (f64::from(*x) * 1e6).round() / 1e6)
        .collect()
}

fn compute() -> Value {
    let stamp = Stamp {
        year: 2026,
        month: 12,
        day: 2,
        hour: 14,
        minute: 3,
        second: 9,
    };
    let clip: Vec<f32> = [0.0f32, 0.5, 0.9, 1.0, -1.0, 2.0, -2.0, 0.95]
        .iter()
        .map(|x| audio::soft_clip(*x))
        .collect();
    let pcm = audio::to_pcm16(&[0.0, 1.0, -1.0, 0.5, 2.0, -0.25]);
    let mix = audio::mix(&[0.5, 0.95, 0.1], &[0.5, 0.95]);
    let hotkeys: Vec<String> = ["ctrl+shift+4", "Alt+F9", "cmd+option+K", "Control+Shift+7"]
        .iter()
        .map(|s| s.parse::<Hotkey>().unwrap().to_string())
        .collect();
    json!({
        "file_name": file_name("SnapEye", stamp, "png"),
        "hotkeys": hotkeys,
        "soft_clip_in": [0.0, 0.5, 0.9, 1.0, -1.0, 2.0, -2.0, 0.95],
        "soft_clip": r6(&clip),
        "pcm16": pcm,
        "mix": r6(&mix),
        "capture_wait_ms_0": Settings::default().capture_wait().as_millis() as u64,
        "settings": serde_json::to_value(Settings::default()).unwrap(),
    })
}

#[test]
fn rust_matches_the_golden_file() {
    let now = compute();
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(
            golden_path(),
            serde_json::to_string_pretty(&now).unwrap() + "\n",
        )
        .unwrap();
    }
    let on_disk: Value =
        serde_json::from_str(&std::fs::read_to_string(golden_path()).unwrap()).unwrap();
    assert_eq!(
        on_disk, now,
        "golden file is stale; rerun with UPDATE_GOLDEN=1"
    );
}
