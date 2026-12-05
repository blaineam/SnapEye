//! The app's reader stops answering (its `next` blocks for seconds): the clip is reported failed,
//! in words, instead of preparing for ever; the show keeps ticking meanwhile; the clip can be
//! dropped without waiting for the reader; and the second decoder is not opened while the first
//! has produced nothing.

#![cfg(not(windows))]

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::callbacks::{
    set_clip_reader_callbacks, set_reader_callbacks, ClipInfoC, ClipReaderCallbacks,
    ReaderCallbacks,
};
use studio_video::clip::{Clip, ClipHealth, ClipSource};
use studio_video::engine::Engine;
use studio_video::gpu_for_tests;
use studio_video::program::Program;

static OPENS: AtomicU32 = AtomicU32::new(0);

extern "C" fn r_open(_u: *mut c_void, _p: *const c_char, w: *mut u32, h: *mut u32) -> *mut c_void {
    OPENS.fetch_add(1, Ordering::SeqCst);
    // SAFETY: valid out-pointers from the engine.
    unsafe {
        *w = 16;
        *h = 9;
    }
    Box::into_raw(Box::new(0u8)).cast()
}

extern "C" fn r_next(
    _u: *mut c_void,
    _h: *mut c_void,
    _p: *mut u8,
    _c: usize,
    _t: *mut u64,
) -> i32 {
    // The app's decoder is stuck.
    std::thread::sleep(Duration::from_secs(4));
    0
}

extern "C" fn r_rewind(_u: *mut c_void, _h: *mut c_void) -> i32 {
    0
}

extern "C" fn r_close(_u: *mut c_void, h: *mut c_void) {
    // SAFETY: made by `r_open`, closed once.
    drop(unsafe { Box::from_raw(h.cast::<u8>()) });
}

extern "C" fn r_audio(_u: *mut c_void, _h: *mut c_void, _at: u64, _f: u32, _o: *mut f32) -> i32 {
    std::thread::sleep(Duration::from_secs(4));
    0
}

extern "C" fn c_seek(_u: *mut c_void, _h: *mut c_void, _at: u64) -> i32 {
    0
}

extern "C" fn c_info(_u: *mut c_void, _h: *mut c_void, out: *mut ClipInfoC) -> i32 {
    // SAFETY: valid out-pointer.
    unsafe {
        *out = ClipInfoC {
            duration_us: 2_000_000,
            width: 16,
            height: 9,
            fps_num: 25,
            fps_den: 1,
            has_audio: 1,
            rotation: 0,
        };
    }
    0
}

#[test]
fn a_reader_that_never_answers_fails_the_clip_clearly_and_the_show_keeps_ticking() {
    let Some(gpu) = gpu_for_tests() else { return };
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
    let clip = Clip::open(std::path::Path::new("/x.mov"), None).unwrap();
    clip.set_prep_timeout(Duration::from_millis(400));
    assert_eq!(clip.health(), ClipHealth::Preparing, "just opened");
    let (src, pos) = ClipSource::new(clip.video.unwrap(), "clip");
    let audio = clip.audio.unwrap();

    let mut p = Project::new("t");
    p.canvas.width = 64;
    p.canvas.height = 36;
    p.fps = Fps::F25;
    p.sources.push(Source {
        id: "clip".into(),
        name: "clip".into(),
        kind: SourceKind::Camera {
            device: "clip".into(),
        },
    });
    p.scenes.push(Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("clip")],
    });
    let mut eng = Engine::new(Studio::new(p), Program::new(gpu, 64, 36));
    eng.add_source("clip", Box::new(src));
    eng.studio
        .switch(0, "s", None, studio_core::edit::Origin::Manual)
        .unwrap();

    // The show ticks while the reader is stuck, every tick quick, and the clip turns failed.
    let began = Instant::now();
    let mut worst = Duration::ZERO;
    let mut now = 0u64;
    while began.elapsed() < Duration::from_millis(1200) {
        let t = Instant::now();
        eng.tick(now).unwrap();
        worst = worst.max(t.elapsed());
        now += 40_000;
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        // the reader blocks for 4 s: a tick that waited for it would take about that
        worst < Duration::from_millis(2000),
        "a tick took {worst:?} with the reader stuck"
    );
    match pos.health() {
        ClipHealth::Failed(why) => {
            assert!(why.contains("decoder is not answering"), "{why}");
        }
        h => panic!("expected the clip to have failed, it is {h:?}"),
    }
    assert!(audio.health().is_failed());
    // Only the first decoders were opened: no second pair while the first produced nothing.
    assert!(
        OPENS.load(Ordering::SeqCst) <= 2,
        "{} opens",
        OPENS.load(Ordering::SeqCst)
    );
    // Dropping does not wait the reader's four seconds.
    let t = Instant::now();
    drop(eng);
    drop(audio);
    assert!(
        t.elapsed() < Duration::from_secs(3),
        "dropping took {:?}",
        t.elapsed()
    );
    set_clip_reader_callbacks(None);
    set_reader_callbacks(None);
}
