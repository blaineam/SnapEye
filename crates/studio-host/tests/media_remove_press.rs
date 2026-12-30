//! The `media_remove` press, as the app sends it to the running host, lets go of the clip's file by
//! itself: with the tick thread standing still (no tick running, none able to start) the decoders
//! are closed when the press returns. `clip_release.rs` proves the host's release; this proves the
//! press calls it (a press that left the release to the next tick would pass every test in which a
//! tick follows).
//!
//! Counted, not timed: every reader opened for the clip is closed again. The decoders are the
//! app's own, stood in for by counting readers. Needs a graphics adapter (the engine draws):
//! without one it fails, loudly, unless `STUDIO_ALLOW_NO_GPU=1` is set.

#![cfg(not(windows))]

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::json;
use studio_host::{handle, StudioState};
use studio_video::callbacks::{
    set_clip_reader_callbacks, set_reader_callbacks, ClipInfoC, ClipReaderCallbacks,
    ReaderCallbacks,
};
use studio_video::gpu_required_for_tests;

/// A small video: 30 pictures a second, 6 s, with a tone for sound.
const W: u32 = 360;
const H: u32 = 640;
const FRAMES: u64 = 180;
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

fn settle_until(what: &str, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_media_remove_press_closes_the_decoders_with_no_tick_running() {
    if gpu_required_for_tests().is_none() {
        return;
    }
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
    let dir = std::env::temp_dir().join(format!("snapeye-remove-press-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("intro.mov");
    std::fs::write(
        &file,
        b"stands in for a video: the app's readers are counted instead",
    )
    .unwrap();

    let s = StudioState::default();
    handle(&s, &json!({"op": "state"})); // the engine starts on the first request
    let opened0 = OPENED.load(Ordering::SeqCst);
    let closed0 = CLOSED.load(Ordering::SeqCst);
    let r = handle(
        &s,
        &json!({"op": "press", "id": "media_import", "arg": {"path": file, "id": "intro"}}),
    );
    assert_eq!(r["ok"], true, "{r}");
    // the clip is opened by the tick that follows the import
    settle_until("the clip was never opened", || s.clip_open("intro"));
    settle_until("the decoders opened no readers", || {
        OPENED.load(Ordering::SeqCst) > opened0
    });

    // The tick thread stands still; from here no tick runs, so only the press can close the clip.
    s.park_ticks();
    assert!(s.clip_open("intro"), "still open before the press");
    let r = handle(
        &s,
        &json!({"op": "press", "id": "media_remove", "arg": "intro"}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert!(
        !s.clip_open("intro"),
        "the press left the clip's decoders open for a tick to close"
    );
    // (read after the release: the decoders open further readers of their own while they work, and
    // dropping them joins their threads, so nothing opens or closes after this point)
    let opened_all = OPENED.load(Ordering::SeqCst) - opened0;
    assert_eq!(
        CLOSED.load(Ordering::SeqCst) - closed0,
        opened_all,
        "every reader opened for the clip is closed when the press returns"
    );
    s.unpark_ticks();
    let _ = std::fs::remove_dir_all(&dir);
    set_reader_callbacks(None);
    set_clip_reader_callbacks(None);
}
