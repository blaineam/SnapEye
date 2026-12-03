use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use serde_json::json;
use studio_io::ndi::NdiRuntime;
use studio_io::slides::{SlideTrigger, SlidesSink};
use studio_slides::output::{Feed, MemoryOutput, OutputHub, PresentationOutput};
use studio_slides::project::Library;
use studio_slides::show::{Action, Show};
use studio_slides::*;
use studio_slides_out::engine::SlidesEngine;
use studio_slides_out::ndi::*;

// The NDI fake records to a process-wide file; tests that read it take turns.
static RECORDING: Mutex<()> = Mutex::new(());

/// Build the fake NDI runtime from studio-io's test source (the same fake its own tests use).
fn fake_ndi() -> &'static PathBuf {
    static P: OnceLock<PathBuf> = OnceLock::new();
    P.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("slides-out-fake-ndi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = if cfg!(windows) {
            "fake_ndi.dll"
        } else if cfg!(target_os = "macos") {
            "libfake_ndi.dylib"
        } else {
            "libfake_ndi.so"
        };
        let out = dir.join(name);
        let src =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../studio-io/tests/fake_ndi/lib.rs");
        let st = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()))
            .args(["--edition", "2021", "--crate-type", "cdylib", "-O", "-o"])
            .arg(&out)
            .arg(src)
            .status()
            .unwrap();
        assert!(st.success());
        out
    })
}

fn slide(id: &str, c: Color) -> Slide {
    let mut s = Slide::new(id);
    s.background = Background::Solid { color: c };
    s
}

#[test]
fn ndi_output_sends_slides_as_bgra_and_the_runtime_records_them() {
    let _turn = RECORDING.lock().unwrap_or_else(|e| e.into_inner());
    let rec = std::env::temp_dir().join(format!("slides-out-rec-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&rec);
    std::env::set_var("FAKE_NDI_RECORD", &rec);
    let rt = NdiRuntime::load_from(fake_ndi()).unwrap();
    let mut out = NdiOutput::new(&rt, "SnapEye Slides", (4, 2)).unwrap();
    assert!(out.label().contains("SnapEye Slides"));
    let f = Frame {
        width: 4,
        height: 2,
        rgba: [10u8, 20, 30, 255].repeat(8),
    };
    out.present(&f, 1).unwrap();
    out.keepalive().unwrap();
    drop(out);
    let text = std::fs::read_to_string(&rec).unwrap();
    // BGRA: 30,20,10,255 per pixel, 8 pixels
    let sum: u32 = 8 * (30 + 20 + 10 + 255);
    assert!(text.contains("sender SnapEye Slides"), "{text}");
    assert_eq!(
        text.matches(&format!("video 4 2 BGRA 30/1 tc=")).count(),
        2,
        "slide and keepalive: {text}"
    );
    assert!(text.contains(&format!("sum={sum}")), "{text}");
    assert_eq!(rgba_to_bgra(&[1, 2, 3, 4]), vec![3, 2, 1, 4]);
}

#[test]
fn control_surfaces_drive_the_engine_and_screens_follow() {
    let mem = MemoryOutput::new(64, 36);
    let mut hub = OutputHub::default();
    hub.add("main", Feed::Main, Box::new(mem.clone()));
    let show = Show::from_slides(vec![
        slide("a", Color::rgb(255, 0, 0)),
        slide("b", Color::rgb(0, 255, 0)),
    ]);
    let mut e = SlidesEngine::new(show, hub);
    e.triggers.bind(
        studio_slides::show::Trigger::Midi {
            channel: 1,
            note: 36,
        },
        Action::Next,
    );
    e.triggers.bind(
        studio_slides::show::Trigger::StreamDeck { key: 2 },
        Action::Black { on: true },
    );

    e.trigger(SlideTrigger::Remote {
        command: "next".into(),
    })
    .unwrap();
    assert_eq!(mem.last().unwrap().px(1, 1), [255, 0, 0, 255]);
    e.trigger(SlideTrigger::Midi {
        channel: 1,
        note: 36,
    })
    .unwrap();
    assert_eq!(mem.last().unwrap().px(1, 1), [0, 255, 0, 255]);
    e.trigger(SlideTrigger::StreamDeck { key: 2 }).unwrap();
    assert_eq!(mem.last().unwrap().px(1, 1), [0, 0, 0, 255]);
    e.trigger(SlideTrigger::Remote {
        command: "unblank".into(),
    })
    .unwrap();
    e.trigger(SlideTrigger::Remote {
        command: "previous".into(),
    })
    .unwrap();
    assert_eq!(mem.last().unwrap().px(1, 1), [255, 0, 0, 255]);
    let n = mem.count();
    e.trigger(SlideTrigger::Midi {
        channel: 9,
        note: 99,
    })
    .unwrap();
    assert_eq!(mem.count(), n, "an unbound trigger changes nothing");

    assert_eq!(
        e.action(&json!({"type": "goto", "index": 1})).unwrap(),
        serde_json::Value::Null
    );
    assert_eq!(mem.last().unwrap().px(1, 1), [0, 255, 0, 255]);
    assert!(e.action(&json!({"type": "bogus"})).is_err());
}

#[test]
fn showing_a_song_through_the_engine_writes_the_usage_log() {
    let mut lib = Library::default();
    lib.songs.push(studio_slides::songs::parse_plain(
        "Hymn\nccli: 55\n[Verse 1]\nla la",
    ));
    let (show, _) = Show::load(
        &lib,
        &Playlist {
            name: "p".into(),
            items: vec![PlaylistItem::Song {
                song: "hymn".into(),
            }],
        },
        &Look::plain("p"),
    );
    let mut e = SlidesEngine::new(show, OutputHub::default());
    e.library = lib;
    e.now_s = 1_700_000_000;
    e.run(&Action::Next);
    e.run(&Action::Next);
    assert_eq!(e.library.usage.len(), 1);
    assert_eq!(e.library.usage[0].ccli_number.as_deref(), Some("55"));
    assert!(e.library.usage_csv().contains("Hymn,55,1"));
}
