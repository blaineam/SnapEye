//! The paid Studio plan for the direct (download) Mac build: the licensing service's signed licence
//! (`snapeye-licence`) behind a small C interface. The Swift app sees only JSON text; the verifying,
//! refreshing, checkout and claiming all happen in the crate. The App Store build never calls this
//! (its plan is StoreKit's), and nothing here is built for iOS.
//!
//! ```text
//! SnapEyeLicence *l = snapeye_licence_new("snapeye-mac", store_path, apply, user);
//! snapeye_licence_start(l);      // `apply` gets the grant JSON ("null" for none) now and on every change
//! ```

use std::ffi::{c_char, c_void, CStr, CString};

use serde_json::{json, Value};
use snapeye_licence::{Config, Manager};

/// The licence layer for one app.
pub struct Licence(Manager);

/// Called on any thread with the grant JSON for `snapeye_studio_set_entitlement` (`null` for none).
pub type ApplyFn = extern "C" fn(user: *mut c_void, grant_json: *const c_char);

struct User(*mut c_void);
// SAFETY: the shell promises `user` may be used from any thread until snapeye_licence_free returns.
unsafe impl Send for User {}
unsafe impl Sync for User {}

fn text(p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller passes a NUL-terminated string.
    unsafe { CStr::from_ptr(p) }.to_str().ok().map(String::from)
}

fn reply(v: Value) -> *mut c_char {
    CString::new(v.to_string()).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Make the licence layer. `store_path` is the file that keeps the proven licence (NULL keeps nothing).
/// Returns NULL when the pinned service keys cannot be read; then tell the engine "null" yourself.
///
/// # Safety
/// `app` and `store_path` are NUL-terminated (or NULL); `user` stays valid until `snapeye_licence_free`.
#[no_mangle]
pub unsafe extern "C" fn snapeye_licence_new(
    app: *const c_char,
    store_path: *const c_char,
    apply: ApplyFn,
    user: *mut c_void,
) -> *mut Licence {
    let Some(app) = text(app) else {
        return std::ptr::null_mut();
    };
    let user = User(user);
    let on_change = move |g: Option<Value>| {
        let json = g.map_or_else(|| "null".to_string(), |v| v.to_string());
        if let Ok(c) = CString::new(json) {
            let user = &user;
            apply(user.0, c.as_ptr());
        }
    };
    let store = snapeye_licence::store::Store::new(text(store_path).map(Into::into));
    match Manager::new(
        Config::for_app(&app),
        store,
        Box::new(snapeye_licence::http::Https),
        Box::new(on_change),
        Box::new(snapeye_licence::service::unix_now),
    ) {
        Ok(m) => Box::into_raw(Box::new(Licence(m))),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Tell `apply` what is proven now (with no plan too), then keep it current in the background. Once.
///
/// # Safety
/// `l` comes from `snapeye_licence_new` and is not freed.
#[no_mangle]
pub unsafe extern "C" fn snapeye_licence_start(l: *mut Licence) {
    if !l.is_null() {
        // SAFETY: caller contract above.
        unsafe { &*l }.0.start();
    }
}

/// # Safety
/// `l` comes from `snapeye_licence_new` (or is NULL) and is not freed twice. After it returns `apply` is not called again.
#[no_mangle]
pub unsafe extern "C" fn snapeye_licence_free(l: *mut Licence) {
    if !l.is_null() {
        // SAFETY: caller contract above.
        drop(unsafe { Box::from_raw(l) });
    }
}

/// The plans and prices the service lists: `{"plans":[{"id","period","price","trial_days"}]}` or `{"error":"..."}`.
/// Blocks on the network: call it off the main thread. Free the reply with `snapeye_studio_string_free`.
///
/// # Safety
/// `l` comes from `snapeye_licence_new`.
#[no_mangle]
pub unsafe extern "C" fn snapeye_licence_plans(l: *mut Licence) -> *mut c_char {
    if l.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: caller contract above.
    match unsafe { &*l }.0.plans() {
        Ok(p) => reply(json!({"plans": p.iter().map(|p| p.to_json()).collect::<Vec<_>>()})),
        Err(e) => reply(json!({"error": e})),
    }
}

/// Start a checkout for `plan` (`snapeye-studio-monthly|yearly|lifetime`): `{"url":"https://checkout.stripe.com/..."}`
/// or `{"error":"..."}`. The url is always one of Stripe's pages; open it in the browser. Blocks on the network.
///
/// # Safety
/// `l` from `snapeye_licence_new`; `plan` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn snapeye_licence_checkout(
    l: *mut Licence,
    plan: *const c_char,
) -> *mut c_char {
    let (Some(plan), false) = (text(plan), l.is_null()) else {
        return std::ptr::null_mut();
    };
    // SAFETY: caller contract above.
    match unsafe { &*l }.0.begin_checkout(&plan) {
        Ok(url) => reply(json!({"url": url})),
        Err(e) => reply(json!({"error": e})),
    }
}

/// Claim the purchase started here: `{"outcome":"active|pending|nothing|invalid|offline"}`. Blocks on the network.
///
/// # Safety
/// `l` comes from `snapeye_licence_new`.
#[no_mangle]
pub unsafe extern "C" fn snapeye_licence_claim_pending(l: *mut Licence) -> *mut c_char {
    if l.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: caller contract above.
    reply(json!({"outcome": unsafe { &*l }.0.claim_pending().code()}))
}

/// Restore from a licence key or sign-in code (NULL or empty re-checks what is stored or waiting):
/// `{"outcome":"..."}`. Blocks on the network.
///
/// # Safety
/// `l` from `snapeye_licence_new`; `input` NUL-terminated or NULL.
#[no_mangle]
pub unsafe extern "C" fn snapeye_licence_restore(
    l: *mut Licence,
    input: *const c_char,
) -> *mut c_char {
    if l.is_null() {
        return std::ptr::null_mut();
    }
    let input = text(input).unwrap_or_default();
    // SAFETY: caller contract above.
    reply(json!({"outcome": unsafe { &*l }.0.restore(&input).code()}))
}

/// 1 while a checkout started here waits to be claimed.
///
/// # Safety
/// `l` comes from `snapeye_licence_new`.
#[no_mangle]
pub unsafe extern "C" fn snapeye_licence_has_pending(l: *mut Licence) -> i32 {
    // SAFETY: caller contract above.
    i32::from(!l.is_null() && unsafe { &*l }.0.has_pending())
}

/// Where to change or cancel a plan: a page on the site. Free with `snapeye_studio_string_free`.
#[no_mangle]
pub extern "C" fn snapeye_licence_manage_url() -> *mut c_char {
    CString::new(Manager::manage_url()).map_or(std::ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    extern "C" fn record(user: *mut c_void, grant: *const c_char) {
        // SAFETY: the test passes a `Mutex<Vec<String>>` and the layer passes a NUL-terminated string.
        let (seen, text) =
            unsafe { (&*(user as *const Mutex<Vec<String>>), CStr::from_ptr(grant)) };
        seen.lock()
            .unwrap()
            .push(text.to_str().unwrap().to_string());
    }

    fn take(s: *mut c_char) -> Value {
        assert!(!s.is_null());
        // SAFETY: `s` came from `reply`.
        let v = serde_json::from_str(unsafe { CStr::from_ptr(s) }.to_str().unwrap()).unwrap();
        drop(unsafe { CString::from_raw(s) });
        v
    }

    #[test]
    fn launch_with_nothing_stored_says_no_plan_once_and_asks_nothing_of_the_network() {
        let seen = Mutex::new(Vec::<String>::new());
        let dir = std::env::temp_dir().join(format!("snapeye-licence-ffi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = CString::new(dir.join("plan.json").to_str().unwrap()).unwrap();
        let app = CString::new("snapeye-mac").unwrap();
        // SAFETY: the strings and `seen` outlive the handle.
        unsafe {
            let user = &seen as *const _ as *mut c_void;
            let l = snapeye_licence_new(app.as_ptr(), path.as_ptr(), record, user);
            assert!(!l.is_null(), "the pinned keys load");
            snapeye_licence_start(l);
            assert_eq!(
                *seen.lock().unwrap(),
                vec!["null".to_string()],
                "the gate is told, with no plan"
            );
            assert_eq!(snapeye_licence_has_pending(l), 0);
            // Nothing stored and nothing waiting: a re-check answers without a network call.
            assert_eq!(
                take(snapeye_licence_restore(l, std::ptr::null()))["outcome"],
                "nothing"
            );
            assert_eq!(take(snapeye_licence_claim_pending(l))["outcome"], "nothing");
            // A plan id the app does not sell never reaches the service.
            let bad = CString::new("not-a-plan").unwrap();
            assert_eq!(
                take(snapeye_licence_checkout(l, bad.as_ptr()))["error"],
                "unknown_plan"
            );
            snapeye_licence_free(l);
        }
        let _ = std::fs::remove_dir_all(&dir);
        let u = snapeye_licence_manage_url();
        // SAFETY: from `snapeye_licence_manage_url`.
        let url = unsafe { CStr::from_ptr(u) }.to_str().unwrap().to_string();
        drop(unsafe { CString::from_raw(u) });
        assert!(url.starts_with("https://"));
    }
}
