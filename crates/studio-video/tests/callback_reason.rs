//! What an app's writer says when it cannot take a picture reaches the recording's problem text, a source's own file failing
//! does not end the recording, and a picture the writer leaves out (answer 1: its encoder is behind) is counted and said.
#![cfg(not(windows))]

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicU64, Ordering};

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::callbacks::{set_reason_callback, set_sink_callbacks, SinkCallbacks};
use studio_video::engine::{Engine, RecordingPhase};
use studio_video::program::Program;
use studio_video::sources::ColorSource;
use studio_video::{default_sinks, gpu_for_tests};

/// How the stand-in writer behaves for source files: 0 healthy, 1 fails from its 2nd picture with a reason,
/// 2 leaves every picture after the first out (answer 1).
static MODE: AtomicU64 = AtomicU64::new(0);

struct Handle {
    iso: bool,
    pictures: u64,
}

extern "C" fn create(
    _u: *mut c_void,
    path: *const c_char,
    _w: u32,
    _h: u32,
    _n: u32,
    _d: u32,
) -> *mut c_void {
    // SAFETY: NUL-terminated path from the engine.
    let p = unsafe { CStr::from_ptr(path) }
        .to_string_lossy()
        .into_owned();
    Box::into_raw(Box::new(Handle {
        iso: p.contains("iso-"),
        pictures: 0,
    }))
    .cast()
}

extern "C" fn write(
    _u: *mut c_void,
    handle: *mut c_void,
    _b: *const u8,
    _w: u32,
    _h: u32,
    _s: u32,
    _pts: u64,
) -> i32 {
    // SAFETY: a handle made by `create`, used by one sink at a time.
    let h = unsafe { &mut *handle.cast::<Handle>() };
    h.pictures += 1;
    match (h.iso, MODE.load(Ordering::SeqCst)) {
        (true, 1) if h.pictures >= 2 => -1,
        (true, 2) if h.pictures >= 2 => 1,
        _ => 0,
    }
}

extern "C" fn finish(_u: *mut c_void, handle: *mut c_void) -> i64 {
    // SAFETY: a handle made by `create`, finished once.
    let h = unsafe { Box::from_raw(handle.cast::<Handle>()) };
    h.pictures as i64
}

extern "C" fn reason(_u: *mut c_void, _h: *mut c_void, buf: *mut c_char, cap: usize) -> usize {
    let text = b"The video file is not keeping up. (AVFoundationErrorDomain -11800)";
    let n = text.len().min(cap);
    // SAFETY: `buf` has room for `cap` bytes.
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), buf.cast(), n) };
    n
}

fn record(mode: u64) -> Option<studio_video::record::Manifest> {
    let gpu = gpu_for_tests()?;
    MODE.store(mode, Ordering::SeqCst);
    set_sink_callbacks(Some(SinkCallbacks {
        user: std::ptr::null_mut(),
        create,
        write,
        finish,
        write_audio: None,
    }));
    set_reason_callback(std::ptr::null_mut(), Some(reason));
    let sinks = default_sinks(false).expect("the app's writer is used");
    let mut p = Project::new("t");
    p.canvas.width = 64;
    p.canvas.height = 36;
    p.fps = Fps::F25;
    p.sources.push(Source {
        id: "cam".into(),
        name: "cam".into(),
        kind: SourceKind::Camera {
            device: "cam".into(),
        },
    });
    p.scenes.push(Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("cam")],
    });
    let mut eng = Engine::new(Studio::new(p), Program::new(gpu, 64, 36));
    eng.add_source(
        "cam",
        Box::new(ColorSource::new(64, 36, [200, 40, 20, 255])),
    );
    eng.studio.switch(0, "s", None, Origin::Manual).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    eng.start_recording(0, tmp.path(), sinks).unwrap();
    for n in 0..15u64 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
        assert_eq!(eng.recording_phase(), RecordingPhase::Recording, "tick {n}");
    }
    let m = eng.stop_recording(Fps::F25.time_of(15)).unwrap();
    set_sink_callbacks(None);
    set_reason_callback(std::ptr::null_mut(), None);
    Some(m)
}

// One process, one global writer: the cases run in turn inside one test.
#[test]
fn the_writers_words_reach_the_problem_text_and_a_source_file_never_stops_the_program() {
    let Some(m) = record(1) else { return };
    assert!(m.program.is_some(), "the program file is complete");
    let note = m
        .problems
        .iter()
        .find(|p| p.starts_with("cam: its own file stopped"))
        .unwrap_or_else(|| panic!("{:?}", m.problems));
    assert!(
        note.contains("not keeping up") && note.contains("-11800"),
        "the writer's own reason is in the text: {note}"
    );

    // Pictures the writer leaves out are counted and said, and nothing else is lost.
    let m = record(2).expect("same machine");
    assert!(m.program.is_some());
    let note = m
        .problems
        .iter()
        .find(|p| p.starts_with("cam: ") && p.contains("left out of its own file"))
        .unwrap_or_else(|| panic!("{:?}", m.problems));
    assert!(note.contains("encoder was behind"), "{note}");
    assert!(
        !m.problems.iter().any(|p| p.contains("stopped")),
        "{:?}",
        m.problems
    );
}
