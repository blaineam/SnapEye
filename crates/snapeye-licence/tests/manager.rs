//! The plan manager against a scripted service: what it tells the engine at launch and on every
//! change, how a licence becomes a grant, refresh, lapse, revocation, restore and checkout.
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{json, Value};
use snapeye_licence::b64u;
use snapeye_licence::http::{Http, Request, Response};
use snapeye_licence::store::Store;
use snapeye_licence::{Config, Manager, Outcome};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const APP: &str = "snapeye-windows";
const DAY: i64 = 86_400;
const T0: i64 = 1_800_000_000;

fn key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[7u8; 32]).unwrap()
}
fn pubkey() -> String {
    b64u::encode(key().public_key().as_ref())
}
/// A licence signed by the test key.
fn licence(id: &str, app: &str, features: &[&str], exp: i64) -> String {
    let claims = json!({"v": 1, "id": id, "p": app, "f": features, "a": "acct_1", "iat": T0, "exp": exp, "h": ""});
    let head = format!("SNP1.{}", b64u::encode(claims.to_string().as_bytes()));
    format!(
        "{head}.{}",
        b64u::encode(key().sign(head.as_bytes()).as_ref())
    )
}
fn revocation(iat: i64, ids: &[&str]) -> String {
    let head = format!(
        "SNPR1.{}",
        b64u::encode(json!({"iat": iat, "ids": ids}).to_string().as_bytes())
    );
    format!(
        "{head}.{}",
        b64u::encode(key().sign(head.as_bytes()).as_ref())
    )
}

/// (method, path, bearer, body) of a call, and (path, status, body) of a scripted answer.
type Seen = (String, String, Option<String>, Option<String>);
type Answer = (String, u16, String);

/// Answers from a script, in order of the (method, path) asked; unlisted calls are a network failure.
#[derive(Clone, Default)]
struct Script {
    answers: Arc<Mutex<VecDeque<Answer>>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}
impl Script {
    fn on(&self, path: &str, status: u16, body: impl ToString) {
        self.answers
            .lock()
            .unwrap()
            .push_back((path.to_string(), status, body.to_string()));
    }
    fn calls(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|(m, p, _, _)| format!("{m} {p}"))
            .collect()
    }
}
impl Http for Script {
    fn send(&self, r: &Request) -> Result<Response, String> {
        let path = r.url.strip_prefix("https://svc.test").unwrap().to_string();
        self.seen.lock().unwrap().push((
            r.method.into(),
            path.clone(),
            r.bearer.map(str::to_owned),
            r.json.map(str::to_owned),
        ));
        let mut a = self.answers.lock().unwrap();
        match a.iter().position(|(p, _, _)| *p == path) {
            Some(i) => {
                let (_, status, body) = a.remove(i).unwrap();
                Ok(Response { status, body })
            }
            None => Err("offline".into()),
        }
    }
}

struct Rig {
    mgr: Manager,
    script: Script,
    told: Arc<Mutex<Vec<Option<Value>>>>,
    clock: Arc<Mutex<i64>>,
    path: std::path::PathBuf,
}
fn rig(saved: Option<&str>) -> Rig {
    let script = Script::default();
    let told: Arc<Mutex<Vec<Option<Value>>>> = Arc::default();
    let clock = Arc::new(Mutex::new(T0 + DAY));
    let (t, c) = (told.clone(), clock.clone());
    let dir = std::env::temp_dir().join(format!(
        "snapeye-licence-test-{}-{}",
        std::process::id(),
        random()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("studio-plan.json");
    if let Some(s) = saved {
        std::fs::write(&path, s).unwrap();
    }
    let mut cfg = Config::for_app(APP);
    cfg.environment = None;
    let mgr = Manager::with_keys(
        cfg,
        "https://svc.test",
        &[pubkey()],
        Store::new(Some(path.clone())),
        Box::new(script.clone()),
        Box::new(move |g| t.lock().unwrap().push(g)),
        Box::new(move || *c.lock().unwrap()),
    )
    .unwrap();
    Rig {
        mgr,
        script,
        told,
        clock,
        path,
    }
}
/// A name no other rig in this process or an earlier one shares: the counter and the clock side by
/// side. (Their sum is not unique: two rigs could add up to the same number, share one store file,
/// and one would read the other's licence.)
fn random() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{}-{nanos}", N.fetch_add(1, Ordering::SeqCst))
}
fn saved_with(token: &str) -> String {
    json!({"licence": token}).to_string()
}
fn issued(token: &str) -> String {
    json!({"licence": token}).to_string()
}

#[test]
fn launch_tells_the_engine_even_with_no_plan() {
    let r = rig(None);
    r.mgr.start_once_for_test();
    assert_eq!(
        *r.told.lock().unwrap(),
        vec![None],
        "one call, with none: the gate is on from launch"
    );
}

#[test]
fn a_stored_licence_gives_the_grant_with_its_expiry_and_no_second_grace() {
    let exp = T0 + 14 * DAY;
    let r = rig(Some(&saved_with(&licence("lic_1", APP, &["studio"], exp))));
    r.mgr.start_once_for_test();
    let g = r.told.lock().unwrap()[0].clone().unwrap();
    assert_eq!(
        g,
        json!({"plan": "active", "expires_at": exp, "source": "licence"})
    );
    // and it is exactly what the engine reads
    let grant = studio_host::entitlement::Grant::from_json(&g)
        .unwrap()
        .unwrap();
    use studio_host::entitlement::{plan_at, Plan};
    assert_eq!(plan_at(Some(&grant), exp - 1), Plan::Active);
    assert_eq!(plan_at(Some(&grant), exp + 3 * DAY), Plan::Grace);
    assert_eq!(
        plan_at(Some(&grant), exp + 8 * DAY),
        Plan::Expired,
        "7 days of grace, once"
    );
}

#[test]
fn a_lifetime_licence_never_ends() {
    let r = rig(Some(&saved_with(&licence("lic_1", APP, &["studio"], 0))));
    r.mgr.start_once_for_test();
    let g = r.told.lock().unwrap()[0].clone().unwrap();
    assert_eq!(g["expires_at"], Value::Null);
    let grant = studio_host::entitlement::Grant::from_json(&g)
        .unwrap()
        .unwrap();
    assert_eq!(
        studio_host::entitlement::plan_at(Some(&grant), T0 + 100 * 365 * DAY),
        studio_host::entitlement::Plan::Active
    );
}

#[test]
fn a_never_expiring_licence_is_active_forever_offline_and_is_never_refreshed() {
    let r = rig(Some(&saved_with(&licence("lic_life", APP, &["studio"], 0))));
    r.mgr.start_once_for_test();
    // Decades later, still offline (no answers scripted): no refresh is attempted, nothing changes.
    *r.clock.lock().unwrap() = T0 + 60 * 365 * DAY;
    r.mgr.maintain();
    assert!(
        r.script
            .calls()
            .iter()
            .all(|c| !c.contains("licence/refresh")),
        "exp 0 never asks for a refresh: {:?}",
        r.script.calls()
    );
    let told = r.told.lock().unwrap();
    let last = told.last().unwrap().clone().unwrap();
    assert_eq!(last["plan"], "active");
    assert_eq!(last["expires_at"], Value::Null);
}

#[test]
fn a_revoked_never_expiring_licence_still_loses_the_plan() {
    let r = rig(Some(&saved_with(&licence("lic_life", APP, &["studio"], 0))));
    r.mgr.start_once_for_test();
    r.script.on(
        "/v1/revocations/snapeye",
        200,
        revocation(100, &["lic_life"]),
    );
    r.mgr.maintain();
    assert!(r.told.lock().unwrap().last().unwrap().is_none());
    assert!(r.mgr.has_licence(), "kept on disk; only the plan is off");
}

#[test]
fn a_licence_for_another_app_or_without_studio_or_forged_gives_nothing() {
    for token in [
        licence("lic_1", "snapeye-linux", &["studio"], T0 + DAY * 20),
        licence("lic_2", APP, &["suite"], T0 + DAY * 20),
        "SNP1.e30.AAAA".to_string(),
        licence("lic_3", APP, &["studio"], T0 + DAY * 20).replace("SNP1.", "SFL1."),
    ] {
        let r = rig(Some(&saved_with(&token)));
        r.mgr.start_once_for_test();
        assert_eq!(*r.told.lock().unwrap(), vec![None], "{token}");
    }
}

#[test]
fn a_licence_past_its_grace_is_an_expired_plan_not_a_free_one() {
    let exp = T0 + DAY / 2;
    let r = rig(Some(&saved_with(&licence("lic_1", APP, &["studio"], exp))));
    *r.clock.lock().unwrap() = exp + 40 * DAY;
    r.mgr.start_once_for_test();
    assert_eq!(
        r.told.lock().unwrap()[0].as_ref().unwrap()["expires_at"],
        json!(exp),
        "the engine says expired and the page offers Renew"
    );
}

#[test]
fn restore_with_a_licence_key_verifies_offline_and_keeps_it() {
    let r = rig(None);
    r.mgr.start_once_for_test();
    let key = licence("lic_9", APP, &["studio"], T0 + 30 * DAY);
    assert_eq!(r.mgr.restore(&key), Outcome::Active);
    assert_eq!(r.told.lock().unwrap().len(), 2, "told again on the change");
    assert!(
        r.script.calls().is_empty(),
        "no network needed to accept a signed key"
    );
    assert_eq!(r.mgr.restore("SNP1.garbage.garbage"), Outcome::Invalid);
    assert_eq!(
        r.mgr.restore(&licence(
            "lic_8",
            "snapeye-linux",
            &["studio"],
            T0 + 30 * DAY
        )),
        Outcome::Invalid,
        "another app's licence is refused"
    );
    assert_eq!(r.told.lock().unwrap().len(), 2, "a bad key changes nothing");
}

#[test]
fn restore_with_a_sign_in_code_claims_and_sends_the_install() {
    let r = rig(None);
    r.script.on(
        "/v1/claim",
        200,
        issued(&licence("lic_c", APP, &["studio"], T0 + 14 * DAY)),
    );
    assert_eq!(r.mgr.restore("ABCD2345"), Outcome::Active);
    let seen = r.script.seen.lock().unwrap();
    let body: Value = serde_json::from_str(seen[0].3.as_ref().unwrap()).unwrap();
    assert_eq!(
        (body["code"].as_str(), body["app"].as_str()),
        (Some("ABCD2345"), Some(APP))
    );
    assert!(body["install_id"].as_str().unwrap().len() >= 8);
    drop(seen);
    let r2 = rig(None);
    r2.script
        .on("/v1/claim", 404, json!({"error": "invalid_code"}));
    assert_eq!(r2.mgr.restore("WRONG123"), Outcome::Invalid);
    assert_eq!(
        rig(None).mgr.restore("ABCD2345"),
        Outcome::Offline,
        "no network says so"
    );
    assert_eq!(
        rig(None).mgr.restore("a b"),
        Outcome::Invalid,
        "not even sent"
    );
}

#[test]
fn a_purchase_is_started_in_the_browser_and_claimed_when_payment_lands() {
    let r = rig(None);
    r.mgr.start_once_for_test();
    r.script.on("/v1/checkout", 200, json!({"url": "https://checkout.stripe.com/c/pay/cs_test_1", "session_id": "cs_test_1", "account_id": "acct_1"}));
    let url = r.mgr.begin_checkout("snapeye-studio-yearly").unwrap();
    assert!(url.starts_with("https://checkout.stripe.com/"));
    let sent: Value =
        serde_json::from_str(r.script.seen.lock().unwrap()[0].3.as_ref().unwrap()).unwrap();
    assert_eq!(
        (sent["product"].as_str(), sent["plan"].as_str()),
        (Some("snapeye"), Some("snapeye-studio-yearly"))
    );
    assert!(sent["success_url"]
        .as_str()
        .unwrap()
        .starts_with("https://"));
    assert!(r.mgr.has_pending());
    r.script.on("/v1/claim", 202, json!({"status": "pending"}));
    assert_eq!(r.mgr.claim_pending(), Outcome::Pending);
    assert!(r.mgr.has_pending(), "still waiting");
    r.script.on(
        "/v1/claim",
        200,
        issued(&licence("lic_p", APP, &["studio"], T0 + 14 * DAY)),
    );
    assert_eq!(r.mgr.claim_pending(), Outcome::Active);
    assert!(!r.mgr.has_pending());
    assert_eq!(r.told.lock().unwrap().len(), 2);
    assert!(r.told.lock().unwrap()[1].is_some());
}

#[test]
fn a_purchase_paid_weeks_ago_is_still_claimed_and_one_the_service_forgot_is_dropped() {
    let r = rig(None);
    let page =
        json!({"url": "https://checkout.stripe.com/c/pay/cs_test_1", "session_id": "cs_test_1"});
    r.script.on("/v1/checkout", 200, page.clone());
    r.mgr.begin_checkout("snapeye-studio-lifetime").unwrap();
    *r.clock.lock().unwrap() += 60 * DAY;
    assert_eq!(r.mgr.claim_pending(), Outcome::Offline);
    r.script.on(
        "/v1/claim",
        200,
        issued(&licence("lic_p", APP, &["studio"], 0)),
    );
    assert_eq!(r.mgr.claim_pending(), Outcome::Active);

    r.script.on("/v1/checkout", 200, page);
    r.mgr.begin_checkout("snapeye-studio-lifetime").unwrap();
    r.script
        .on("/v1/claim", 404, json!({"error": "unknown_session"}));
    assert_eq!(r.mgr.claim_pending(), Outcome::Invalid);
    assert!(!r.mgr.has_pending());
}

#[test]
fn checkout_refuses_unknown_plans_and_addresses_that_are_not_stripes() {
    let r = rig(None);
    assert!(
        r.mgr.begin_checkout("suite-yearly").is_err(),
        "only Studio's own plans are sold here"
    );
    assert!(r.script.calls().is_empty());
    r.script.on(
        "/v1/checkout",
        200,
        json!({"url": "https://evil.example/pay", "session_id": "cs_1"}),
    );
    assert_eq!(
        r.mgr.begin_checkout("snapeye-studio-monthly").unwrap_err(),
        "untrusted_checkout_address"
    );
    r.script.on(
        "/v1/checkout",
        200,
        json!({"url": "http://checkout.stripe.com/x", "session_id": "cs_1"}),
    );
    assert!(r.mgr.begin_checkout("snapeye-studio-monthly").is_err());
    assert!(!r.mgr.has_pending());
}

#[test]
fn prices_come_from_the_service_and_the_trial_only_from_the_yearly_plan() {
    let r = rig(None);
    r.script.on("/v1/plans/snapeye", 200, json!({"product": "snapeye", "plans": [
        {"plan": "snapeye-studio-lifetime", "kind": "one-time", "interval": null, "price_cents": 9999, "currency": "usd", "free_trial_days": null},
        {"plan": "snapeye-studio-yearly", "kind": "subscription", "interval": "year", "price_cents": 3999, "currency": "usd", "free_trial_days": 7},
        {"plan": "snapeye-studio-monthly", "kind": "subscription", "interval": "month", "price_cents": 499, "currency": "usd", "free_trial_days": null},
        {"plan": "suite-yearly", "kind": "subscription", "interval": "year", "price_cents": 1, "currency": "usd", "free_trial_days": 7}]}));
    let plans = r.mgr.plans().unwrap();
    let got: Vec<_> = plans
        .iter()
        .map(|p| (p.id.as_str(), p.price_text().unwrap(), p.trial_days))
        .collect();
    assert_eq!(
        got,
        vec![
            ("snapeye-studio-monthly", "$4.99".into(), None),
            ("snapeye-studio-yearly", "$39.99".into(), Some(7)),
            ("snapeye-studio-lifetime", "$99.99".into(), None)
        ]
    );
    let mut eur = plans[0].clone();
    eur.currency = Some("eur".into());
    assert_eq!(eur.price_text().unwrap(), "4.99 EUR");
}

#[test]
fn the_licence_is_refreshed_in_its_second_half_and_a_failed_refresh_changes_nothing() {
    let exp = T0 + 14 * DAY;
    let r = rig(Some(&saved_with(&licence("lic_1", APP, &["studio"], exp))));
    r.mgr.start_once_for_test();
    *r.clock.lock().unwrap() = T0 + 3 * DAY;
    r.mgr.maintain();
    assert!(
        !r.script.calls().iter().any(|c| c.contains("refresh")),
        "not due yet"
    );
    *r.clock.lock().unwrap() = T0 + 9 * DAY;
    r.mgr.maintain(); // offline: no answer scripted
    assert_eq!(
        r.told.lock().unwrap().len(),
        1,
        "an unreachable service changes nothing"
    );
    let newer = licence("lic_2", APP, &["studio"], T0 + 23 * DAY);
    r.script.on("/v1/licence/refresh", 200, issued(&newer));
    r.mgr.maintain();
    let told = r.told.lock().unwrap();
    assert_eq!(told.len(), 2);
    assert_eq!(
        told[1].as_ref().unwrap()["expires_at"],
        json!(T0 + 23 * DAY)
    );
    let seen = r.script.seen.lock().unwrap();
    let refresh = seen.iter().find(|s| s.1 == "/v1/licence/refresh").unwrap();
    assert!(
        refresh.2.as_deref().unwrap().starts_with("SNP1."),
        "the licence is the bearer"
    );
}

#[test]
fn a_signed_revocation_takes_the_plan_away_without_deleting_anything() {
    let r = rig(Some(&saved_with(&licence(
        "lic_1",
        APP,
        &["studio"],
        T0 + 14 * DAY,
    ))));
    r.mgr.start_once_for_test();
    r.script
        .on("/v1/revocations/snapeye", 200, revocation(100, &["lic_1"]));
    r.mgr.maintain();
    let told = r.told.lock().unwrap();
    assert!(
        told.len() == 2 && told[0].is_some() && told[1].is_none(),
        "revoked: no grant"
    );
    drop(told);
    assert!(
        r.mgr.has_licence(),
        "the file is kept; only the plan is off"
    );
    // an older list cannot bring it back, a forged one is ignored
    r.script
        .on("/v1/revocations/snapeye", 200, revocation(50, &[]));
    r.mgr.maintain();
    assert!(r.mgr.revoked().contains("lic_1"));
}

#[test]
fn what_is_proven_survives_a_restart_and_works_offline() {
    let r = rig(None);
    r.script.on(
        "/v1/claim",
        200,
        issued(&licence("lic_c", APP, &["studio"], T0 + 14 * DAY)),
    );
    assert_eq!(r.mgr.restore("ABCD2345"), Outcome::Active);
    // a second launch reads the same file with no network at all
    let file = std::fs::read_to_string(&r.path).unwrap();
    let r2 = rig(Some(&file));
    r2.mgr.start_once_for_test();
    assert!(r2.told.lock().unwrap()[0].is_some());
    assert!(r2.script.calls().is_empty());
}
