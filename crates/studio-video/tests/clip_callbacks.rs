//! Clips through the app's reader functions (AVAssetReader on Apple), with a fake app: pictures
//! count their number in the first byte, the sound is a ramp, seeking is by time.

// (Windows reads clips and live H.264 through Media Foundation, not the app's callbacks.)
#![cfg(not(windows))]

use std::ffi::{c_char, c_void};
use std::time::{Duration, Instant};

use studio_core::audio_track::ClipAudioSource;
use studio_video::callbacks::{
    set_clip_reader_callbacks, set_reader_callbacks, ClipInfoC, ClipReaderCallbacks,
    ReaderCallbacks,
};
use studio_video::clip::{Clip, ClipSource};
use studio_video::sources::VideoSource;

const W: u32 = 16;
const H: u32 = 9;
const FRAMES: u64 = 50; // 2 s at 25 fps

struct Reader {
    next: u64,
}

extern "C" fn r_open(_u: *mut c_void, _p: *const c_char, w: *mut u32, h: *mut u32) -> *mut c_void {
    // SAFETY: the engine passes valid out-pointers.
    unsafe {
        *w = W;
        *h = H;
    }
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
        buf.fill(0);
        buf[0] = r.next as u8;
        buf[3] = 255;
        *pts = r.next * 40_000;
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
    let total = 2 * 48_000u64;
    let mut real = 0;
    // SAFETY: `out` holds `frames` stereo float frames.
    unsafe {
        let o = std::slice::from_raw_parts_mut(out, frames as usize * 2);
        for i in 0..frames as u64 {
            let f = start + i;
            let v = if f < total {
                (f % 1000) as f32 / 1000.0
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
    unsafe { (*h.cast::<Reader>()).next = (at_us / 40_000).min(FRAMES) };
    0
}

extern "C" fn c_info(_u: *mut c_void, _h: *mut c_void, out: *mut ClipInfoC) -> i32 {
    // SAFETY: valid out-pointer.
    unsafe {
        *out = ClipInfoC {
            duration_us: 2_000_000,
            width: W,
            height: H,
            fps_num: 25,
            fps_den: 1,
            has_audio: 1,
            rotation: 0,
        };
    }
    0
}

#[test]
fn a_clip_plays_through_the_apps_reader_with_seek_and_sound() {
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
    let path = std::path::Path::new("/anything.mov");
    let info = studio_video::clip::probe(path).unwrap();
    assert_eq!(
        (info.width, info.height, info.duration_us),
        (W, H, 2_000_000)
    );
    assert!(info.has_audio && (info.fps - 25.0).abs() < 1e-9);
    let t = studio_video::clip::thumbnail(path, 1_000_000, 8).unwrap();
    assert_eq!(t.width, 8);
    assert_eq!(t.rgba[0], 25, "the thumbnail is the picture at 1 s");

    let clip = Clip::open(path, None).unwrap();
    let mut audio = clip.audio.expect("sound");
    let (mut src, pos) = ClipSource::new(clip.video.expect("pictures"), "c");
    let began = Instant::now();
    let mut last = 0u8;
    while began.elapsed() < Duration::from_millis(600) {
        pos.set(1_500_000, true);
        if let Some(f) = src.poll(0) {
            last = f.rgba[0];
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        last, 37,
        "a seek to 1.5 s shows picture 37 (frame-accurate)"
    );

    assert!(audio.wait_ready(4_800, 5000));
    let mut b = vec![0f32; 960];
    let mut got = 0;
    for _ in 0..200 {
        got = audio.read(1_000, &mut b);
        if got == 480 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(got, 480);
    assert!(
        (b[0] - 0.0).abs() < 1e-6 && (b[2] - 0.001).abs() < 1e-6,
        "{:?}",
        &b[..4]
    );
    set_clip_reader_callbacks(None);
    set_reader_callbacks(None);
}
