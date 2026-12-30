//! The person's chosen output size (Studio settings): 4K is a choice like any other, and nothing lowers it.
//! One test, because the choice is a process-wide setting.

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use studio_core::project::Project;
use studio_host::{handle, HostConfig, StudioState};

#[test]
fn a_chosen_output_size_is_the_canvas_and_the_streams_and_clearing_it_goes_back() {
    // No choice: the project's own canvas.
    let mut p = Project::new("x");
    studio_host::apply_env_overrides(&mut p);
    assert_eq!((p.canvas.width, p.canvas.height), (1920, 1080));

    // 4K is accepted as it is (3840 by 2160), for the program and for every destination.
    studio_host::set_canvas_override(3840, 2160);
    assert_eq!(studio_host::canvas_override(), Some((3840, 2160)));
    let mut p = Project::new("x");
    studio_host::apply_env_overrides(&mut p);
    assert_eq!((p.canvas.width, p.canvas.height), (3840, 2160));
    let mut d = studio_io::broadcast::DestSpec::new(
        "a",
        "A",
        studio_io::broadcast::DestKind::Rtmp,
        "rtmp://x/app",
    );
    d.width = 1920;
    d.height = 1080;
    d.video_kbps = 6000;
    let sent = studio_io::broadcast::with_size_override(d.clone());
    assert_eq!((sent.width, sent.height), (3840, 2160));
    assert_eq!(
        sent.video_kbps, 24_000,
        "the bitrate grows with the picture area: four times the pixels"
    );
    // A destination that already asked for more keeps it, and the rise stops at the cap.
    d.video_kbps = 20_000;
    assert_eq!(
        studio_io::broadcast::with_size_override(d.clone()).video_kbps,
        51_000
    );

    // 60 pictures a second is opt-in: nothing sets it, it raises a destination to 60 with half as much bitrate again, and clears.
    let mut d60 = studio_io::broadcast::DestSpec::new(
        "b",
        "B",
        studio_io::broadcast::DestKind::Rtmp,
        "rtmp://x/app",
    );
    d60.video_kbps = 4000;
    studio_host::set_canvas_override(0, 0);
    assert_eq!(
        studio_io::broadcast::with_size_override(d60.clone()).fps,
        30,
        "60 is never the default"
    );
    studio_host::set_program_fps(60);
    assert_eq!(studio_host::program_fps(), Some(60));
    let sent = studio_io::broadcast::with_size_override(d60.clone());
    assert_eq!((sent.fps, sent.video_kbps), (60, 6000));
    let mut p60 = Project::new("x");
    studio_host::apply_env_overrides(&mut p60);
    assert_eq!(p60.fps, studio_core::time::Fps::F60);
    studio_host::set_program_fps(30);
    assert_eq!(studio_host::program_fps(), None, "only 60 changes anything");
    assert_eq!(studio_io::broadcast::with_size_override(d60).fps, 30);
    let mut p30 = Project::new("x");
    studio_host::apply_env_overrides(&mut p30);
    assert_eq!(p30.fps, studio_core::time::Fps::F30);
    studio_host::set_canvas_override(3840, 2160);

    // A smaller choice is a choice too, and never raises a bitrate.
    studio_host::set_canvas_override(1280, 720);
    let sent = studio_io::broadcast::with_size_override(d);
    assert_eq!(
        (sent.width, sent.height, sent.video_kbps),
        (1280, 720, 20_000)
    );

    // Odd or out-of-range sizes: odd sides are made even, nonsense clears the choice.
    studio_host::set_canvas_override(3841, 2161);
    assert_eq!(studio_host::canvas_override(), Some((3840, 2160)));
    studio_host::set_canvas_override(0, 0);
    assert_eq!(studio_host::canvas_override(), None);
    studio_host::set_canvas_override(9000, 9000);
    assert_eq!(studio_host::canvas_override(), None);

    // And the engine, started at the chosen 4K, records at 3840 by 2160 (a real recording through the host, on this machine's
    // adapter and encoder; where there is none, or no H.264 encoder, it says so and stops here).
    studio_host::set_canvas_override(3840, 2160);
    let dir = std::env::temp_dir().join(format!(
        "snapeye-host-4k-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let d2 = dir.clone();
    let s = StudioState::new(HostConfig {
        recordings: Arc::new(move || Ok(d2.clone())),
        ..HostConfig::default()
    });
    let st = handle(&s, &json!({"op": "state"}));
    studio_host::set_canvas_override(0, 0);
    if st["state"]["preview"]["video"].is_null() {
        eprintln!("skipped: no graphics adapter on this machine");
        return;
    }
    let r = handle(&s, &json!({"op": "press", "id": "record"}));
    if r["ok"] == false {
        assert!(r["error"].as_str().unwrap().contains("encoder"), "{r}");
        eprintln!("skipped: {}", r["error"]);
        return;
    }
    for _ in 0..1500 {
        let r = handle(&s, &json!({"op": "state"}));
        let recording = r["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "recording" && i["phase"] == "recording");
        if recording {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(700));
    let r = handle(&s, &json!({"op": "press", "id": "record"}));
    assert_eq!(r["ok"], true, "{r}");
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("iso.json")).unwrap()).unwrap();
    assert_eq!(
        (
            manifest["canvas_width"].clone(),
            manifest["canvas_height"].clone()
        ),
        (3840.into(), 2160.into()),
        "a chosen 4K output size is the size the program is recorded at"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
