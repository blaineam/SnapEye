//! The slide surface of the host: open a deck, draw slide N as a PNG, stage information as JSON.
//! Buffers are owned by Rust and freed with `se_buf_free`; a failure returns NULL or an empty buffer and
//! leaves its message for `se_last_error` on the same thread. No callbacks; a deck is safe to use from any
//! thread.

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use studio_slides::host::SlidesHost;

/// Bytes owned by Rust. `len == 0` means failure (see `se_last_error`).
#[repr(C)]
pub struct SeBuf {
    pub ptr: *mut u8,
    pub len: usize,
}

/// An open deck.
pub struct SeDeck(SlidesHost);

thread_local! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn fail(msg: impl Into<String>) {
    LAST_ERROR.with(|e| *e.borrow_mut() = msg.into());
}

fn buf(v: Vec<u8>) -> SeBuf {
    if v.is_empty() {
        return SeBuf {
            ptr: std::ptr::null_mut(),
            len: 0,
        };
    }
    let mut b = v.into_boxed_slice();
    let r = SeBuf {
        ptr: b.as_mut_ptr(),
        len: b.len(),
    };
    std::mem::forget(b);
    r
}

fn guarded<T>(default: T, f: impl FnOnce() -> Result<T, String>) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            fail(e);
            default
        }
        Err(_) => {
            fail("internal error while handling the deck");
            default
        }
    }
}

/// Open a deck from bytes: a .pptx, a PDF, a saved deck (JSON with `slides`) or the synthetic form
/// `{"titles":["One","Two"],"notes":["",""]}`. NULL on error.
///
/// # Safety
/// `bytes` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn se_deck_load(bytes: *const u8, len: usize) -> *mut SeDeck {
    if bytes.is_null() {
        fail("no data");
        return std::ptr::null_mut();
    }
    // SAFETY: caller contract.
    let data = unsafe { std::slice::from_raw_parts(bytes, len) };
    guarded(std::ptr::null_mut(), || {
        SlidesHost::load(data)
            .map(|h| Box::into_raw(Box::new(SeDeck(h))))
            .map_err(|e| e.to_string())
    })
}

/// Number of slides (0 for NULL).
///
/// # Safety
/// `d` must come from `se_deck_load` (or be NULL).
#[no_mangle]
pub unsafe extern "C" fn se_deck_count(d: *const SeDeck) -> usize {
    // SAFETY: caller contract.
    unsafe { d.as_ref() }.map(|d| d.0.count()).unwrap_or(0)
}

/// Slide `index` as PNG bytes, `w` x `h` pixels. Empty on error.
///
/// # Safety
/// `d` must come from `se_deck_load` (or be NULL).
#[no_mangle]
pub unsafe extern "C" fn se_deck_render_png(
    d: *const SeDeck,
    index: usize,
    w: u32,
    h: u32,
) -> SeBuf {
    // SAFETY: caller contract.
    let Some(d) = (unsafe { d.as_ref() }) else {
        fail("no deck");
        return buf(Vec::new());
    };
    buf(guarded(Vec::new(), || {
        d.0.render_png(index, w, h)
            .ok_or_else(|| format!("slide {index} at {w}x{h} cannot be drawn"))
    }))
}

/// Stage information for slide `index` as UTF-8 JSON:
/// `{"index":0,"count":3,"title":"..","next":"..|null","notes":"..","clicks":0}`. Empty on error.
///
/// # Safety
/// `d` must come from `se_deck_load` (or be NULL).
#[no_mangle]
pub unsafe extern "C" fn se_deck_stage_json(d: *const SeDeck, index: usize) -> SeBuf {
    // SAFETY: caller contract.
    let Some(d) = (unsafe { d.as_ref() }) else {
        fail("no deck");
        return buf(Vec::new());
    };
    buf(guarded(Vec::new(), || {
        d.0.stage_json(index)
            .map(String::into_bytes)
            .ok_or_else(|| format!("no slide {index}"))
    }))
}

/// The import report as UTF-8 JSON (`title`, `origin`, `aspect`, `warnings`, `report`). Empty on error.
///
/// # Safety
/// `d` must come from `se_deck_load` (or be NULL).
#[no_mangle]
pub unsafe extern "C" fn se_deck_report_json(d: *const SeDeck) -> SeBuf {
    // SAFETY: caller contract.
    let Some(d) = (unsafe { d.as_ref() }) else {
        fail("no deck");
        return buf(Vec::new());
    };
    buf(d.0.report_json().into_bytes())
}

/// The message of the last failure on this thread (UTF-8; empty if none).
#[no_mangle]
pub extern "C" fn se_last_error() -> SeBuf {
    buf(LAST_ERROR.with(|e| e.borrow().clone().into_bytes()))
}

/// Free a buffer returned by this library (an empty buffer is fine).
///
/// # Safety
/// `b` must come from this library and not have been freed.
#[no_mangle]
pub unsafe extern "C" fn se_buf_free(b: SeBuf) {
    if !b.ptr.is_null() && b.len > 0 {
        // SAFETY: made by `buf` from a boxed slice of exactly this length.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(b.ptr, b.len)) });
    }
}

/// Close a deck.
///
/// # Safety
/// `d` must come from `se_deck_load` (or be NULL) and not be freed twice.
#[no_mangle]
pub unsafe extern "C" fn se_deck_free(d: *mut SeDeck) {
    if !d.is_null() {
        // SAFETY: made by Box::into_raw in se_deck_load.
        drop(unsafe { Box::from_raw(d) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(b: SeBuf) -> String {
        // SAFETY: b is from this library.
        let s = unsafe { std::slice::from_raw_parts(b.ptr, b.len) }.to_vec();
        unsafe { se_buf_free(b) };
        String::from_utf8(s).unwrap()
    }

    #[test]
    fn load_frame_stage_and_errors_over_the_c_interface() {
        let json = br#"{"titles":["Welcome","Worship"],"notes":["hi",""]}"#;
        // SAFETY: valid pointers and lengths throughout.
        unsafe {
            let d = se_deck_load(json.as_ptr(), json.len());
            assert!(!d.is_null());
            assert_eq!(se_deck_count(d), 2);
            let png = se_deck_render_png(d, 0, 192, 108);
            assert!(png.len > 100);
            let bytes = std::slice::from_raw_parts(png.ptr, png.len).to_vec();
            se_buf_free(png);
            let f = studio_slides::Frame::from_png(&bytes).unwrap();
            assert_eq!((f.width, f.height), (192, 108));
            let st: serde_json::Value =
                serde_json::from_str(&text(se_deck_stage_json(d, 0))).unwrap();
            assert_eq!(st["title"], "Welcome");
            assert_eq!(st["next"], "Worship");
            assert_eq!(st["count"], 2);
            assert!(text(se_deck_report_json(d)).contains("Synthetic"));
            // errors: empty buffers plus a message
            assert_eq!(se_deck_render_png(d, 9, 10, 10).len, 0);
            assert!(text(se_last_error()).contains("slide 9"));
            assert_eq!(se_deck_stage_json(d, 9).len, 0);
            assert_eq!(se_deck_render_png(std::ptr::null(), 0, 10, 10).len, 0);
            se_deck_free(d);
            let bad = b"nonsense";
            assert!(se_deck_load(bad.as_ptr(), bad.len()).is_null());
            assert!(text(se_last_error()).contains("not a deck"));
            assert!(se_deck_load(std::ptr::null(), 0).is_null());
            se_buf_free(SeBuf {
                ptr: std::ptr::null_mut(),
                len: 0,
            });
            se_deck_free(std::ptr::null_mut());
        }
    }
}
