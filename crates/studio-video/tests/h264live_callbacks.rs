//! The live H.264 decoder through the app's callbacks (VideoToolbox on Apple), with a fake app:
//! no GStreamer needed.

// (Windows reads clips and live H.264 through Media Foundation, not the app's callbacks.)
#![cfg(not(windows))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use studio_video::callbacks::{set_live_decode_callbacks, LiveDecodeCallbacks};
use studio_video::h264live::H264Decoder;

static CREATED: AtomicU32 = AtomicU32::new(0);
static LAST_SIZE: AtomicU64 = AtomicU64::new(0);
static PUSHED: AtomicU32 = AtomicU32::new(0);
static DESTROYED: AtomicU32 = AtomicU32::new(0);

extern "C" fn create(_u: *mut c_void, w: u32, h: u32) -> *mut c_void {
    CREATED.fetch_add(1, Ordering::SeqCst);
    LAST_SIZE.store(u64::from(w) << 32 | u64::from(h), Ordering::SeqCst);
    Box::into_raw(Box::new(0u8)).cast()
}

extern "C" fn push(
    _u: *mut c_void,
    _h: *mut c_void,
    data: *const u8,
    len: usize,
    _pts: u64,
) -> i32 {
    assert!(!data.is_null() && len > 0);
    PUSHED.fetch_add(1, Ordering::SeqCst);
    0
}

extern "C" fn latest(
    _u: *mut c_void,
    _h: *mut c_void,
    rgba: *mut u8,
    cap: usize,
    pts: *mut u64,
) -> i32 {
    let n = PUSHED.load(Ordering::SeqCst);
    if n == 0 {
        return 0;
    }
    // SAFETY: the engine passes a buffer of `cap` bytes and a valid time pointer.
    unsafe {
        std::slice::from_raw_parts_mut(rgba, cap).fill(n as u8);
        *pts = u64::from(n) * 1000;
    }
    PUSHED.store(0, Ordering::SeqCst);
    1
}

extern "C" fn destroy(_u: *mut c_void, h: *mut c_void) {
    DESTROYED.fetch_add(1, Ordering::SeqCst);
    // SAFETY: made by `create`, destroyed once.
    drop(unsafe { Box::from_raw(h.cast::<u8>()) });
}

struct W(Vec<u8>, usize);
impl W {
    fn bit(&mut self, b: u32) {
        if self.1.is_multiple_of(8) {
            self.0.push(0);
        }
        if b == 1 {
            let i = self.0.len() - 1;
            self.0[i] |= 1 << (7 - self.1 % 8);
        }
        self.1 += 1;
    }
    fn bits(&mut self, v: u32, n: u32) {
        for k in (0..n).rev() {
            self.bit((v >> k) & 1);
        }
    }
    fn ue(&mut self, v: u32) {
        let x = v + 1;
        let len = 32 - x.leading_zeros();
        self.bits(0, len - 1);
        self.bits(x, len);
    }
}

/// A baseline-profile SPS for `w_mbs` x `h_mbs` macroblocks with optional bottom cropping.
fn sps(w_mbs: u32, h_mbs: u32, crop_bottom: u32) -> Vec<u8> {
    let mut b = W(Vec::new(), 0);
    b.bits(66, 8); // baseline
    b.bits(0, 8);
    b.bits(30, 8);
    b.ue(0); // sps id
    b.ue(0); // log2_max_frame_num - 4
    b.ue(2); // poc type 2
    b.ue(1); // refs
    b.bit(0);
    b.ue(w_mbs - 1);
    b.ue(h_mbs - 1);
    b.bit(1); // frame_mbs_only
    b.bit(1); // direct 8x8
    if crop_bottom > 0 {
        b.bit(1);
        b.ue(0);
        b.ue(0);
        b.ue(0);
        b.ue(crop_bottom);
    } else {
        b.bit(0);
    }
    b.bit(0); // no vui
    b.bit(1); // stop bit
    let mut out = vec![0, 0, 0, 1, 0x67];
    out.extend(b.0);
    out
}

#[test]
fn the_apps_decoder_is_made_at_the_streams_size_and_gives_pictures() {
    set_live_decode_callbacks(Some(LiveDecodeCallbacks {
        user: std::ptr::null_mut(),
        create,
        push,
        latest,
        destroy,
    }));
    assert!(
        H264Decoder::available(),
        "the app's decoder counts as available"
    );
    let mut d = H264Decoder::new();
    // Before a parameter set: kept, nothing made yet.
    d.push(&[0, 0, 0, 1, 0x09, 0xf0], 1_000).unwrap();
    assert_eq!(CREATED.load(Ordering::SeqCst), 0);
    assert!(d.latest().is_none());
    let mut au = sps(40, 23, 4);
    au.extend([0, 0, 0, 1, 0x68, 0xce, 0, 0, 0, 1, 0x65, 1, 2, 3]);
    d.push(&au, 2_000).unwrap();
    assert_eq!(CREATED.load(Ordering::SeqCst), 1);
    assert_eq!(LAST_SIZE.load(Ordering::SeqCst), 640 << 32 | 360);
    let f = d.latest().expect("a picture");
    assert_eq!((f.width, f.height), (640, 360));
    assert!(f.rgba[0] >= 1);
    assert_eq!(f.pts, u64::from(f.rgba[0]) * 1000);
    // The same size again does not restart; a new size makes a new decoder and drops the old.
    d.push(&au, 3_000).unwrap();
    assert_eq!(CREATED.load(Ordering::SeqCst), 1);
    d.push(&sps(20, 12, 0), 4_000).unwrap();
    assert_eq!(CREATED.load(Ordering::SeqCst), 2);
    assert_eq!(DESTROYED.load(Ordering::SeqCst), 1);
    drop(d);
    assert_eq!(DESTROYED.load(Ordering::SeqCst), 2);
    set_live_decode_callbacks(None);
}
