//! The paid Studio plan in the tray app (Windows and Linux): the licensing service's signed
//! licence, verified offline (`snapeye-licence`), becomes the grant the engine is told about.
//!
//! The engine is told once at launch, with the stored proof or with none, and again on every
//! change; from the first call on, recording and going live need the plan (everything else in Studio
//! stays free). Plain capture never reaches this module's network code. The Studio page reaches the
//! commands below through `ui/studio/plan-host.js`; a phone or browser remote has no such door and
//! can only be refused.

use serde_json::{json, Value};
use snapeye_licence::{Config, Manager, Outcome};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use studio_host::entitlement::Grant;
use studio_host::StudioState;
use tauri::{AppHandle, Manager as _};

pub struct PlanState(pub Manager);

fn app_id() -> &'static str {
    if cfg!(windows) {
        "snapeye-windows"
    } else {
        "snapeye-linux"
    }
}

/// `SNAPEYE_TEST_PLAN=active|trial|expired|free` stands in for the licence in scripted tests (the
/// CI scripts that record from Studio). Debug builds only: the release build does not contain this
/// function, nor the variable's name, which `scripts/ci/no-test-plan.sh` checks in
/// every program that is packaged.
#[cfg(debug_assertions)]
fn test_plan() -> Option<Option<Value>> {
    let plan = std::env::var("SNAPEYE_TEST_PLAN").ok()?;
    let now = snapeye_licence::service::unix_now();
    Some(match plan.as_str() {
        "active" => Some(json!({"plan": "active", "expires_at": null, "source": "test"})),
        "trial" => Some(json!({"plan": "trial", "expires_at": now + 7 * 86_400, "source": "test"})),
        "expired" => Some(json!({"plan": "active", "expires_at": 1, "source": "test"})),
        _ => None,
    })
}

/// A shipped build knows only the licence.
#[cfg(not(debug_assertions))]
fn test_plan() -> Option<Option<Value>> {
    None
}

/// Hand the engine a grant (`None` for no plan). The only door to `set_entitlement` in this app.
fn tell_engine(app: &AppHandle, grant: Option<Value>) {
    let grant = test_plan().unwrap_or(grant);
    let parsed = match grant.as_ref().map(Grant::from_json) {
        Some(Ok(g)) => g,
        Some(Err(e)) => {
            crate::app::log_line(&format!("plan: {e}"));
            None
        }
        None => None,
    };
    app.state::<StudioState>().set_entitlement(parsed);
    // The tray's virtual camera says whether it needs the plan.
    #[cfg(windows)]
    crate::app::refresh_tray(app);
}

/// Why the tray's virtual camera (screen and webcam, no Studio window) may not start now: the
/// virtual camera is part of the Studio plan wherever it is started from, so it asks the gate that
/// answers the Studio page. Turning it off is never asked about.
#[cfg(any(windows, test))]
pub fn refuse_quick_vcam(studio: &StudioState) -> Option<Value> {
    studio.refuse_start("vcam_on", &json!(true))
}

/// The feature a refusal outside the Studio page was about, until the page takes it.
static PAYWALL_FOR: Mutex<Option<String>> = Mutex::new(None);

/// Something paid was refused outside the Studio page (the tray): bring Studio up with the same
/// paywall a refused press opens there. A window that is loading asks for it when it is ready
/// (`plan_paywall_wanted`); one that is open is told to ask now.
#[cfg(any(windows, test))]
fn want_paywall(refusal: &Value) {
    let feature = refusal["feature"].as_str().unwrap_or("live").to_string();
    *PAYWALL_FOR.lock().unwrap_or_else(|e| e.into_inner()) = Some(feature);
}

#[cfg(windows)]
pub fn open_paywall(app: &AppHandle, refusal: &Value) {
    want_paywall(refusal);
    crate::studio::open_studio(app);
    if let Some(w) = app.get_webview_window("studio") {
        let _ = w.eval("window.dispatchEvent(new Event('snapeye-paywall'))");
    }
}

/// The feature to open the paywall for, once: `null` when nothing was refused outside the page.
#[tauri::command]
pub fn plan_paywall_wanted() -> Option<String> {
    PAYWALL_FOR.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// At launch: load what was proven last time and tell the engine now (with no plan too), then keep
/// it current in the background.
pub fn start(app: &AppHandle) {
    let handle = app.clone();
    let path = snapeye_output::settings_path()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("studio-plan.json")));
    let manager = Manager::new(
        Config::for_app(app_id()),
        snapeye_licence::store::Store::new(path),
        Box::new(snapeye_licence::http::Https),
        Box::new(move |g| tell_engine(&handle, g)),
        Box::new(snapeye_licence::service::unix_now),
    );
    match manager {
        Ok(m) => {
            m.start();
            app.manage(PlanState(m));
        }
        Err(e) => {
            // Never leave the gate off because the licence layer failed to start: say no plan.
            crate::app::log_line(&format!("plan: {e}"));
            tell_engine(app, None);
        }
    }
}

fn manager(app: &AppHandle) -> Result<Manager, String> {
    app.try_state::<PlanState>()
        .map(|s| s.0.clone())
        .ok_or_else(|| "unavailable".to_string())
}

/// The plans and prices the service lists, for the paywall.
#[tauri::command(async)]
pub fn plan_plans(app: AppHandle) -> Result<Value, String> {
    let plans = manager(&app)?.plans().map_err(|e| e.to_string())?;
    Ok(json!({ "plans": plans.iter().map(|p| p.to_json()).collect::<Vec<_>>() }))
}

static POLLING: AtomicBool = AtomicBool::new(false);

/// Open Stripe Checkout in the system browser, then claim the licence when the payment lands.
#[tauri::command(async)]
pub fn plan_subscribe(app: AppHandle, plan: String) -> Result<(), String> {
    let m = manager(&app)?;
    let url = m.begin_checkout(&plan)?;
    if url.bytes().any(|b| {
        !b.is_ascii_graphic() || matches!(b, b'"' | b'^' | b'<' | b'>' | b'|' | b'`' | b'\\')
    }) {
        return Err("untrusted_checkout_address".into());
    }
    crate::studio::open_browser(&url)?;
    // Watch for the payment for a while (a minute or so is normal; Stripe may ask for more).
    if !POLLING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(move || {
            for _ in 0..300 {
                std::thread::sleep(std::time::Duration::from_secs(4));
                match m.claim_pending() {
                    Outcome::Pending | Outcome::Offline => continue,
                    _ => break,
                }
            }
            POLLING.store(false, Ordering::SeqCst);
        });
    }
    Ok(())
}

/// Restore: a licence key, a sign-in code, or nothing (re-check what is stored). Answers the
/// outcome's code; the page words it in the person's language.
#[tauri::command(async)]
pub fn plan_restore(app: AppHandle, input: String) -> Result<String, String> {
    Ok(manager(&app)?.restore(&input).code().to_string())
}

/// Manage: where to change or cancel (the page on the site that explains it).
#[tauri::command]
pub fn plan_manage() -> Result<(), String> {
    crate::studio::open_browser(Manager::manage_url())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(expires_at: Option<i64>) -> Option<Grant> {
        Some(Grant {
            trial: false,
            expires_at,
            source: "test".into(),
        })
    }

    #[test]
    fn the_trays_virtual_camera_needs_the_plan_like_studios_own() {
        let studio = crate::studio::new_state();
        // As at launch with no licence.
        studio.set_entitlement(None);
        let no = refuse_quick_vcam(&studio).expect("no plan, no virtual camera");
        assert_eq!(
            (&no["code"], &no["feature"], &no["plan"]),
            (&json!("paid_feature"), &json!("live"), &json!("free"))
        );
        assert_eq!(
            no,
            studio.refuse_start("vcam_on", &json!(true)).unwrap(),
            "the page's switch and the tray get one answer"
        );
        // A plan that ended (past its grace) is refused too; one that runs, or never ends, is not.
        studio.set_entitlement(grant(Some(1)));
        assert_eq!(refuse_quick_vcam(&studio).unwrap()["plan"], "expired");
        studio.set_entitlement(grant(None));
        assert!(refuse_quick_vcam(&studio).is_none());
        studio.set_entitlement(grant(Some(snapeye_licence::service::unix_now() + 60)));
        assert!(refuse_quick_vcam(&studio).is_none());
    }

    #[test]
    fn a_refusal_in_the_tray_opens_the_paywall_once() {
        assert_eq!(plan_paywall_wanted(), None);
        want_paywall(&json!({"code": "paid_feature", "feature": "live"}));
        assert_eq!(plan_paywall_wanted().as_deref(), Some("live"));
        assert_eq!(plan_paywall_wanted(), None, "the page takes it once");
    }

    /// The scripted plan is a debug build's only. `cargo test --release` runs the other half.
    #[test]
    fn the_scripted_plan_is_not_in_a_release_build() {
        std::env::set_var("SNAPEYE_TEST_PLAN", "active");
        let plan = test_plan();
        std::env::remove_var("SNAPEYE_TEST_PLAN");
        assert_eq!(plan.is_some(), cfg!(debug_assertions));
    }
}
