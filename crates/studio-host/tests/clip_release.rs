//! Removing a media file from the show lets go of the file: the clip's decoders are closed by the
//! time the removal returns (not at some later tick), so the app can delete its copy of the file
//! right after, and the engine keeps ticking without the clip.
//!
//! Counted, not timed: every reader the host opened for the clip (its picture decoder and its sound
//! decoder) is closed again, and the host says the clip is no longer open. Needs a graphics adapter
//! (the engine draws): without one it fails, loudly, unless `STUDIO_ALLOW_NO_GPU=1` is set.

#![cfg(not(windows))]

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use studio_audio::mixer::{Bus, Channel};
use studio_audio_rt::engine::Engine as AudioEngine;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_host::clips::ClipHost;
use studio_video::callbacks::{
    set_clip_reader_callbacks, set_reader_callbacks, ClipInfoC, ClipReaderCallbacks,
    ReaderCallbacks,
};
use studio_video::engine::Engine;
use studio_video::gpu_required_for_tests;
use studio_video::program::Program;

/// A small video: 30 pictures a second, 6 s, with a tone for sound.
const W: u32 = 360;
const H: u32 = 640;
const FRAMES: u64 = 180;
const CANVAS: (u32, u32) = (640, 360);
const STEP: u64 = 33_333;

static OPENED: AtomicUsize = AtomicUsize::new(0);
static CLOSED: AtomicUsize = AtomicUsize::new(0);

struct Reader {
    next: u64,
}

extern "C" fn r_open(_u: *mut c_void, _p: *const c_char, w: *mut u32, h: *mut u32) -> *mut c_void {
    // SAFETY: the engine passes valid out-pointers.
    unsafe {
        *w = W;
        *h = H;
    }
    OPENED.fetch_add(1, Ordering::SeqCst);
    Box::into_raw(Box::new(Reader { next: 0 })).cast()
}

extern "C" fn r_next(
    _u: *mut c_void,
    h: *mut c_void,
    rgba: *mut u8,
    cap: usize,
    pts: *mut u64,
) -> i32 {
    // SAFETY: `h` came from `r_open`; the buffer holds `cap` bytes.
    unsafe {
        let r = &mut *h.cast::<Reader>();
        if r.next >= FRAMES {
            return 0;
        }
        let buf = std::slice::from_raw_parts_mut(rgba, cap);
        buf.fill(40);
        buf[0] = r.next as u8;
        buf[3] = 255;
        *pts = r.next * STEP;
        r.next += 1;
    }
    1
}

extern "C" fn r_rewind(_u: *mut c_void, h: *mut c_void) -> i32 {
    // SAFETY: as above.
    unsafe { (*h.cast::<Reader>()).next = 0 };
    0
}

extern "C" fn r_close(_u: *mut c_void, h: *mut c_void) {
    CLOSED.fetch_add(1, Ordering::SeqCst);
    // SAFETY: `h` came from `r_open` and is closed once.
    drop(unsafe { Box::from_raw(h.cast::<Reader>()) });
}

extern "C" fn r_audio(
    _u: *mut c_void,
    _h: *mut c_void,
    at_us: u64,
    frames: u32,
    out: *mut f32,
) -> i32 {
    let start = at_us * 48_000 / 1_000_000;
    let total = FRAMES * 1_600;
    let mut real = 0;
    // SAFETY: `out` holds `frames` stereo float frames.
    unsafe {
        let o = std::slice::from_raw_parts_mut(out, frames as usize * 2);
        for i in 0..frames as u64 {
            let f = start + i;
            let v = if f < total {
                0.4 * (f as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48_000.0).sin()
            } else {
                0.0
            };
            o[i as usize * 2] = v;
            o[i as usize * 2 + 1] = v;
            if f < total {
                real += 1;
            }
        }
    }
    real
}

extern "C" fn c_seek(_u: *mut c_void, h: *mut c_void, at_us: u64) -> i32 {
    // SAFETY: as above.
    unsafe { (*h.cast::<Reader>()).next = (at_us / STEP).min(FRAMES) };
    0
}

extern "C" fn c_info(_u: *mut c_void, _h: *mut c_void, out: *mut ClipInfoC) -> i32 {
    // SAFETY: valid out-pointer.
    unsafe {
        *out = ClipInfoC {
            duration_us: FRAMES * STEP,
            width: W,
            height: H,
            fps_num: 30,
            fps_den: 1,
            has_audio: 1,
            rotation: 0,
        };
    }
    0
}

/// The app's reader functions are process-wide: one test at a time in this file.
static ONE: Mutex<()> = Mutex::new(());

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = CANVAS.0;
    p.canvas.height = CANVAS.1;
    p.fps = Fps::F30;
    p.sources.push(Source {
        id: "cam".into(),
        name: "Camera".into(),
        kind: SourceKind::Camera {
            device: "front".into(),
        },
    });
    p.scenes.push(Scene {
        id: "cam".into(),
        name: "cam".into(),
        layers: vec![Layer::full("cam")],
    });
    p
}

fn press(eng: &mut Engine, id: &str, arg: serde_json::Value) -> serde_json::Value {
    studio_core::ui::dispatch(
        &mut eng.studio,
        0,
        &serde_json::json!({"op":"press","id":id,"arg":arg}),
    )
}

#[test]
fn removing_a_media_file_closes_its_decoders_before_the_removal_returns() {
    let Some(gpu) = gpu_required_for_tests() else {
        return;
    };
    let _alone = ONE.lock().unwrap_or_else(|e| e.into_inner());
    set_reader_callbacks(Some(ReaderCallbacks {
        user: std::ptr::null_mut(),
        open: r_open,
        next: r_next,
        rewind: r_rewind,
        close: r_close,
        read_audio: Some(r_audio),
    }));
    set_clip_reader_callbacks(Some(ClipReaderCallbacks {
        user: std::ptr::null_mut(),
        seek: c_seek,
        info: c_info,
    }));
    let mut eng = Engine::new(
        Studio::new(project()),
        Program::new(gpu, CANVAS.0, CANVAS.1),
    );
    let r = press(
        &mut eng,
        "media_import",
        serde_json::json!({"id":"intro","path":"/copy/intro.mov","name":"Intro","duration_us":FRAMES * STEP,
            "size_bytes":1,"has_audio":true,"width":W,"height":H}),
    );
    assert_eq!(r["ok"], true, "{r}");
    let audio = Mutex::new(AudioEngine::new(
        48_000,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    ));
    let mut host = ClipHost::default();
    let log = |m: &str| eprintln!("{m}");
    let opened0 = OPENED.load(Ordering::SeqCst);
    let closed0 = CLOSED.load(Ordering::SeqCst);

    host.sync(&mut eng, &audio, 0, &log);
    assert!(host.is_open("intro"), "{:?}", host.problem("intro"));
    assert!(host.wait_decoded("intro", 0, 60_000));
    let opened = OPENED.load(Ordering::SeqCst) - opened0;
    assert!(opened >= 1, "the clip's readers were opened");
    assert_eq!(
        CLOSED.load(Ordering::SeqCst) - closed0,
        0,
        "nothing is closed while the clip is in the show"
    );

    // The removal, then the host's release (what the host does at the end of the press).
    let r = press(&mut eng, "media_remove", serde_json::json!({"id":"intro"}));
    assert_eq!(r["ok"], true, "{r}");
    host.close_gone(&mut eng, &audio);
    assert!(!host.is_open("intro"));
    // (read after the release: the decoders open further readers of their own while they work, and
    // dropping them joins their threads, so nothing opens or closes after this point)
    let opened_all = OPENED.load(Ordering::SeqCst) - opened0;
    assert!(opened_all >= opened);
    assert_eq!(
        CLOSED.load(Ordering::SeqCst) - closed0,
        opened_all,
        "every reader opened for the clip is closed when the removal returns"
    );

    // The engine goes on without the clip.
    let mut now = 0;
    for _ in 0..5 {
        now += STEP;
        host.sync(&mut eng, &audio, now, &log);
        eng.tick(now).unwrap();
        audio.lock().unwrap().process(&[], 1600);
    }
    assert!(!host.is_open("intro"), "it is not opened again");
}
