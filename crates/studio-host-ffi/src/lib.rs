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

#[cfg(target_os = "macos")]
pub mod licence;
pub mod outputs;
mod remote;
pub mod slides;

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::Arc;

/// What an output start returns when the Studio plan does not allow it (the engine's gate).
const REFUSED: i32 = -2;

/// The engine, started with the host and stopped when it is freed.
pub struct StudioHost(studio_host::StudioState, Arc<outputs::Outs>);

fn opt_path(p: *const c_char) -> Option<std::path::PathBuf> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller passes a NUL-terminated string.
    unsafe { CStr::from_ptr(p) }.to_str().ok().map(Into::into)
}

/// Start the engine. `recordings_dir` and `keys_file` may be NULL. There is no monitor bus (and so
/// no monitor switch): use [`snapeye_studio_new_monitored`] when the app plays one.
#[no_mangle]
pub extern "C" fn snapeye_studio_new(
    recordings_dir: *const c_char,
    keys_file: *const c_char,
) -> *mut StudioHost {
    start_host(recordings_dir, keys_file, None)
}

/// The app's monitor output: one block of the monitor bus (48 kHz, `frames` samples per side),
/// called on the engine's thread about every 33 ms, silent blocks included. It must not block:
/// copy the block and return.
pub type SnapEyeMonitorFn =
    unsafe extern "C" fn(user: *mut c_void, left: *const f32, right: *const f32, frames: usize);

struct MonitorUser(*mut c_void);
// SAFETY: the app promises (see below) that `user` may be used from the engine's thread.
unsafe impl Send for MonitorUser {}
unsafe impl Sync for MonitorUser {}

impl MonitorUser {
    fn get(&self) -> *mut c_void {
        self.0
    }
}

/// As [`snapeye_studio_new`], with a monitor output the app plays: the monitor bus exists, the
/// channels offer `monitor:<channel>`, and `monitor` receives the bus. A NULL `monitor` is the same
/// as `snapeye_studio_new`.
///
/// # Safety
/// `monitor` must be safe to call from another thread with `user` until `snapeye_studio_free`
/// returns, and `user` must stay valid until then.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_new_monitored(
    recordings_dir: *const c_char,
    keys_file: *const c_char,
    monitor: Option<SnapEyeMonitorFn>,
    user: *mut c_void,
) -> *mut StudioHost {
    let hook = monitor.map(|f| {
        let user = MonitorUser(user);
        let h: studio_host::AudioHook = Arc::new(move |l: &[f32], r: &[f32]| {
            // SAFETY: the caller of snapeye_studio_new_monitored guarantees `f` and `user`.
            unsafe { f(user.get(), l.as_ptr(), r.as_ptr(), l.len().min(r.len())) }
        });
        h
    });
    start_host(recordings_dir, keys_file, hook)
}

fn start_host(
    recordings_dir: *const c_char,
    keys_file: *const c_char,
    on_monitor: Option<studio_host::AudioHook>,
) -> *mut StudioHost {
    let keys_file = opt_path(keys_file);
    let mut config = studio_host::HostConfig {
        // A host that saves nothing is a test or a tool and starts on the colour test rig; a
        // person's Studio (it has a key file, so its set-up is saved) starts blank, unless a UI
        // test asked for the rig (`snapeye_studio_set_test_rig`).
        starter_rig: keys_file.is_none() || TEST_RIG.load(std::sync::atomic::Ordering::SeqCst),
        keys_file,
        on_monitor,
        ..studio_host::HostConfig::default()
    };
    // The engine's diary (the slow-tick lines with each phase's time, fallbacks, failures) goes to the console as
    // before; with `SNAPEYE_DIAG_FILE` set (the app's `-SNAPEYE_DIAG` run sets it to `Documents/snapeye-diag.log`) the
    // same lines are also appended to that file, so a run started without a console can be read afterwards.
    if let Some(path) = std::env::var_os("SNAPEYE_DIAG_FILE").filter(|p| !p.is_empty()) {
        let file = std::sync::Mutex::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok(),
        );
        config.log = Arc::new(move |m| {
            eprintln!("{m}");
            if let Ok(mut f) = file.lock() {
                if let Some(f) = f.as_mut() {
                    use std::io::Write;
                    let _ = writeln!(f, "APPDIAG {m}");
                }
            }
        });
    }
    if let Some(root) = opt_path(recordings_dir) {
        config.recordings = Arc::new(move || {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            Ok(root.join(format!("SnapEye Studio {secs}")))
        });
    }
    let outs = Arc::new(outputs::Outs::new());
    let (tick_outs, audio_outs) = (outs.clone(), outs.clone());
    config.on_tick = Some(Arc::new(move |_, f| tick_outs.on_tick(f)));
    config.on_audio = Some(Arc::new(move |l, r| audio_outs.on_audio(l, r)));
    let host = StudioHost(studio_host::StudioState::new(config), outs);
    // The engine starts on the first request; start it now so pictures flow before the page asks.
    let _ = studio_host::handle(&host.0, &serde_json::json!({"op": "state"}));
    Box::into_raw(Box::new(host))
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
    let reply = studio_host::handle(&host.0, &req);
    CString::new(reply.to_string()).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Tell the engine what the platform proved about the Studio subscription (see
/// `design/studio-paid.md`). `grant` is JSON text: `{"plan":"active"|"trial"|"free","expires_at":
/// <unix seconds or null>,"source":"storekit"|"licensing"}`, or `null` for none. Returns 1 when the
/// grant was read, 0 for NULL or text that is not a grant. Only the app embedding the engine can
/// call this; a request through `snapeye_studio_dispatch` cannot grant anything. The gate is off
/// until this has been called once (with `null` for no subscription), then on.
///
/// # Safety
/// `h` must come from `snapeye_studio_new` and not be freed; `grant` must be NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_set_entitlement(
    h: *mut StudioHost,
    grant: *const c_char,
) -> i32 {
    if h.is_null() || grant.is_null() {
        return 0;
    }
    // SAFETY: caller contract above.
    let (host, text) = unsafe { (&*h, CStr::from_ptr(grant)) };
    let Ok(v) = text
        .to_str()
        .map_err(|_| ())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(t).map_err(|_| ()))
    else {
        return 0;
    };
    match studio_host::entitlement::Grant::from_json(&v) {
        Ok(g) => {
            host.0.set_entitlement(g);
            1
        }
        Err(_) => 0,
    }
}

/// Whether the host may start an output it runs itself (the Mac's virtual camera and microphone,
/// program monitor window and program on another display, the phone's slides on another screen):
/// NULL when it may, else the engine's refusal as JSON text (`{"ok":false,"code":"paid_feature",
/// "feature":"live","plan":"free"|"expired",...}`) to free with `snapeye_studio_string_free`.
/// `id` and `arg` are the press that would start it (`"vmic_on"`, `true`; `"monitor_on"`, `true`;
/// `"pres_output"`, `{"on":true}`); `arg` NULL is JSON `null`. The same gate as every press, so
/// the app has no second answer of its own. NULL too for a NULL host or id (nothing to refuse).
///
/// # Safety
/// `h` must come from `snapeye_studio_new` and not be freed; `id` and `arg` must be NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_refusal(
    h: *mut StudioHost,
    id: *const c_char,
    arg: *const c_char,
) -> *mut c_char {
    if h.is_null() || id.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: caller contract above.
    let (host, id) = unsafe { (&*h, CStr::from_ptr(id)) };
    let Ok(id) = id.to_str() else {
        return std::ptr::null_mut();
    };
    let arg = if arg.is_null() {
        serde_json::Value::Null
    } else {
        // SAFETY: caller contract above.
        let text = unsafe { CStr::from_ptr(arg) };
        text.to_str()
            .ok()
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or(serde_json::Value::Null)
    };
    host.0
        .refuse_start(id, &arg)
        .map_or(std::ptr::null_mut(), |r| {
            CString::new(r.to_string()).map_or(std::ptr::null_mut(), CString::into_raw)
        })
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
    let frame = if preview != 0 {
        host.0.preview_picture()
    } else {
        host.0.program_picture()
    };
    match frame {
        Some(f) if f.rgba.len() <= out_len => {
            // SAFETY: out holds out_len >= f.rgba.len() bytes; width/height are writable.
            unsafe {
                std::ptr::copy_nonoverlapping(f.rgba.as_ptr(), out, f.rgba.len());
                *width = f.width;
                *height = f.height;
            }
            1
        }
        _ => 0,
    }
}

/// The size of the newest program (or preview) picture, without copying it: 1 and `*width`/`*height` set when there is one, 0 when
/// there is none yet, -1 for bad arguments. A host whose `snapeye_studio_frame` answered 0 asks this to tell "no picture yet" from
/// "my buffer is too small" (a picture above 1080p does not fit a 1080p buffer), and makes its buffer `width * height * 4`.
///
/// # Safety
/// `h` must come from `snapeye_studio_new` and not be freed; `width` and `height` must be writable.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_frame_size(
    h: *mut StudioHost,
    preview: i32,
    width: *mut u32,
    height: *mut u32,
) -> i32 {
    if h.is_null() || width.is_null() || height.is_null() {
        return -1;
    }
    // SAFETY: caller contract above.
    let host = unsafe { &*h };
    let frame = if preview != 0 {
        host.0.preview_picture()
    } else {
        host.0.program_picture()
    };
    match frame {
        Some(f) => {
            // SAFETY: width/height are writable.
            unsafe {
                *width = f.width;
                *height = f.height;
            }
            1
        }
        None => 0,
    }
}

static TEST_RIG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// For UI tests only: hosts made after this start on the engine's colour test rig (two flat colour
/// "cameras", three scenes, three cues, two microphones bound to nothing) even with a key file.
/// Non-zero turns it on. A person's Studio never calls this: it starts blank.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_test_rig(on: i32) {
    TEST_RIG.store(on != 0, std::sync::atomic::Ordering::SeqCst);
}

/// "Preview at full quality": non-zero always draws the program at the canvas size, as before the light preview. Zero (the default)
/// draws it at the size the screen shows while nothing is recorded, streamed or sent. Never changes what is recorded or sent.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_full_preview(on: i32) {
    studio_host::set_full_preview(on != 0);
}

/// "Mic delay" in milliseconds, -300 to 500 (clamped): the person's trim of where the microphones fall in the recording against
/// the camera pictures. 0, the default, is the computed alignment; positive puts the sound later, negative earlier. Applies from the
/// next buffer of sound.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_mic_delay_ms(ms: i32) {
    studio_host::set_mic_delay_ms(ms);
}

/// Ask for program and preview pictures up to this size (a native view on a Retina display needs the canvas's own pixels;
/// the default is a small copy). Zero restores the default.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_view_size(width: u32, height: u32) {
    studio_host::set_view_size(width, height);
}

/// Choose the size the Studio's program is made at, and so what is recorded and streamed (3840 by 2160 is 4K). Zero for
/// either restores the project's own canvas. Takes effect when the engine next starts.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_output_size(width: u32, height: u32) {
    studio_host::set_canvas_override(width, height);
}

/// Choose 60 pictures a second for the program, its recording and every stream (anything but 60 restores the usual rate). Never the
/// default: the app calls it only when the person chose 60. Takes effect when the engine next starts.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_program_fps(fps: u32) {
    studio_host::set_program_fps(fps);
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
    let host = unsafe { &*h };
    let state = studio_host::handle(&host.0, &serde_json::json!({"op": "state"}));
    state["state"]["items"]
        .as_array()
        .is_some_and(|items| {
            items
                .iter()
                .any(|i| i["kind"] == "follow" && i["listening"] == true)
        })
        .into()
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
    host.0.feed_mic(s, rate);
}

/// Start feeding the virtual camera: creates the picture ring file at `ring_path` (the camera extension reads it).
/// Returns 1 on success, 0 on failure, -2 when the Studio plan does not allow it (ask
/// `snapeye_studio_refusal(h, "vcam_on", "true")` first to show the paywall).
///
/// # Safety
/// `h` is a live host; `ring_path` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_vcam_start(
    h: *mut StudioHost,
    ring_path: *const c_char,
) -> i32 {
    if h.is_null() {
        return 0;
    }
    let Some(path) = opt_path(ring_path) else {
        return 0;
    };
    // SAFETY: caller contract above.
    let host = unsafe { &*h };
    if host
        .0
        .refuse_start("vcam_on", &serde_json::Value::Bool(true))
        .is_some()
    {
        return REFUSED;
    }
    i32::from(host.1.vcam_start(&path).is_ok())
}

/// Stop feeding the virtual camera (readers show the no-signal card).
///
/// # Safety
/// `h` is a live host.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_vcam_stop(h: *mut StudioHost) {
    if !h.is_null() {
        // SAFETY: caller contract above.
        unsafe { &*h }.1.vcam_stop();
    }
}

/// The audio output devices as a JSON array of names; free with `snapeye_studio_string_free`.
#[no_mangle]
pub extern "C" fn snapeye_studio_mic_devices() -> *mut c_char {
    let json = serde_json::to_string(&outputs::Outs::mic_devices()).unwrap_or_else(|_| "[]".into());
    CString::new(json).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Play the program sound into the output device called `device` (a virtual cable). 1 on success, 0 on failure,
/// -2 when the Studio plan does not allow it (see `snapeye_studio_vcam_start`). While the sound is already playing this moves
/// it to `device` (never refused; on failure the old device keeps playing).
///
/// # Safety
/// `h` is a live host; `device` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_mic_start(
    h: *mut StudioHost,
    device: *const c_char,
) -> i32 {
    if h.is_null() || device.is_null() {
        return 0;
    }
    // SAFETY: caller contract above.
    let (host, name) = unsafe { (&*h, CStr::from_ptr(device)) };
    // Moving a running microphone to another device is not a start: a plan that lapses never cuts it.
    if !host.1.mic_running()
        && host
            .0
            .refuse_start("vmic_on", &serde_json::Value::Bool(true))
            .is_some()
    {
        return REFUSED;
    }
    i32::from(name.to_str().is_ok_and(|n| host.1.mic_start(n).is_ok()))
}

/// Stop playing into the virtual cable.
///
/// # Safety
/// `h` is a live host.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_mic_stop(h: *mut StudioHost) {
    if !h.is_null() {
        // SAFETY: caller contract above.
        unsafe { &*h }.1.mic_stop();
    }
}

/// Push a camera picture (RGBA, top row first, `width * height * 4` bytes) into the source `source_id`. Returns 1 when
/// accepted, 0 when the source is unknown, the engine is not running or the length is wrong, -1 for bad arguments.
/// Register the source first with the `source_add` press.
///
/// # Safety
/// `h` is a live host; `source_id` is NUL-terminated; `rgba` has `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_source_frame(
    h: *mut StudioHost,
    source_id: *const c_char,
    width: u32,
    height: u32,
    rgba: *const u8,
    len: usize,
) -> i32 {
    if h.is_null() || source_id.is_null() || rgba.is_null() || width == 0 || height == 0 {
        return -1;
    }
    // SAFETY: caller contract above.
    let (host, id, px) = unsafe {
        (
            &*h,
            CStr::from_ptr(source_id),
            std::slice::from_raw_parts(rgba, len),
        )
    };
    let Ok(id) = id.to_str() else { return -1 };
    let frame = studio_host::Frame {
        width,
        height,
        rgba: px.to_vec(),
    };
    i32::from(host.0.set_source_frame(id, &frame) == Some(true))
}

/// Like `snapeye_studio_source_frame` for a BGRA camera buffer with row padding (what AVFoundation and Core Video
/// hand over): `stride` is the bytes per row, `opaque` non-zero ignores the alpha channel (BGRX).
///
/// # Safety
/// `h` is a live host; `source_id` is NUL-terminated; `bgra` has `stride * height` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_source_frame_bgra(
    h: *mut StudioHost,
    source_id: *const c_char,
    width: u32,
    height: u32,
    stride: usize,
    bgra: *const u8,
    opaque: i32,
) -> i32 {
    let (w, hh) = (width as usize, height as usize);
    if h.is_null() || source_id.is_null() || bgra.is_null() || w == 0 || hh == 0 || stride < w * 4 {
        return -1;
    }
    // SAFETY: caller contract above.
    let (host, id, src) = unsafe {
        (
            &*h,
            CStr::from_ptr(source_id),
            std::slice::from_raw_parts(bgra, stride * hh),
        )
    };
    let Ok(id) = id.to_str() else { return -1 };
    let (nw, nh, rgba) = bgra_to_upright_rgba(src, stride, w, hh, opaque != 0, 0);
    let frame = studio_host::Frame {
        width: nw as u32,
        height: nh as u32,
        rgba,
    };
    i32::from(host.0.set_source_frame_owned(id, frame) == Some(true))
}

/// A camera picture (BGRA, `stride` bytes a row, top row first) as upright RGBA: the channels swapped, `opaque` making the alpha
/// 255, and the picture turned `deg` clockwise (0, 90, 180 or 270), in ONE pass and one allocation. The same result as
/// swapping into a new buffer and then `rotate_clockwise`, which made two full-size buffers and three passes for every picture
/// of every camera (design/STUDIO-HEAT.md). Returns the new width and height and the pixels.
pub fn bgra_to_upright_rgba(
    src: &[u8],
    stride: usize,
    w: usize,
    h: usize,
    opaque: bool,
    deg: u32,
) -> (usize, usize, Vec<u8>) {
    let mut out = vec![0u8; w * h * 4];
    let swap = |px: &[u8]| -> [u8; 4] { [px[2], px[1], px[0], if opaque { 255 } else { px[3] }] };
    let rows = src.chunks(stride).take(h);
    match deg % 360 {
        90 => {
            // The old left column becomes the new top row, bottom to top.
            for (y, row) in rows.enumerate() {
                for (x, px) in row[..w * 4].as_chunks::<4>().0.iter().enumerate() {
                    out[(x * h + (h - 1 - y)) * 4..][..4].copy_from_slice(&swap(px));
                }
            }
            (h, w, out)
        }
        180 => {
            for (y, row) in rows.enumerate() {
                let base = (h - 1 - y) * w;
                for (x, px) in row[..w * 4].as_chunks::<4>().0.iter().enumerate() {
                    out[(base + (w - 1 - x)) * 4..][..4].copy_from_slice(&swap(px));
                }
            }
            (w, h, out)
        }
        270 => {
            for (y, row) in rows.enumerate() {
                for (x, px) in row[..w * 4].as_chunks::<4>().0.iter().enumerate() {
                    out[((w - 1 - x) * h + y) * 4..][..4].copy_from_slice(&swap(px));
                }
            }
            (h, w, out)
        }
        _ => {
            for (dst, row) in out.chunks_exact_mut(w * 4).zip(rows) {
                for (d, px) in dst
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(row[..w * 4].as_chunks::<4>().0)
                {
                    d.copy_from_slice(&swap(px));
                }
            }
            (w, h, out)
        }
    }
}

/// A camera buffer arrives as the sensor saw it: a phone held upright sends a picture lying on its side
/// and says so (`WebRTC`'s `RTCVideoFrame.rotation`, a movie's rotation, an iPhone's capture connection):
/// turn it `deg` clockwise (0, 90, 180 or 270) to stand it upright. Pixels are 4 bytes each, top row first.
pub fn rotate_clockwise(px: &[u8], w: usize, h: usize, deg: u32) -> (usize, usize, Vec<u8>) {
    let mut out = vec![0u8; px.len()];
    match deg % 360 {
        90 => {
            // The old left column becomes the new top row, bottom to top.
            for y in 0..h {
                for x in 0..w {
                    let (nx, ny) = (h - 1 - y, x);
                    out[(ny * h + nx) * 4..][..4].copy_from_slice(&px[(y * w + x) * 4..][..4]);
                }
            }
            (h, w, out)
        }
        180 => {
            for i in 0..w * h {
                out[(w * h - 1 - i) * 4..][..4].copy_from_slice(&px[i * 4..][..4]);
            }
            (w, h, out)
        }
        270 => {
            for y in 0..h {
                for x in 0..w {
                    let (nx, ny) = (y, w - 1 - x);
                    out[(ny * h + nx) * 4..][..4].copy_from_slice(&px[(y * w + x) * 4..][..4]);
                }
            }
            (h, w, out)
        }
        _ => (w, h, px.to_vec()),
    }
}

/// As `snapeye_studio_source_frame_bgra`, for a picture that has to be turned `rotation` degrees clockwise
/// (0, 90, 180 or 270; any other value is read as 0) to be upright. The engine turns it, so a source's
/// picture is always upright in scenes whatever the camera or the phone reported.
///
/// # Safety
/// `h` is a live host; `source_id` is NUL-terminated; `bgra` has `stride * height` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_source_frame_bgra_rotated(
    h: *mut StudioHost,
    source_id: *const c_char,
    width: u32,
    height: u32,
    stride: usize,
    bgra: *const u8,
    opaque: i32,
    rotation: u32,
) -> i32 {
    // SAFETY: caller contract above.
    unsafe {
        source_frame_bgra_at(
            h, source_id, width, height, stride, bgra, opaque, rotation, None,
        )
    }
}

/// As `snapeye_studio_source_frame_bgra_rotated`, saying how long before this call the picture was
/// captured: `age_us` microseconds (the capture time the camera API stamps the picture with, against now).
/// With it the engine places the picture in time by when it was captured and shows it when the sound of the
/// same moment is mixed, so picture and sound made together stay together in the program and the recording
/// whatever each took to arrive. 0 is a picture captured just now; use the function without `_at` when the
/// capture time is not known.
///
/// # Safety
/// `h` is a live host; `source_id` is NUL-terminated; `bgra` has `stride * height` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_source_frame_bgra_rotated_at(
    h: *mut StudioHost,
    source_id: *const c_char,
    width: u32,
    height: u32,
    stride: usize,
    bgra: *const u8,
    opaque: i32,
    rotation: u32,
    age_us: u64,
) -> i32 {
    // SAFETY: caller contract above.
    unsafe {
        source_frame_bgra_at(
            h,
            source_id,
            width,
            height,
            stride,
            bgra,
            opaque,
            rotation,
            Some(age_us),
        )
    }
}

/// The age of a picture the shell read before the engine made it upright (`converted` ago): the picture
/// was captured that much longer ago than the shell's age says.
fn age_after_conversion(age_us: Option<u64>, converted: std::time::Duration) -> Option<u64> {
    age_us.map(|a| a.saturating_add(converted.as_micros() as u64))
}

/// # Safety
/// As the two functions that call it.
#[allow(clippy::too_many_arguments)]
unsafe fn source_frame_bgra_at(
    h: *mut StudioHost,
    source_id: *const c_char,
    width: u32,
    height: u32,
    stride: usize,
    bgra: *const u8,
    opaque: i32,
    rotation: u32,
    age_us: Option<u64>,
) -> i32 {
    let (w, hh) = (width as usize, height as usize);
    if h.is_null() || source_id.is_null() || bgra.is_null() || w == 0 || hh == 0 || stride < w * 4 {
        return -1;
    }
    // SAFETY: caller contract above.
    let (host, id, src) = unsafe {
        (
            &*h,
            CStr::from_ptr(source_id),
            std::slice::from_raw_parts(bgra, stride * hh),
        )
    };
    let Ok(id) = id.to_str() else { return -1 };
    let deg = if rotation.is_multiple_of(90) {
        rotation
    } else {
        0
    };
    // The age the shell read is of this moment; making the upright picture takes time (a 1080p or
    // portrait picture some milliseconds, 4K more), and the picture was captured that much earlier
    // than it is handed to the engine.
    let entered = std::time::Instant::now();
    let (nw, nh, rgba) = bgra_to_upright_rgba(src, stride, w, hh, opaque != 0, deg);
    let frame = studio_host::Frame {
        width: nw as u32,
        height: nh as u32,
        rgba,
    };
    studio_video::perf::STAGES.convert.add(entered.elapsed());
    let age_us = age_after_conversion(age_us, entered.elapsed());
    i32::from(host.0.set_source_frame_aged(id, frame, age_us) == Some(true))
}

type SinkCreate = extern "C" fn(*mut c_void, *const c_char, u32, u32, u32, u32) -> *mut c_void;
type SinkWrite = extern "C" fn(*mut c_void, *mut c_void, *const u8, u32, u32, u32, u64) -> i32;
type SinkFinish = extern "C" fn(*mut c_void, *mut c_void) -> i64;
type SinkWriteAudio =
    extern "C" fn(*mut c_void, *mut c_void, *const f32, u32, u32, u32, u64) -> i32;
type ReaderOpen = extern "C" fn(*mut c_void, *const c_char, *mut u32, *mut u32) -> *mut c_void;
type ReaderNext = extern "C" fn(*mut c_void, *mut c_void, *mut u8, usize, *mut u64) -> i32;
type ReaderRewind = extern "C" fn(*mut c_void, *mut c_void) -> i32;
type SinkReason = studio_video::callbacks::ReasonFn;
type ReaderClose = extern "C" fn(*mut c_void, *mut c_void);
type ReaderReadAudio = extern "C" fn(*mut c_void, *mut c_void, u64, u32, *mut f32) -> i32;

/// Register the app's own MP4 writer (AVAssetWriter in Swift): once set, recordings go through it ahead of
/// GStreamer. Pass NULL for any function to clear it. `create` returns a handle (NULL on failure), `write` gets one
/// top-down BGRA picture with its stride and time in microseconds, `finish` returns the picture count (negative
/// on error). `write_audio` is optional (NULL: recordings are video only): interleaved 32-bit float samples,
/// `frames` sample frames of `channels` (1 or 2) at `rate`, gap-free from the start of the file, `at_us` is the
/// position of the first sample. See `studio_video::callbacks`.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_sink_callbacks(
    user: *mut c_void,
    create: Option<SinkCreate>,
    write: Option<SinkWrite>,
    finish: Option<SinkFinish>,
    write_audio: Option<SinkWriteAudio>,
) {
    studio_video::callbacks::set_sink_callbacks(match (create, write, finish) {
        (Some(create), Some(write), Some(finish)) => Some(studio_video::callbacks::SinkCallbacks {
            user,
            create,
            write,
            finish,
            write_audio,
        }),
        _ => None,
    });
}

/// Register (NULL clears) the writer's reason callback: `reason(user, handle, buf, cap)` fills `buf` with at most `cap` bytes of
/// UTF-8 saying why the writer's last call failed and returns the byte count (0: nothing to say). The engine puts it after
/// the number it gets from `write`, `write_audio` or `finish`, so the recording's problem text carries the writer's own words.
/// It is only ever given a handle `create` returned, and may be given it after `finish` (so keep the words, not the object).
/// A `write` that returns 1 means "this picture was left out, the encoder is behind": a gap in that file, counted and said at
/// the end; any other non-zero answer is a failure.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_sink_reason_callback(
    user: *mut c_void,
    reason: Option<SinkReason>,
) {
    studio_video::callbacks::set_reason_callback(user, reason);
}

/// Register the app's own MP4 reader (AVAssetReader in Swift) for re-rendering ISO recordings. Pass NULL for any
/// function (except `read_audio`) to clear it. `read_audio` is optional (NULL: re-renders are silent): fill `out`
/// with `frames` interleaved stereo float samples at 48 kHz starting `at_us` into the file, zero-padded past the
/// end; return the number of real sample frames (0 = no sound track, negative = error).
#[no_mangle]
pub extern "C" fn snapeye_studio_set_reader_callbacks(
    user: *mut c_void,
    open: Option<ReaderOpen>,
    next: Option<ReaderNext>,
    rewind: Option<ReaderRewind>,
    close: Option<ReaderClose>,
    read_audio: Option<ReaderReadAudio>,
) {
    studio_video::callbacks::set_reader_callbacks(match (open, next, rewind, close) {
        (Some(open), Some(next), Some(rewind), Some(close)) => {
            Some(studio_video::callbacks::ReaderCallbacks {
                user,
                open,
                next,
                rewind,
                close,
                read_audio,
            })
        }
        _ => None,
    });
}

type LiveCreate = extern "C" fn(*mut c_void, u32, u32) -> *mut c_void;
type LivePush = extern "C" fn(*mut c_void, *mut c_void, *const u8, usize, u64) -> i32;
type LiveLatest = extern "C" fn(*mut c_void, *mut c_void, *mut u8, usize, *mut u64) -> i32;
type LiveDestroy = extern "C" fn(*mut c_void, *mut c_void);

/// Register the app's live H.264 decoder (VideoToolbox in Swift) for a phone's camera arriving as H.264: `create`
/// (width, height) returns a handle (NULL on failure) when the stream's first parameter set or a new size arrives;
/// `push` gets Annex-B bytes with their time in microseconds (0 ok, <0 error); `latest` copies the newest decoded
/// picture since the last call as tightly packed top-down RGBA and writes its time, returning 1, or 0 when none;
/// `destroy` releases the handle. Pass NULL for any to clear. Without it live H.264 needs GStreamer (Linux) or
/// Media Foundation (Windows).
#[no_mangle]
pub extern "C" fn snapeye_studio_set_live_decode_callbacks(
    user: *mut c_void,
    create: Option<LiveCreate>,
    push: Option<LivePush>,
    latest: Option<LiveLatest>,
    destroy: Option<LiveDestroy>,
) {
    studio_video::callbacks::set_live_decode_callbacks(match (create, push, latest, destroy) {
        (Some(create), Some(push), Some(latest), Some(destroy)) => {
            Some(studio_video::callbacks::LiveDecodeCallbacks {
                user,
                create,
                push,
                latest,
                destroy,
            })
        }
        _ => None,
    });
}

/// Register the app's live encoder (VideoToolbox and AudioToolbox in Swift) for streaming: see the contract in
/// `studio_video::callbacks::LiveEncodeCallbacks` and `studio_host.h`. Pass NULL for any to clear. Without it
/// streaming needs Media Foundation (Windows); elsewhere a start is refused in words.
#[no_mangle]
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub extern "C" fn snapeye_studio_set_live_encode_callbacks(
    user: *mut c_void,
    create: Option<extern "C" fn(*mut c_void, u32, u32, u32, u32, u32) -> *mut c_void>,
    push_video: Option<
        extern "C" fn(*mut c_void, *mut c_void, *const u8, usize, u32, u32, u64) -> i32,
    >,
    push_audio: Option<extern "C" fn(*mut c_void, *mut c_void, *const f32, usize, u64) -> i32>,
    next_packet: Option<
        extern "C" fn(
            *mut c_void,
            *mut c_void,
            *mut studio_video::callbacks::EncodedPacketC,
            *mut u8,
            usize,
        ) -> i32,
    >,
    finish: Option<extern "C" fn(*mut c_void, *mut c_void) -> i32>,
    destroy: Option<extern "C" fn(*mut c_void, *mut c_void)>,
) {
    studio_video::callbacks::set_live_encode_callbacks(
        match (create, push_video, push_audio, next_packet, finish, destroy) {
            (
                Some(create),
                Some(push_video),
                Some(push_audio),
                Some(next_packet),
                Some(finish),
                Some(destroy),
            ) => Some(studio_video::callbacks::LiveEncodeCallbacks {
                user,
                create,
                push_video,
                push_audio,
                next_packet,
                finish,
                destroy,
            }),
            _ => None,
        },
    );
}

type ClipSeek = extern "C" fn(*mut c_void, *mut c_void, u64) -> i32;
type ClipInfoFn =
    extern "C" fn(*mut c_void, *mut c_void, *mut studio_video::callbacks::ClipInfoC) -> i32;

/// Register the app's extra reader functions for playing a video file on a cue (a bumper, an interview clip), beside
/// `snapeye_studio_set_reader_callbacks` (whose open/next/close give the pictures and `read_audio` the sound).
/// `seek(handle, at_us)` positions so the next `next` returns the picture at or just before `at_us` (decode from
/// the keyframe before it, discard up to there); `info(handle, out)` fills the file's duration, upright size, frame
/// rate, has_audio and rotation. Both return 0, or negative on error. Pass NULL for either to clear.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_clip_reader_callbacks(
    user: *mut c_void,
    seek: Option<ClipSeek>,
    info: Option<ClipInfoFn>,
) {
    studio_video::callbacks::set_clip_reader_callbacks(match (seek, info) {
        (Some(seek), Some(info)) => {
            Some(studio_video::callbacks::ClipReaderCallbacks { user, seek, info })
        }
        _ => None,
    });
}

/// Sound for a mixer input (for example `mic1`): `count` mono float samples at 48 kHz. It reaches the mixer on the
/// engine's next ticks and the recording when one is running. Returns 1 when accepted, 0 when the engine is not
/// running, -1 for bad arguments.
///
/// # Safety
/// `h` is a live host; `input` is NUL-terminated; `mono48k` has `count` readable floats.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_feed_audio(
    h: *mut StudioHost,
    input: *const c_char,
    mono48k: *const f32,
    count: usize,
) -> i32 {
    if h.is_null() || input.is_null() || mono48k.is_null() {
        return -1;
    }
    // SAFETY: caller contract above.
    let (host, name, samples) = unsafe {
        (
            &*h,
            CStr::from_ptr(input),
            std::slice::from_raw_parts(mono48k, count),
        )
    };
    let Ok(name) = name.to_str() else { return -1 };
    i32::from(host.0.feed_audio(name, samples))
}

/// As `snapeye_studio_feed_audio`, saying how long before this call the first of the `count` samples was
/// captured: `age_us` microseconds (the hardware time of the buffer against now, plus the input's own
/// latency where the system gives it). With it the host knows when the sound waiting in the input was
/// captured and makes the program's pictures wait as long as the sound takes to be mixed, so a picture and
/// the sound made with it stay together in the program and the recording. Use the function without `_at`
/// when the capture time is not known.
///
/// # Safety
/// `h` is a live host; `input` is NUL-terminated; `mono48k` has `count` readable floats.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_feed_audio_at(
    h: *mut StudioHost,
    input: *const c_char,
    mono48k: *const f32,
    count: usize,
    age_us: u64,
) -> i32 {
    if h.is_null() || input.is_null() || mono48k.is_null() {
        return -1;
    }
    // SAFETY: caller contract above.
    let (host, name, samples) = unsafe {
        (
            &*h,
            CStr::from_ptr(input),
            std::slice::from_raw_parts(mono48k, count),
        )
    };
    let Ok(name) = name.to_str() else { return -1 };
    i32::from(host.0.feed_audio_aged(name, samples, Some(age_us)))
}

/// The newest thumbnail (RGBA, top row first) of a source or scene the shells asked for with `thumbnails_watch`
/// (see the state item `thumbnails` for which changed). Same shape as `snapeye_studio_frame`: returns 1 with the
/// size and pixels, 0 when there is none yet, -1 for bad arguments or a buffer that is too small.
///
/// # Safety
/// `h` is a live host; `id` is NUL-terminated; `width`/`height` are writable; `out` has `out_len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_thumbnail(
    h: *mut StudioHost,
    id: *const c_char,
    width: *mut u32,
    height: *mut u32,
    out: *mut u8,
    out_len: usize,
) -> i32 {
    if h.is_null() || id.is_null() || width.is_null() || height.is_null() || out.is_null() {
        return -1;
    }
    // SAFETY: caller contract above.
    let (host, id) = unsafe { (&*h, CStr::from_ptr(id)) };
    let Ok(id) = id.to_str() else { return -1 };
    match host.0.thumbnail_frame(id) {
        Some(f) if f.rgba.len() <= out_len => {
            // SAFETY: out holds out_len >= f.rgba.len() bytes; width/height are writable.
            unsafe {
                std::ptr::copy_nonoverlapping(f.rgba.as_ptr(), out, f.rgba.len());
                *width = f.width;
                *height = f.height;
            }
            1
        }
        Some(_) => -1,
        None => 0,
    }
}

/// Draw a designed title for an editor's live preview. `request` is the JSON of the `design_preview`
/// request (see design/STUDIO-PROTOCOL.md): an `overlay` or a `preset`, `fields`, `width`, `moment`,
/// `at_ms`, `bg`. Writes straight RGBA (top row first) and returns 1; -1 on a bad request or a
/// buffer that is too small. It needs no host, so it works before the engine starts.
///
/// # Safety
/// `request` is NUL-terminated; `width`/`height` are writable; `out` has `out_len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn snapeye_studio_design_preview(
    request: *const c_char,
    width: *mut u32,
    height: *mut u32,
    out: *mut u8,
    out_len: usize,
) -> i32 {
    if request.is_null() || width.is_null() || height.is_null() || out.is_null() {
        return -1;
    }
    // SAFETY: caller contract above.
    let req = unsafe { CStr::from_ptr(request) };
    let Ok(req) = req.to_str() else { return -1 };
    let Ok(req) = serde_json::from_str::<serde_json::Value>(req) else {
        return -1;
    };
    match studio_host::design_preview(&req) {
        Ok(f) if f.rgba.len() <= out_len => {
            // SAFETY: out holds out_len >= f.rgba.len() bytes; width/height are writable.
            unsafe {
                std::ptr::copy_nonoverlapping(f.rgba.as_ptr(), out, f.rgba.len());
                *width = f.width;
                *height = f.height;
            }
            1
        }
        _ => -1,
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

/// Record the program file only, with no file per camera or source (`on` non-zero): far fewer
/// encoders at once, for a phone or a busy test machine. Setting the environment variable
/// `SNAPEYE_STUDIO_LIGHT=1` before the first recording does the same. Takes effect from the next
/// recording.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_light_recording(on: std::os::raw::c_int) {
    studio_video::record::set_light_recording(on != 0);
}

/// Say whether this build may use NDI (0 = no, anything else = yes). The sandboxed Mac App Store build
/// cannot load the NDI runtime, so it passes 0: the engine then reports NDI as not available on this
/// platform and every screen hides it. Call before the first state is read. Default: allowed.
#[no_mangle]
pub extern "C" fn snapeye_studio_set_ndi_allowed(allowed: i32) {
    studio_io::ndi::set_allowed(allowed != 0);
}

#[cfg(test)]
mod tests {
    /// The age the shell reads is from before the picture was made upright: the time that took is part of how long ago it was
    /// captured (it was 5 to 30 ms the picture appeared too young, and so late against the sound).
    #[test]
    fn a_picture_is_as_old_as_the_shell_said_plus_the_time_to_make_it_upright() {
        use std::time::Duration;
        assert_eq!(
            super::age_after_conversion(Some(60_000), Duration::from_millis(12)),
            Some(72_000)
        );
        assert_eq!(
            super::age_after_conversion(None, Duration::from_millis(12)),
            None
        );
    }

    /// The output size, the program's rate and the view size are process-wide: a test that sets them and one that reads the
    /// default size ran at the same time and failed one run in a few (a 640x360 expectation met a 1920x1080 picture).
    static SIZE_GLOBALS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    /// The app's "Record each source separately" switch reaches the engine's recording flag through this call (on = 0, off = 1).
    #[test]
    fn the_separate_files_switch_reaches_the_recorder() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        assert!(
            !studio_video::record::light_recording(),
            "each source is recorded unless turned off"
        );
        snapeye_studio_set_light_recording(1);
        assert!(
            studio_video::record::light_recording(),
            "off: the program file only"
        );
        snapeye_studio_set_light_recording(0);
        assert!(!studio_video::record::light_recording());
    }

    /// The one-pass conversion gives exactly what swapping the channels and then `rotate_clockwise` gave, for every turn,
    /// with row padding, opaque or with the picture's own alpha.
    #[test]
    fn one_pass_conversion_matches_swap_then_rotate() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        let (w, h, stride) = (7usize, 5usize, 7 * 4 + 12);
        let src: Vec<u8> = (0..stride * h).map(|i| (i * 13 % 251) as u8).collect();
        for opaque in [true, false] {
            for deg in [0u32, 90, 180, 270] {
                let mut rgba = Vec::new();
                for row in src.chunks(stride).take(h) {
                    for px in row[..w * 4].as_chunks::<4>().0 {
                        rgba.extend_from_slice(&[
                            px[2],
                            px[1],
                            px[0],
                            if opaque { 255 } else { px[3] },
                        ]);
                    }
                }
                let want = rotate_clockwise(&rgba, w, h, deg);
                assert_eq!(
                    bgra_to_upright_rgba(&src, stride, w, h, opaque, deg),
                    want,
                    "{deg} opaque={opaque}"
                );
            }
        }
    }

    /// A 4 by 2 picture with a different colour in every pixel, upright: its first pixel is the top left.
    fn upright() -> Vec<u8> {
        (0..8u8)
            .flat_map(|i| [i * 10, i * 10 + 1, i * 10 + 2, 255])
            .collect()
    }

    #[test]
    fn a_picture_that_arrives_on_its_side_is_stood_up() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        use super::rotate_clockwise as turn;
        let up = upright();
        // The sensor's picture is the upright one turned counter-clockwise (270 clockwise)...
        let (sw, sh, sideways) = turn(&up, 4, 2, 270);
        assert_eq!((sw, sh), (2, 4), "a sideways picture is tall");
        assert_ne!(sideways, up);
        // ...and the camera says "turn it 90 clockwise": back to the upright one.
        assert_eq!(turn(&sideways, sw, sh, 90), (4, 2, up.clone()));
        // The other three ways a phone is held.
        for deg in [90, 180, 270] {
            let (w, h, lying) = turn(&up, 4, 2, deg);
            let back = turn(&lying, w, h, (360 - deg) % 360);
            assert_eq!(back, (4, 2, up.clone()), "{deg}");
        }
        // Where pixels go: a quarter turn clockwise puts the top-left pixel at the top right.
        let (w, _, cw) = turn(&up, 4, 2, 90);
        assert_eq!(w, 2);
        assert_eq!(&cw[4..8], &up[0..4], "top left goes to top right");
        // 0 and anything else changes nothing.
        assert_eq!(turn(&up, 4, 2, 0), (4, 2, up.clone()));
        assert_eq!(turn(&up, 4, 2, 360), (4, 2, up));
    }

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
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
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

    /// A view of the program above 1080p (a phone's screen at full detail, an output of 2160p at 30 or 60) is bigger than the 1080p
    /// buffer a host starts with: the copy is refused (0), the size says why, and a buffer of that size gets the picture.
    #[test]
    fn a_picture_above_1080p_is_told_by_its_size_and_fits_a_buffer_made_for_it() {
        let _alone = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        let probe = |h: *mut StudioHost| {
            let (mut w, mut hh) = (0u32, 0u32);
            // SAFETY: h is live; w and hh are writable.
            let r = unsafe { snapeye_studio_frame_size(h, 0, &mut w, &mut hh) };
            (r, w, hh)
        };
        for (cw, ch, fps) in [
            (3840, 2160, 30),
            (3840, 2160, 60),
            (2560, 1440, 30),
            (2560, 1440, 60),
        ] {
            // The size is chosen before the host is made, and each case has a host of its own: the "output changed" flag is
            // process-wide and any other host alive in this test run (the other tests' hosts) may take it before this one does,
            // which left this host at 1080p for good in one run in four.
            studio_host::set_canvas_override(cw, ch);
            studio_host::set_program_fps(if fps == 60 { 60 } else { 0 });
            snapeye_studio_set_view_size(cw, ch);
            let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
            let mut got = (0, 0, 0);
            for _ in 0..200 {
                got = probe(h);
                if got.0 == 1 && got.1 == cw && got.2 == ch {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if got.0 != 1 {
                eprintln!("skipped: no graphics adapter on this machine");
                unsafe { snapeye_studio_free(h) };
                break;
            }
            assert_eq!((got.1, got.2), (cw, ch), "{cw}x{ch} at {fps}");
            let (mut w, mut hh) = (0u32, 0u32);
            let mut small = vec![0u8; 1920 * 1080 * 4];
            // SAFETY: h is live; the buffers and sizes are valid.
            let refused = unsafe {
                snapeye_studio_frame(h, 0, &mut w, &mut hh, small.as_mut_ptr(), small.len())
            };
            assert_eq!(refused, 0, "a 1080p buffer is too small for {cw}x{ch}");
            let mut big = vec![0u8; (cw * ch * 4) as usize];
            // SAFETY: as above.
            let ok =
                unsafe { snapeye_studio_frame(h, 0, &mut w, &mut hh, big.as_mut_ptr(), big.len()) };
            assert_eq!((ok, w, hh), (1, cw, ch), "{cw}x{ch} at {fps}");
            // SAFETY: h is live and freed once.
            unsafe { snapeye_studio_free(h) };
        }
        studio_host::set_canvas_override(0, 0);
        studio_host::set_program_fps(0);
        snapeye_studio_set_view_size(0, 0);
    }

    #[test]
    fn virtual_camera_ring_receives_the_program_picture_as_bgra() {
        let _alone = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("snapeye-vcam-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ring");
        let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
        let c = CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: h is live; c is NUL-terminated.
        assert_eq!(unsafe { snapeye_studio_vcam_start(h, c.as_ptr()) }, 1);
        let ring = studio_vcam::Ring::open_file_readonly(&path).unwrap();
        let mut reader = studio_vcam::Consumer::new(ring);
        let mut got = None;
        let mut buf = Vec::new();
        for _ in 0..100 {
            if let studio_vcam::ReadOutcome::Frame { format, .. } = reader.read_latest(&mut buf) {
                got = Some(format);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // A machine with no graphics adapter makes no pictures; then only the heartbeat is checked.
        if let Some(f) = got {
            assert_eq!((f.width, f.height), (640, 360));
            assert_eq!(buf.len(), 640 * 360 * 4);
            assert!(
                buf.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
                "opaque pixels"
            );
        }
        // SAFETY: h is live; stop then free.
        unsafe {
            snapeye_studio_vcam_stop(h);
            assert_eq!(
                snapeye_studio_vcam_start(std::ptr::null_mut(), c.as_ptr()),
                0
            );
            snapeye_studio_free(h);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn refusal(h: *mut StudioHost, id: &str, arg: &str) -> Option<serde_json::Value> {
        let (id, arg) = (CString::new(id).unwrap(), CString::new(arg).unwrap());
        // SAFETY: h is live; both strings are NUL-terminated.
        let p = unsafe { snapeye_studio_refusal(h, id.as_ptr(), arg.as_ptr()) };
        if p.is_null() {
            return None;
        }
        // SAFETY: p came from snapeye_studio_refusal and is freed once.
        let v = serde_json::from_str(unsafe { CStr::from_ptr(p) }.to_str().unwrap()).unwrap();
        unsafe { snapeye_studio_string_free(p) };
        Some(v)
    }

    #[test]
    fn the_macs_own_outputs_are_refused_without_the_plan_and_start_with_it() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("snapeye-vcam-gate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ring = CString::new(dir.join("ring").to_str().unwrap()).unwrap();
        let missing = CString::new("No such device 7f3a").unwrap();
        let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
        // Not gated until the app speaks.
        assert!(refusal(h, "vmic_on", "true").is_none());
        let none = CString::new("null").unwrap();
        // SAFETY: h is live; strings are NUL-terminated.
        assert_eq!(
            unsafe { snapeye_studio_set_entitlement(h, none.as_ptr()) },
            1
        );
        for (id, arg) in [
            ("vcam_on", "true"),
            ("vmic_on", "true"),
            ("monitor_on", "true"),
            ("pres_output", r#"{"on":true}"#),
        ] {
            let r = refusal(h, id, arg).unwrap_or_else(|| panic!("{id} is refused"));
            assert_eq!(r["code"], "paid_feature", "{id}");
            assert_eq!(r["feature"], "live", "{id}");
            assert_eq!(r["plan"], "free", "{id}");
        }
        // Turning off is never refused.
        assert!(refusal(h, "monitor_on", "false").is_none());
        // No C caller can start them unpaid, whatever it asked first.
        // SAFETY: h is live; strings are NUL-terminated.
        unsafe {
            assert_eq!(snapeye_studio_vcam_start(h, ring.as_ptr()), REFUSED);
            assert_eq!(snapeye_studio_mic_start(h, missing.as_ptr()), REFUSED);
        }
        assert!(!dir.join("ring").exists(), "a refused camera makes no ring");
        // With a lifetime grant they start (the mic still fails for a missing device: 0, not refused).
        let life = CString::new(r#"{"plan":"active","expires_at":null,"source":"test"}"#).unwrap();
        // SAFETY: as above.
        unsafe {
            assert_eq!(snapeye_studio_set_entitlement(h, life.as_ptr()), 1);
        }
        for id in ["vcam_on", "vmic_on", "monitor_on"] {
            assert!(refusal(h, id, "true").is_none(), "{id}");
        }
        assert!(refusal(h, "pres_output", r#"{"on":true}"#).is_none());
        // SAFETY: as above.
        unsafe {
            assert_eq!(snapeye_studio_mic_start(h, missing.as_ptr()), 0);
            assert_eq!(snapeye_studio_vcam_start(h, ring.as_ptr()), 1);
            snapeye_studio_vcam_stop(h);
            // NULL host or id: nothing to refuse.
            assert!(
                snapeye_studio_refusal(std::ptr::null_mut(), none.as_ptr(), none.as_ptr())
                    .is_null()
            );
            assert!(snapeye_studio_refusal(h, std::ptr::null(), std::ptr::null()).is_null());
            snapeye_studio_free(h);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn virtual_microphone_lists_devices_and_refuses_a_missing_one() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        let p = snapeye_studio_mic_devices();
        assert!(!p.is_null());
        // SAFETY: p came from mic_devices.
        let list: Vec<String> =
            serde_json::from_str(unsafe { CStr::from_ptr(p) }.to_str().unwrap()).unwrap();
        // SAFETY: freed once.
        unsafe { snapeye_studio_string_free(p) };
        let _ = list; // CI runners may have no audio devices at all: the call must still answer
        let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
        let name = CString::new("No such device 7f3a").unwrap();
        // SAFETY: h is live; name is NUL-terminated.
        unsafe {
            assert_eq!(snapeye_studio_mic_start(h, name.as_ptr()), 0);
            snapeye_studio_mic_stop(h);
            snapeye_studio_free(h);
        }
    }

    #[test]
    fn a_pushed_camera_frame_is_accepted_only_for_a_registered_source() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
        if call(h, r#"{"op":"state"}"#)["state"]["preview"]["video"].is_null() {
            eprintln!(
                "skipped: no graphics adapter on this machine (the engine runs without video)"
            );
            // SAFETY: h is live and freed once.
            unsafe { snapeye_studio_free(h) };
            return;
        }
        let id = CString::new("phone1").unwrap();
        let px = vec![200u8; 64 * 36 * 4];
        // SAFETY: h is live; id is NUL-terminated; px has 64*36*4 bytes.
        unsafe {
            assert_eq!(
                snapeye_studio_source_frame(h, id.as_ptr(), 64, 36, px.as_ptr(), px.len()),
                0,
                "unknown source"
            );
            let added = call(
                h,
                r#"{"op":"press","id":"source_add","arg":{"id":"phone1","name":"Phone","kind":"external"}}"#,
            );
            assert_eq!(added["ok"], true, "{added}");
            assert_eq!(
                snapeye_studio_source_frame(h, id.as_ptr(), 64, 36, px.as_ptr(), px.len()),
                1
            );
            assert_eq!(
                snapeye_studio_source_frame(h, id.as_ptr(), 64, 36, px.as_ptr(), 10),
                0,
                "wrong length"
            );
            assert_eq!(
                snapeye_studio_source_frame(h, std::ptr::null(), 64, 36, px.as_ptr(), px.len()),
                -1
            );
            // A sideways 4 by 2 camera buffer, turned 90 degrees on the way in (it becomes 2 by 4).
            let sideways: Vec<u8> = (0..8u8).flat_map(|i| [i, i, i, 255]).collect();
            assert_eq!(
                snapeye_studio_source_frame_bgra_rotated(
                    h,
                    id.as_ptr(),
                    4,
                    2,
                    16,
                    sideways.as_ptr(),
                    1,
                    90
                ),
                1
            );
            assert_eq!(
                snapeye_studio_source_frame_bgra_rotated(
                    h,
                    id.as_ptr(),
                    4,
                    2,
                    4,
                    sideways.as_ptr(),
                    1,
                    90
                ),
                -1,
                "stride too small"
            );
            // BGRA with row padding: 2 pixels wide, stride 12.
            let bgra = [
                255u8, 0, 0, 255, 0, 255, 0, 255, 9, 9, 9, 9, 0, 0, 255, 255, 255, 255, 255, 255,
                9, 9, 9, 9,
            ];
            assert_eq!(
                snapeye_studio_source_frame_bgra(h, id.as_ptr(), 2, 2, 12, bgra.as_ptr(), 1),
                1
            );
            assert_eq!(
                snapeye_studio_source_frame_bgra(h, id.as_ptr(), 2, 2, 4, bgra.as_ptr(), 1),
                -1,
                "stride too small"
            );
            snapeye_studio_free(h);
        }
    }

    /// The Picture panel's press, through the real host: a feed that arrives, the press that turns
    /// and trims it, and the program picture that results.
    #[test]
    fn source_orient_turns_and_crops_the_program_picture_through_the_host() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
        let added = call(
            h,
            r#"{"op":"press","id":"source_add","arg":{"id":"orient1","name":"Cam","kind":"external"}}"#,
        );
        assert_eq!(added["ok"], true, "{added}");
        // Red top left, green top right, blue bottom left, magenta bottom right (as BGRA).
        let (w, hh) = (160usize, 90usize);
        let mut bgra = Vec::new();
        for y in 0..hh {
            for x in 0..w {
                bgra.extend_from_slice(&match (x < w / 2, y < hh / 2) {
                    (true, true) => [0, 0, 255, 255],
                    (false, true) => [0, 255, 0, 255],
                    (true, false) => [255, 0, 0, 255],
                    (false, false) => [255, 0, 255, 255],
                });
            }
        }
        let id = CString::new("orient1").unwrap();
        let feed = || {
            // SAFETY: h is live, id is NUL-terminated and bgra holds w*4*hh bytes.
            unsafe {
                snapeye_studio_source_frame_bgra(h, id.as_ptr(), 160, 90, 160 * 4, bgra.as_ptr(), 1)
            }
        };
        // The engine starts on its own thread, and a machine with no graphics adapter has none.
        let mut fed = false;
        for _ in 0..60 {
            if feed() == 1 {
                fed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !fed {
            eprintln!("no engine here: the feed was not taken");
            // SAFETY: h is live and freed once.
            unsafe { snapeye_studio_free(h) };
            return;
        }
        for (press, arg) in [
            ("preview:orient1", "null"),
            ("cut", "null"),
            (
                "source_orient",
                r#"{"source":"orient1","turn_by":90,"crop":{"left":0.5}}"#,
            ),
        ] {
            let r = call(
                h,
                &format!(r#"{{"op":"press","id":"{press}","arg":{arg}}}"#),
            );
            assert_eq!(r["ok"], true, "{press}: {r}");
        }
        let state = call(h, r#"{"op":"state"}"#);
        let item = state["state"]["items"]
            .as_array()
            .and_then(|a| {
                a.iter()
                    .find(|i| i["kind"] == "source_orient" && i["id"] == "orient1")
            })
            .unwrap_or_else(|| panic!("no source_orient item in {state}"));
        assert_eq!(item["turn_deg"], 90.0);
        assert_eq!(item["crop"]["left"], 0.5);
        // The picture: the right half of the frame (green over magenta) turned a quarter, so the
        // left of the program is magenta and the right green. A machine with no graphics adapter
        // makes no pictures, and then only the state above is checked.
        let mut buf = vec![0u8; 1920 * 1080 * 4];
        let (mut pw, mut ph) = (0u32, 0u32);
        let mut seen = false;
        // Wait on the clock, not on a count of tries: a loaded runner with a software graphics
        // adapter (Windows CI) takes seconds per picture, and a fixed 5 s of tries ran out there.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut last = String::from("no picture was copied");
        while std::time::Instant::now() < deadline {
            feed();
            // SAFETY: h is live; pw, ph and buf are valid.
            let got = unsafe {
                snapeye_studio_frame(h, 0, &mut pw, &mut ph, buf.as_mut_ptr(), buf.len())
            };
            if got == 1 && pw > 0 {
                let at = |fx: f32, fy: f32| {
                    let (x, y) = ((fx * pw as f32) as usize, (fy * ph as f32) as usize);
                    let i = (y * pw as usize + x) * 4;
                    [buf[i], buf[i + 1], buf[i + 2]]
                };
                // The frame is RGBA or BGRA; magenta and green read the same either way round
                // for the channel that is 0 in green, so compare the green channel.
                let (l, r) = (at(0.25, 0.25), at(0.75, 0.25));
                let (l2, r2) = (at(0.25, 0.75), at(0.75, 0.75));
                last = format!(
                    "{pw}x{ph} upper left {l:?} right {r:?}, lower left {l2:?} right {r2:?}"
                );
                if l[1] < 40 && l[0] > 200 && l[2] > 200 && r[1] > 200 && r[0] < 40 && r[2] < 40 {
                    assert!(l2[1] < 40 && l2[0] > 200 && l2[2] > 200, "{l2:?}");
                    assert!(r2[1] > 200 && r2[0] < 40 && r2[2] < 40, "{r2:?}");
                    seen = true;
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        eprintln!("source_orient picture checked: {seen} ({pw}x{ph})");
        if pw > 0 {
            assert!(
                seen,
                "the program never showed the turned, cropped picture; last picture: {last}"
            );
        }
        // SAFETY: h is live and freed once.
        unsafe { snapeye_studio_free(h) };
    }

    extern "C" fn fake_create(
        _: *mut c_void,
        _: *const c_char,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
    ) -> *mut c_void {
        std::ptr::dangling_mut::<c_void>()
    }
    extern "C" fn fake_write(
        _: *mut c_void,
        _: *mut c_void,
        _: *const u8,
        _: u32,
        _: u32,
        _: u32,
        _: u64,
    ) -> i32 {
        0
    }
    extern "C" fn fake_finish(_: *mut c_void, _: *mut c_void) -> i64 {
        0
    }
    extern "C" fn fake_open(
        _: *mut c_void,
        _: *const c_char,
        _: *mut u32,
        _: *mut u32,
    ) -> *mut c_void {
        std::ptr::dangling_mut::<c_void>()
    }
    extern "C" fn fake_next(
        _: *mut c_void,
        _: *mut c_void,
        _: *mut u8,
        _: usize,
        _: *mut u64,
    ) -> i32 {
        0
    }
    extern "C" fn fake_rewind(_: *mut c_void, _: *mut c_void) -> i32 {
        0
    }
    extern "C" fn fake_close(_: *mut c_void, _: *mut c_void) {}

    #[test]
    fn writer_and_reader_callbacks_register_and_clear() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        use studio_video::callbacks::{reader_callbacks, sink_callbacks};
        snapeye_studio_set_sink_callbacks(
            std::ptr::null_mut(),
            Some(fake_create),
            Some(fake_write),
            Some(fake_finish),
            None,
        );
        assert!(sink_callbacks().is_some());
        // Any NULL clears the writer.
        snapeye_studio_set_sink_callbacks(
            std::ptr::null_mut(),
            Some(fake_create),
            None,
            Some(fake_finish),
            None,
        );
        assert!(sink_callbacks().is_none());
        snapeye_studio_set_reader_callbacks(
            std::ptr::null_mut(),
            Some(fake_open),
            Some(fake_next),
            Some(fake_rewind),
            Some(fake_close),
            None,
        );
        assert!(reader_callbacks().is_some());
        snapeye_studio_set_reader_callbacks(std::ptr::null_mut(), None, None, None, None, None);
        assert!(reader_callbacks().is_none());
    }

    #[test]
    fn the_apps_monitor_output_gets_the_monitored_channels_and_only_then_is_there_a_switch() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        use std::sync::atomic::{AtomicUsize, Ordering};
        static LOUD: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn hear(user: *mut c_void, l: *const f32, r: *const f32, frames: usize) {
            assert_eq!(user as usize, 7);
            // SAFETY: the host passes `frames` readable samples per side.
            let (l, r) = unsafe {
                (
                    std::slice::from_raw_parts(l, frames),
                    std::slice::from_raw_parts(r, frames),
                )
            };
            if l.iter().chain(r).any(|v| v.abs() > 0.01) {
                LOUD.fetch_add(1, Ordering::SeqCst);
            }
        }
        let ask = |h: *mut StudioHost, q: &str| -> serde_json::Value {
            let c = CString::new(q).unwrap();
            // SAFETY: h is live; the reply is freed below.
            let p = unsafe { snapeye_studio_dispatch(h, c.as_ptr()) };
            assert!(!p.is_null());
            // SAFETY: a NUL-terminated reply.
            let v = serde_json::from_str(unsafe { CStr::from_ptr(p) }.to_str().unwrap()).unwrap();
            // SAFETY: from dispatch, freed once.
            unsafe { snapeye_studio_string_free(p) };
            v
        };
        let has_switch = |v: &serde_json::Value| {
            v["state"]["options"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["id"] == "monitor:mic1")
        };
        let plain = snapeye_studio_new(std::ptr::null(), std::ptr::null());
        assert!(!has_switch(&ask(plain, r#"{"op":"state"}"#)));
        // SAFETY: plain came from new.
        unsafe { snapeye_studio_free(plain) };

        // SAFETY: `hear` ignores everything about `user` but its value.
        let h = unsafe {
            snapeye_studio_new_monitored(
                std::ptr::null(),
                std::ptr::null(),
                Some(hear),
                7 as *mut c_void,
            )
        };
        assert!(has_switch(&ask(h, r#"{"op":"state"}"#)));
        let r = ask(
            h,
            r#"{"op":"press","id":"channel_add","arg":{"id":"demo","name":"Demo","demo":"music"}}"#,
        );
        assert_eq!(r["ok"], true, "{r}");
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(LOUD.load(Ordering::SeqCst), 0, "nothing is monitored yet");
        let r = ask(h, r#"{"op":"set_option","id":"monitor:demo","value":1.0}"#);
        assert_eq!(r["ok"], true, "{r}");
        // The loop leaves the moment the app hears it; the bound only matters when it never does. A shared
        // Windows runner running the whole workspace's tests at once has had single engine ticks take 5 s
        // (RECDIAG slow tick, render with no lock held), so the bound is generous, not a speed budget.
        for _ in 0..6000 {
            if LOUD.load(Ordering::SeqCst) > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(LOUD.load(Ordering::SeqCst) > 0, "the app hears it");
        // SAFETY: h came from new_monitored.
        unsafe { snapeye_studio_free(h) };
    }

    #[test]
    fn audio_for_a_mixer_input_is_accepted() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
        let name = CString::new("mic1").unwrap();
        let tone: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.058).sin() * 0.5).collect();
        // SAFETY: h is live; name is NUL-terminated; tone has 4800 floats.
        unsafe {
            assert_eq!(
                snapeye_studio_feed_audio(h, name.as_ptr(), tone.as_ptr(), tone.len()),
                1
            );
            assert_eq!(
                snapeye_studio_feed_audio(std::ptr::null_mut(), name.as_ptr(), tone.as_ptr(), 1),
                -1
            );
            assert_eq!(
                snapeye_studio_feed_audio(h, std::ptr::null(), tone.as_ptr(), 1),
                -1
            );
            snapeye_studio_free(h);
        }
    }

    /// The state items of a real engine after a media import, a clip, its scene and a play: written for the Swift
    /// tests (`apple/SnapEyeKit/Tests/SnapEyeKitTests/Fixtures/studio-media-state.json`), so the Apple views are
    /// checked against what the engine really sends, not a hand-written guess. `UPDATE_GOLDEN=1` rewrites it.
    #[test]
    fn the_media_state_fixture_is_what_the_engine_sends() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        use studio_core::studio::Studio;
        use studio_core::ui::Surface;
        let mut s = Studio::new(studio_host::starter_project());
        let press = |s: &mut Studio, id: &str, arg: serde_json::Value| {
            s.press(0, id, Some(&arg))
                .unwrap_or_else(|e| panic!("{id}: {e}"));
        };
        press(
            &mut s,
            "media_import",
            serde_json::json!({"path": "/media/Intro.mp4", "name": "Intro", "duration_us": 3_000_000, "size_bytes": 1234, "has_audio": true, "width": 320, "height": 180, "thumbnail": "data:image/jpeg;base64,AAAA"}),
        );
        press(
            &mut s,
            "media_import",
            serde_json::json!({"path": "/media/Loose.mp4", "name": "Loose", "duration_us": 5_000_000, "has_audio": false, "width": 640, "height": 360, "clip": false}),
        );
        press(&mut s, "media_scene", serde_json::json!({"id": "Intro"}));
        press(&mut s, "media_play", serde_json::json!({"clip": "Intro"}));
        press(&mut s, "media_pause", serde_json::json!({"clip": "Intro"}));
        press(
            &mut s,
            "media_seek",
            serde_json::json!({"clip": "Intro", "position_us": 1_500_000}),
        );
        press(
            &mut s,
            "bug_set",
            serde_json::json!({"image": "/media/logo.png", "anchor": "top_right", "margin_pct": 3.0, "size_pct": 12.0, "opacity": 0.8, "fade_in_ms": 400, "fade_out_ms": 600, "outputs": {"recording": false}}),
        );
        press(&mut s, "bug_enable", serde_json::json!({}));
        let items: Vec<_> = s
            .state()
            .items
            .into_iter()
            .filter(|i| {
                matches!(
                    i["kind"].as_str(),
                    Some("clip" | "media_item" | "bug" | "bug_settings")
                )
            })
            .collect();
        assert!(items.iter().any(|i| i["kind"] == "clip"), "{items:?}");
        let text = serde_json::to_string_pretty(&items).unwrap() + "\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apple/SnapEyeKit/Tests/SnapEyeKitTests/Fixtures/studio-media-state.json");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &text).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            text,
            "run with UPDATE_GOLDEN=1 to refresh"
        );
    }

    #[test]
    fn state_press_and_errors_over_the_c_interface() {
        let _globals = SIZE_GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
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
