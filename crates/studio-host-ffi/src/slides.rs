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

// ---- screens: a native shell registers a display it can reach -----------------------------------------------

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use studio_slides::output::{OutputError, PresentationOutput};

/// Draw one picture on the screen: `rgba` is `w * h * 4` bytes, straight (not premultiplied) alpha, top row
/// first, valid only during the call. Return 0 when shown, anything else when the screen is gone.
pub type SePresentFn =
    extern "C" fn(user: *mut c_void, w: u32, h: u32, rgba: *const u8, seq: u64) -> i32;
/// Flash (on = 1) or stop flashing (on = 0) the screen's own number.
pub type SeIdentifyFn = extern "C" fn(user: *mut c_void, on: i32);

struct CScreen {
    user: *mut c_void,
    present: SePresentFn,
    identify: Option<SeIdentifyFn>,
    size: Arc<(AtomicU32, AtomicU32)>,
    label: String,
}

// SAFETY: the shell promises `user` and both functions may be used from any thread (see studio_host.h).
unsafe impl Send for CScreen {}

impl PresentationOutput for CScreen {
    fn label(&self) -> String {
        self.label.clone()
    }
    fn size(&self) -> (u32, u32) {
        (
            self.size.0.load(Ordering::Relaxed),
            self.size.1.load(Ordering::Relaxed),
        )
    }
    fn present(&mut self, f: &studio_slides::Frame, seq: u64) -> Result<(), OutputError> {
        if (self.present)(self.user, f.width, f.height, f.rgba.as_ptr(), seq) == 0 {
            Ok(())
        } else {
            Err(OutputError::Closed)
        }
    }
    fn identify(&mut self, on: bool) -> Result<(), OutputError> {
        if let Some(f) = self.identify {
            f(self.user, on as i32);
        }
        Ok(())
    }
}

type Sizes = std::collections::HashMap<String, Arc<(AtomicU32, AtomicU32)>>;
static SIZES: Mutex<Option<Sizes>> = Mutex::new(None);

fn cstr(p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller passes a NUL-terminated string.
    unsafe { CStr::from_ptr(p) }
        .to_str()
        .ok()
        .map(str::to_owned)
}

/// Register a screen. `kind` is "display" (a monitor or window; it can identify itself), "ndi", "cast" or
/// "browser"; `content` is "slides" (the audience picture), "stage" or "key". `w` x `h` is the screen's size in
/// pixels; the picture is drawn at that size. 0 on success.
#[no_mangle]
pub extern "C" fn se_screen_register(
    id: *const c_char,
    name: *const c_char,
    kind: *const c_char,
    content: *const c_char,
    w: u32,
    h: u32,
    user: *mut c_void,
    present: Option<SePresentFn>,
    identify: Option<SeIdentifyFn>,
) -> i32 {
    let (Some(id), Some(name), Some(kind), Some(content), Some(present)) =
        (cstr(id), cstr(name), cstr(kind), cstr(content), present)
    else {
        fail("a screen needs an id, a name, a kind, a content and a present function");
        return 1;
    };
    if w == 0 || h == 0 {
        fail("a screen needs a size");
        return 1;
    }
    let size = Arc::new((AtomicU32::new(w), AtomicU32::new(h)));
    if let Ok(mut s) = SIZES.lock() {
        s.get_or_insert_with(Default::default)
            .insert(id.clone(), size.clone());
    }
    let label = name.clone();
    let user = user as usize;
    studio_host::present::register_screen(
        &id,
        &name,
        &kind,
        &content,
        Box::new(move || {
            Ok(Box::new(CScreen {
                user: user as *mut c_void,
                present,
                identify,
                size: size.clone(),
                label: label.clone(),
            }))
        }),
    );
    0
}

/// The screen changed size (its window was resized, the resolution changed): the next picture is drawn at
/// the new size.
#[no_mangle]
pub extern "C" fn se_screen_resize(id: *const c_char, w: u32, h: u32) {
    let Some(id) = cstr(id) else {
        return;
    };
    if let Ok(s) = SIZES.lock() {
        if let Some(sz) = s.as_ref().and_then(|m| m.get(&id)) {
            sz.0.store(w.max(1), Ordering::Relaxed);
            sz.1.store(h.max(1), Ordering::Relaxed);
        }
    }
}

/// The screen went away (unplugged, closed). Its output stops and it disappears from the list. After this
/// returns the shell may free `user`; a picture already being drawn has finished.
#[no_mangle]
pub extern "C" fn se_screen_unregister(id: *const c_char) {
    let Some(id) = cstr(id) else {
        return;
    };
    if let Ok(mut s) = SIZES.lock() {
        if let Some(m) = s.as_mut() {
            m.remove(&id);
        }
    }
    studio_host::present::unregister_screen(&id);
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
        let json = br#"{"titles":["Welcome","Warm-up"],"notes":["hi",""]}"#;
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
            assert_eq!(st["next"], "Warm-up");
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

    use std::sync::atomic::AtomicUsize;

    struct Seen {
        shown: AtomicUsize,
        last: Mutex<(u32, u32, usize)>,
        flashing: AtomicUsize,
    }

    extern "C" fn on_present(user: *mut c_void, w: u32, h: u32, rgba: *const u8, _seq: u64) -> i32 {
        // SAFETY: `user` is the `Seen` the test keeps alive; rgba is w*h*4 bytes during the call.
        let s = unsafe { &*(user as *const Seen) };
        let px = unsafe { std::slice::from_raw_parts(rgba, (w * h * 4) as usize) };
        *s.last.lock().unwrap() = (w, h, px.iter().filter(|b| **b != 0).count());
        s.shown.fetch_add(1, Ordering::SeqCst);
        0
    }

    extern "C" fn on_identify(user: *mut c_void, on: i32) {
        // SAFETY: as above.
        let s = unsafe { &*(user as *const Seen) };
        s.flashing.store(on as usize, Ordering::SeqCst);
    }

    #[test]
    fn a_shell_registers_a_screen_through_the_c_interface() {
        use serde_json::json;
        use studio_core::ui::{dispatch, Surface};
        use studio_host::present::PresentationSurface;
        use studio_pilot::host::PilotHost;
        let seen = Arc::new(Seen {
            shown: AtomicUsize::new(0),
            last: Mutex::new((0, 0, 0)),
            flashing: AtomicUsize::new(0),
        });
        let user = Arc::as_ptr(&seen) as *mut c_void;
        let c = |s: &str| std::ffi::CString::new(s).unwrap();
        let (id, name, kind, content) = (
            c("ffi-screen"),
            c("Screen 2 (ffi)"),
            c("display"),
            c("slides"),
        );
        assert_eq!(
            se_screen_register(
                id.as_ptr(),
                name.as_ptr(),
                kind.as_ptr(),
                content.as_ptr(),
                320,
                180,
                user,
                Some(on_present),
                Some(on_identify)
            ),
            0
        );
        assert_eq!(
            se_screen_register(
                std::ptr::null(),
                name.as_ptr(),
                kind.as_ptr(),
                content.as_ptr(),
                1,
                1,
                user,
                Some(on_present),
                None
            ),
            1
        );

        let host = Arc::new(Mutex::new(PilotHost::default()));
        let mut pres = PresentationSurface::new(host);
        let tick = pres.ticker();
        let go = |p: &mut PresentationSurface, id: &str, arg: serde_json::Value| {
            let v = dispatch(p, 1_000_000, &json!({"op": "press", "id": id, "arg": arg}));
            assert_eq!(v["ok"], true, "{id}: {v}");
            v["state"]["items"][0].clone()
        };
        let s = go(&mut pres, "pres_announce_add", json!("Hello screen"));
        let o = s["outputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == "ffi-screen")
            .expect("listed")
            .clone();
        assert_eq!(
            (o["name"].as_str(), o["kind"].as_str()),
            (Some("Screen 2 (ffi)"), Some("display"))
        );
        go(
            &mut pres,
            "pres_output",
            json!({"id": "ffi-screen", "on": true}),
        );
        go(&mut pres, "pres_step", json!(1));
        tick.tick(2_000_000);
        assert!(seen.shown.load(Ordering::SeqCst) >= 1);
        let (w, h, ink) = *seen.last.lock().unwrap();
        assert_eq!((w, h), (320, 180));
        assert!(ink > 0);

        // resized: the next picture is drawn at the new size
        se_screen_resize(id.as_ptr(), 640, 360);
        go(&mut pres, "pres_announce_add", json!("Another"));
        go(&mut pres, "pres_step", json!(1));
        tick.tick(3_000_000);
        let (w2, h2, _) = *seen.last.lock().unwrap();
        assert_eq!((w2, h2), (640, 360));

        go(&mut pres, "pres_identify", json!("ffi-screen"));
        assert_eq!(seen.flashing.load(Ordering::SeqCst), 1);
        go(&mut pres, "pres_identify_stop", serde_json::Value::Null);
        assert_eq!(seen.flashing.load(Ordering::SeqCst), 0);

        // unplugged: gone from the list
        se_screen_unregister(id.as_ptr());
        let st = pres.state().items[0].clone();
        assert!(st["outputs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["id"] != "ffi-screen"));
    }
}
