//! A tiny C interface over [`studio_vcam::platform::reader::RingReader`], so the macOS camera
//! extension (Swift) reads the very same ring as every other platform, with one tested
//! implementation. See `include/snapeye_vcam.h`.
#![allow(clippy::missing_safety_doc)]

use std::ffi::{c_char, CStr};
use std::path::PathBuf;
use std::time::Instant;

use studio_vcam::config::VcamFormat;
use studio_vcam::platform::reader::RingReader;

pub struct Reader(RingReader);

/// Open a reader on the ring file at `path` (UTF-8). The file may not exist yet; the reader keeps
/// trying and shows the no-signal card meanwhile. Returns null for a bad path.
#[no_mangle]
pub unsafe extern "C" fn snapeye_vcam_reader_new(path: *const c_char) -> *mut Reader {
    if path.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: caller passes a NUL-terminated string.
    let Ok(p) = unsafe { CStr::from_ptr(path) }.to_str() else {
        return std::ptr::null_mut();
    };
    Box::into_raw(Box::new(Reader(RingReader::new(
        PathBuf::from(p),
        Instant::now(),
    ))))
}

/// Fill `out` (`width * height * 4` bytes, BGRA) with the camera picture at that size. Returns 1
/// when the picture comes from SnapEye, 0 when it is the no-signal card, -1 on bad arguments.
#[no_mangle]
pub unsafe extern "C" fn snapeye_vcam_reader_frame(
    r: *mut Reader,
    width: u32,
    height: u32,
    out: *mut u8,
    out_len: usize,
) -> i32 {
    if r.is_null() || out.is_null() {
        return -1;
    }
    let f = VcamFormat {
        width,
        height,
        fps: 30,
    };
    if out_len < f.frame_bytes() || width == 0 || height == 0 {
        return -1;
    }
    // SAFETY: r came from `reader_new`; out holds `out_len` writable bytes.
    unsafe {
        let rd = &mut (*r).0;
        let now = Instant::now();
        let px = rd.frame(f, now);
        std::ptr::copy_nonoverlapping(px.as_ptr(), out, px.len());
        i32::from(rd.live(now))
    }
}

#[no_mangle]
pub unsafe extern "C" fn snapeye_vcam_reader_free(r: *mut Reader) {
    if !r.is_null() {
        // SAFETY: pointer from `reader_new`, freed once.
        drop(unsafe { Box::from_raw(r) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use studio_vcam::ring::{Producer, Ring};

    #[test]
    fn c_interface_round_trip() {
        let dir = std::env::temp_dir().join(format!("svc-ffi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("r.ring");
        let f = VcamFormat {
            width: 160,
            height: 90,
            fps: 30,
        };
        let ring = Ring::create_file(&path, 3, f, f).unwrap();
        let p = Producer::new(ring);
        let c = CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: valid C string and buffers.
        unsafe {
            let r = snapeye_vcam_reader_new(c.as_ptr());
            assert!(!r.is_null());
            let mut buf = vec![0u8; 160 * 90 * 4];
            assert_eq!(
                snapeye_vcam_reader_frame(r, 160, 90, buf.as_mut_ptr(), buf.len()),
                0
            );
            p.push(&studio_vcam::card::test_pattern(f, 1), 0, 0)
                .unwrap();
            assert_eq!(
                snapeye_vcam_reader_frame(r, 160, 90, buf.as_mut_ptr(), buf.len()),
                1
            );
            assert_eq!(
                snapeye_vcam_reader_frame(r, 160, 90, buf.as_mut_ptr(), 10),
                -1
            );
            snapeye_vcam_reader_free(r);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
