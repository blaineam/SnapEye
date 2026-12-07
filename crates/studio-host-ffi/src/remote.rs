//! The phone remote for a native shell (the Mac app): the Rust server does TLS, pairing, the list of
//! phones, the limits, the allow-list and the scrubbing; the app only answers three questions.
#![allow(clippy::missing_safety_doc)] // the contract is one, stated here: strings are NUL-terminated
                                      // or NULL, and `r` comes from `snapeye_remote_start`, not stopped.

use serde_json::{json, Value};
use snapeye_remote::{Controller, Options, Remote};
use std::ffi::{c_char, c_void, CStr, CString};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// `what` is "state", "press" or "studio"; `body` is JSON. Answer with `snapeye_remote_reply`.
pub type SnapEyeRemoteHandler = unsafe extern "C" fn(
    user: *mut c_void,
    what: *const c_char,
    body: *const c_char,
    reply_to: *mut c_void,
);

/// Called once, when the server will never call the handler again.
pub type SnapEyeRemoteRelease = unsafe extern "C" fn(user: *mut c_void);

struct Shell {
    handler: SnapEyeRemoteHandler,
    release: Option<SnapEyeRemoteRelease>,
    user: usize,
}

/// The shell goes when the last connection that could call it has ended, which can be after
/// `snapeye_remote_stop` has returned.
impl Drop for Shell {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            // SAFETY: the app's function for its own pointer, called exactly once.
            unsafe { release(self.user as *mut c_void) };
        }
    }
}

impl Shell {
    fn ask(&self, what: &str, body: &Value) -> Value {
        let (Ok(what), Ok(body)) = (CString::new(what), CString::new(body.to_string())) else {
            return Value::Null;
        };
        let mut reply: Option<String> = None;
        // SAFETY: the app's function; the strings and `reply` live until it returns.
        unsafe {
            (self.handler)(
                self.user as *mut c_void,
                what.as_ptr(),
                body.as_ptr(),
                std::ptr::from_mut(&mut reply).cast(),
            );
        }
        reply
            .and_then(|r| serde_json::from_str(&r).ok())
            .unwrap_or_else(|| json!({"ok": false, "error": "the app did not answer"}))
    }
}

impl Controller for Shell {
    fn state(&self) -> Value {
        self.ask("state", &json!({}))
    }
    fn press(&self, id: &str) -> Result<(), String> {
        let r = self.ask("press", &json!({"id": id}));
        if r["ok"] == true {
            Ok(())
        } else {
            Err(r["error"]
                .as_str()
                .unwrap_or("that did not work")
                .to_owned())
        }
    }
    fn studio(&self, request: &Value) -> Value {
        self.ask("studio", request)
    }
}

/// Hand the answer back; call it from inside the handler, once.
#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_reply(reply_to: *mut c_void, json: *const c_char) {
    if let (Some(slot), Some(text)) = (
        // SAFETY: `reply_to` is the pointer the handler was given and is still inside that call.
        unsafe { reply_to.cast::<Option<String>>().as_mut() },
        unsafe { text(json) },
    ) {
        *slot = Some(text);
    }
}

pub struct SnapEyeRemote(Remote);

static LAST_ERROR: Mutex<String> = Mutex::new(String::new());

unsafe fn text(p: *const c_char) -> Option<String> {
    // SAFETY: NULL or NUL-terminated (the caller's contract).
    (!p.is_null())
        .then(|| unsafe { CStr::from_ptr(p) })
        .and_then(|s| s.to_str().ok())
        .map(str::to_owned)
}

fn give(s: String) -> *mut c_char {
    CString::new(s).map_or(std::ptr::null_mut(), CString::into_raw)
}

fn fail(e: String) {
    *LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = e;
}

/// 1, or 0 with the reason in `snapeye_remote_last_error`.
fn done(result: Result<(), String>) -> i32 {
    match result {
        Ok(()) => 1,
        Err(e) => {
            fail(e);
            0
        }
    }
}

fn files(config_dir: &str) -> (PathBuf, PathBuf) {
    let dir = PathBuf::from(config_dir);
    (dir.join("remote-devices.json"), dir.join("remote-identity"))
}

/// Open the door on every interface. NULL on failure: see `snapeye_remote_last_error`.
#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_start(
    config_dir: *const c_char,
    computer_name: *const c_char,
    local_name: *const c_char,
    port: u16,
    handler: Option<SnapEyeRemoteHandler>,
    release: Option<SnapEyeRemoteRelease>,
    user: *mut c_void,
) -> *mut SnapEyeRemote {
    // SAFETY: the module's contract.
    let (Some(dir), Some(handler)) = (unsafe { text(config_dir) }, handler) else {
        fail("a settings folder and a handler are needed".into());
        if let Some(release) = release {
            // SAFETY: nothing was kept; the pointer goes straight back.
            unsafe { release(user) };
        }
        return std::ptr::null_mut();
    };
    let (devices_file, key_file) = files(&dir);
    let options = Options {
        addr: SocketAddr::from(([0, 0, 0, 0], port)),
        devices_file,
        identity: studio_io::remote_identity::remote_identity(key_file),
        // SAFETY: the module's contract.
        computer_name: unsafe { text(computer_name) }.unwrap_or_else(|| "SnapEye".into()),
        // SAFETY: the module's contract.
        local_name: unsafe { text(local_name) },
    };
    let shell = Shell {
        handler,
        release,
        user: user as usize,
    };
    match Remote::start(options, Arc::new(shell)) {
        Ok(r) => Box::into_raw(Box::new(SnapEyeRemote(r))),
        Err(e) => {
            fail(e);
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn snapeye_remote_last_error() -> *mut c_char {
    give(LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_stop(r: *mut SnapEyeRemote) {
    if !r.is_null() {
        // SAFETY: the module's contract.
        drop(unsafe { Box::from_raw(r) });
    }
}

/// For a remote that will not start because its saved key or phone list is damaged: remove both.
#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_forget(config_dir: *const c_char) -> i32 {
    // SAFETY: the module's contract.
    let Some(dir) = (unsafe { text(config_dir) }) else {
        return 0;
    };
    let (devices_file, key_file) = files(&dir);
    let identity = studio_io::remote_identity::remote_identity(key_file);
    match snapeye_remote::forget_everything(&devices_file, identity.as_ref()) {
        Ok(()) => 1,
        Err(e) => {
            fail(e);
            0
        }
    }
}

unsafe fn remote<'a>(r: *mut SnapEyeRemote) -> Option<&'a Remote> {
    // SAFETY: the module's contract.
    unsafe { r.as_ref() }.map(|r| &r.0)
}

/// `{"link","qr_svg","expires_in"}` for a new code, or `{"error"}`.
#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_pair_code(r: *mut SnapEyeRemote) -> *mut c_char {
    // SAFETY: the module's contract.
    let Some(r) = (unsafe { remote(r) }) else {
        return std::ptr::null_mut();
    };
    give(
        match r.pair_code() {
            Ok(c) => json!({"link": c.link, "qr_svg": snapeye_remote::qr_svg(&c.link),
                            "expires_in": c.expires_in}),
            Err(e) => json!({"error": e}),
        }
        .to_string(),
    )
}

#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_cancel_code(r: *mut SnapEyeRemote) {
    // SAFETY: the module's contract.
    if let Some(r) = unsafe { remote(r) } {
        r.cancel_code();
    }
}

/// `{"name","number"}` of the phone waiting for Allow, or `null`.
#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_pending(r: *mut SnapEyeRemote) -> *mut c_char {
    // SAFETY: the module's contract.
    let pending = unsafe { remote(r) }.and_then(Remote::pending);
    give(json!(pending).to_string())
}

#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_answer(
    r: *mut SnapEyeRemote,
    number: *const c_char,
    allow: i32,
) {
    // SAFETY: the module's contract.
    if let (Some(r), Some(number)) = (unsafe { remote(r) }, unsafe { text(number) }) {
        r.answer(&number, allow != 0);
    }
}

/// 1 once if a code that had been used was tried again.
#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_reused(r: *mut SnapEyeRemote) -> i32 {
    // SAFETY: the module's contract.
    i32::from(unsafe { remote(r) }.is_some_and(Remote::take_reused_warning))
}

/// `[{"id","name","paired_at","last_used"}]`.
#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_devices(r: *mut SnapEyeRemote) -> *mut c_char {
    // SAFETY: the module's contract.
    let devices = unsafe { remote(r) }
        .map(Remote::devices)
        .unwrap_or_default();
    give(json!(devices).to_string())
}

#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_revoke(
    r: *mut SnapEyeRemote,
    device_id: *const c_char,
) -> i32 {
    // SAFETY: the module's contract.
    match (unsafe { remote(r) }, unsafe { text(device_id) }) {
        (Some(r), Some(id)) => done(r.revoke(&id)),
        _ => 0,
    }
}

#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_remove_all(r: *mut SnapEyeRemote) -> i32 {
    // SAFETY: the module's contract.
    unsafe { remote(r) }.map_or(0, |r| done(r.remove_all()))
}

/// A new key for this computer, and no paired phones.
#[no_mangle]
pub unsafe extern "C" fn snapeye_remote_reset(r: *mut SnapEyeRemote) -> i32 {
    // SAFETY: the module's contract.
    unsafe { remote(r) }.map_or(0, |r| done(r.reset()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snapeye_remote::test_client::Client;

    unsafe extern "C" fn app(
        _: *mut c_void,
        what: *const c_char,
        _: *const c_char,
        reply_to: *mut c_void,
    ) {
        // SAFETY: the server's strings.
        let what = unsafe { CStr::from_ptr(what) }.to_str().unwrap();
        let answer = match what {
            "state" => c"{\"title\":\"Mac\",\"controls\":[]}",
            _ => c"{\"ok\":true}",
        };
        // SAFETY: inside the handler's call.
        unsafe { snapeye_remote_reply(reply_to, answer.as_ptr()) };
    }

    fn taken(p: *mut c_char) -> Value {
        // SAFETY: a string this module gave.
        let s = unsafe { CString::from_raw(p) }.into_string().unwrap();
        serde_json::from_str(&s).unwrap()
    }

    static RELEASED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    unsafe extern "C" fn release(_: *mut c_void) {
        RELEASED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    #[test]
    fn the_app_answers_a_paired_phone_through_the_c_interface() {
        studio_io::secrets::use_memory_store_for_tests();
        let dir = std::env::temp_dir().join(format!("snapeye-ffi-remote-{}", std::process::id()));
        let c_dir = CString::new(dir.to_str().unwrap()).unwrap();
        // SAFETY: valid strings and handler.
        let r = unsafe {
            snapeye_remote_start(
                c_dir.as_ptr(),
                c"Mac".as_ptr(),
                std::ptr::null(),
                0,
                Some(app),
                Some(release),
                std::ptr::null_mut(),
            )
        };
        assert!(!r.is_null());
        // SAFETY: a running remote.
        let server = unsafe { remote(r) }.unwrap();
        let code = server
            .pair_code_for(Some(std::net::Ipv4Addr::LOCALHOST.into()))
            .unwrap();
        let (mut phone, code) = Client::from_link(&code.link).unwrap();
        phone
            .pair(&code, "iPhone", |_| {
                // SAFETY: a running remote.
                let waiting = taken(unsafe { snapeye_remote_pending(r) });
                assert_eq!(waiting["name"], "iPhone");
                let number = CString::new(waiting["number"].as_str().unwrap()).unwrap();
                // SAFETY: a running remote and a NUL-terminated string.
                unsafe { snapeye_remote_answer(r, number.as_ptr(), 1) };
            })
            .unwrap();
        assert_eq!(
            phone.request("GET", "/api/state", "").unwrap().json()["title"],
            "Mac"
        );
        assert_eq!(
            phone
                .request("POST", "/api/press", r#"{"id":"screen"}"#)
                .unwrap()
                .status,
            200
        );
        // SAFETY: a running remote.
        let list = taken(unsafe { snapeye_remote_devices(r) });
        assert_eq!(list.as_array().unwrap().len(), 1);
        // SAFETY: stopped once.
        unsafe { snapeye_remote_stop(r) };
        // The shell is let go once, when the last connection has ended.
        drop(phone);
        for _ in 0..500 {
            if RELEASED.load(std::sync::atomic::Ordering::SeqCst) == 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(RELEASED.load(std::sync::atomic::Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
