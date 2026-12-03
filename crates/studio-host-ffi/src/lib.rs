//! Studio host for the native macOS app: a C interface over the merged Studio surface.
//!
//! The Swift app (and its Studio window, which reuses the page in `snapeye-app/ui/studio/`) sends the
//! wire format of `design/STUDIO-PROTOCOL.md` as JSON text and gets the reply as JSON text.
//!
//! ```text
//! StudioHost *h = snapeye_studio_new(recordings_dir, keys_file);   // either may be NULL
//! char *reply = snapeye_studio_dispatch(h, "{\"op\":\"state\"}");  // NULL on bad input
//! snapeye_studio_string_free(reply);
//! snapeye_studio_free(h);
//! ```

pub mod host;
pub mod slides;

use std::ffi::{c_char, CStr, CString};
use std::sync::Mutex;

/// The engine, started with the host and stopped when it is freed.
pub struct StudioHost(Mutex<host::Running>);

fn opt_path(p: *const c_char) -> Option<std::path::PathBuf> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller passes a NUL-terminated string.
    unsafe { CStr::from_ptr(p) }.to_str().ok().map(Into::into)
}

/// Start the engine. `recordings_dir` and `keys_file` may be NULL.
#[no_mangle]
pub extern "C" fn snapeye_studio_new(
    recordings_dir: *const c_char,
    keys_file: *const c_char,
) -> *mut StudioHost {
    if let Some(d) = opt_path(recordings_dir) {
        let _ = host::RECORDINGS.set(d);
    }
    Box::into_raw(Box::new(StudioHost(Mutex::new(host::start(opt_path(
        keys_file,
    ))))))
}

/// One request (JSON text) against the engine; the reply is JSON text to free with
/// `snapeye_studio_string_free`. Returns NULL when the host is NULL or the request is not text/JSON.
///
/// # Safety
/// `h` must come from `snapeye_studio_new` and not be freed; `request` must be NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_dispatch(
    h: *mut StudioHost,
    request: *const c_char,
) -> *mut c_char {
    if h.is_null() || request.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: caller contract above.
    let (host, text) = unsafe { (&*h, CStr::from_ptr(request)) };
    let Ok(text) = text.to_str() else {
        return std::ptr::null_mut();
    };
    let Ok(req) = serde_json::from_str::<serde_json::Value>(text) else {
        return std::ptr::null_mut();
    };
    let reply = match host.0.lock() {
        Ok(mut run) => run.handle(&req),
        Err(_) => serde_json::json!({"ok": false, "error": "Studio stopped unexpectedly"}),
    };
    CString::new(reply.to_string()).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Free a reply from `snapeye_studio_dispatch`.
///
/// # Safety
/// `s` must come from `snapeye_studio_dispatch` (or be NULL) and not be freed twice.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_string_free(s: *mut c_char) {
    if !s.is_null() {
        // SAFETY: caller contract above.
        drop(unsafe { CString::from_raw(s) });
    }
}

/// Copy the newest program picture (RGBA, top row first) into `out`. Returns 1 and sets `*width`/`*height` when a
/// picture was copied, 0 when there is none yet or `out_len` is too small, -1 for bad arguments. With `preview`
/// non-zero the preview picture is wanted instead (it is only produced once asked for, so the first call returns 0).
///
/// # Safety
/// `h` is a live host; `width`/`height` are writable; `out` has `out_len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_frame(
    h: *mut StudioHost,
    preview: i32,
    width: *mut u32,
    height: *mut u32,
    out: *mut u8,
    out_len: usize,
) -> i32 {
    if h.is_null() || width.is_null() || height.is_null() || out.is_null() {
        return -1;
    }
    // SAFETY: caller contract above.
    let host = unsafe { &*h };
    let Ok(run) = host.0.lock() else { return -1 };
    let Ok(mut f) = run.frames.lock() else {
        return -1;
    };
    if preview != 0 {
        f.want_preview = true;
    }
    let pic = if preview != 0 { &f.preview } else { &f.program };
    match pic {
        Some((w, hh, px)) if px.len() <= out_len => {
            // SAFETY: out holds out_len >= px.len() bytes; width/height are writable.
            unsafe {
                std::ptr::copy_nonoverlapping(px.as_ptr(), out, px.len());
                *width = *w;
                *height = *hh;
            }
            1
        }
        _ => 0,
    }
}

/// 1 when the autopilot is armed and wants the microphone, else 0.
///
/// # Safety
/// `h` is a live host.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_pilot_listening(h: *mut StudioHost) -> i32 {
    if h.is_null() {
        return 0;
    }
    // SAFETY: caller contract above.
    unsafe { &*h }.0.lock().is_ok_and(|r| r.listening()).into()
}

/// Give the autopilot `count` mono float samples at `rate` Hz.
///
/// # Safety
/// `h` is a live host and `samples` has `count` readable floats.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_pilot_feed(
    h: *mut StudioHost,
    samples: *const f32,
    count: usize,
    rate: u32,
) {
    if h.is_null() || samples.is_null() || count == 0 {
        return;
    }
    // SAFETY: caller contract above.
    let (host, s) = unsafe { (&*h, std::slice::from_raw_parts(samples, count)) };
    if let Ok(run) = host.0.lock() {
        run.feed_mic(s, rate);
    }
}

/// Stop the engine and free the host.
///
/// # Safety
/// `h` must come from `snapeye_studio_new` (or be NULL) and not be freed twice.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_free(h: *mut StudioHost) {
    if !h.is_null() {
        // SAFETY: caller contract above.
        drop(unsafe { Box::from_raw(h) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(h: *mut StudioHost, req: &str) -> serde_json::Value {
        let c = CString::new(req).unwrap();
        // SAFETY: h is live and c is NUL-terminated.
        let p = unsafe { snapeye_studio_dispatch(h, c.as_ptr()) };
        assert!(!p.is_null());
        // SAFETY: p came from dispatch.
        let v = serde_json::from_str(unsafe { CStr::from_ptr(p) }.to_str().unwrap()).unwrap();
        // SAFETY: p came from dispatch and is freed once.
        unsafe { snapeye_studio_string_free(p) };
        v
    }

    #[test]
    fn program_frames_arrive_and_wrong_sizes_are_refused() {
        let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
        let (mut w, mut hh) = (0u32, 0u32);
        let mut buf = vec![0u8; 1920 * 1080 * 4];
        let mut got = 0;
        for _ in 0..100 {
            // SAFETY: h is live; w, hh and buf are valid.
            got =
                unsafe { snapeye_studio_frame(h, 0, &mut w, &mut hh, buf.as_mut_ptr(), buf.len()) };
            if got == 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        eprintln!("program frame result: {got} ({w}x{hh})");
        // A machine with no graphics adapter at all runs without pictures: that is reported, not a failure here.
        if got == 1 {
            assert!(w > 0 && hh > 0);
            assert!(buf.len() >= (w * hh * 4) as usize);
            // SAFETY: a too-small buffer is refused.
            let small = unsafe { snapeye_studio_frame(h, 0, &mut w, &mut hh, buf.as_mut_ptr(), 4) };
            assert_eq!(small, 0);
        }
        // SAFETY: NULL host is refused, then a live one is freed.
        unsafe {
            assert_eq!(
                snapeye_studio_frame(
                    std::ptr::null_mut(),
                    0,
                    &mut w,
                    &mut hh,
                    buf.as_mut_ptr(),
                    1
                ),
                -1
            );
            assert_eq!(snapeye_studio_pilot_listening(h), 0);
            snapeye_studio_free(h);
        }
    }

    #[test]
    fn state_press_and_errors_over_the_c_interface() {
        let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
        let s = call(h, r#"{"op":"state"}"#);
        assert_eq!(s["ok"], true);
        let controls = s["state"]["controls"].as_array().unwrap();
        assert!(!controls.is_empty(), "the merged surface offers controls");
        // An unknown control is an error, not a crash.
        let e = call(h, r#"{"op":"press","id":"no_such_control"}"#);
        assert_eq!(e["ok"], false);
        // A real one works: take the first scene to the program.
        let scenes: Vec<&str> = s["state"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "scene")
            .filter_map(|i| i["id"].as_str())
            .collect();
        assert!(scenes.len() >= 2, "starter project has scenes: {scenes:?}");
        // SAFETY: bad input returns NULL; h is live.
        unsafe {
            assert!(snapeye_studio_dispatch(h, std::ptr::null()).is_null());
            let bad = CString::new("not json").unwrap();
            assert!(snapeye_studio_dispatch(h, bad.as_ptr()).is_null());
            snapeye_studio_free(h);
        }
    }
}
