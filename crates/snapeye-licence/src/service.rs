//! The plan manager: loads what was proven last time, tells the host at once, then keeps it
//! current in the background. All network use goes through [`Http`] so the logic is tested with a
//! script instead of a server.

use crate::grant::{grant_json, FEATURE};
use crate::http::{split_url, Http, Request, Response};
use crate::store::{Pending, Saved, Store};
use crate::verify::{Reason, RevocationStore, Status, Verifier, DEFAULT_GRACE_SECONDS};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ENDPOINTS: &str = include_str!("../endpoints.json");
const PRODUCT: &str = "snapeye";
const PREFIX: &str = "SNP1";
/// The standalone plans, in the order the page lists them. Suite and Ultimate are bought in their
/// own place; their licences carry the same `studio` feature.
const PLANS: [&str; 3] = [
    "snapeye-studio-monthly",
    "snapeye-studio-yearly",
    "snapeye-studio-lifetime",
];
/// Ask for a fresh licence when fewer than this many seconds of the current one remain (licences
/// are 14 days long, so this is the second half of their life).
const REFRESH_BEFORE: i64 = 7 * 86_400;
/// Where Stripe's hosted pages may be (the only places the app opens from the service's answer).
const CHECKOUT_HOSTS: [&str; 2] = ["checkout.stripe.com", "billing.stripe.com"];

/// Which app this is, and where Checkout returns to.
#[derive(Clone, Debug)]
pub struct Config {
    /// `snapeye-windows`, `snapeye-linux` or `snapeye-mac`.
    pub app: String,
    pub success_url: String,
    pub cancel_url: String,
    /// `test` or `live`; `None` takes `active` from `endpoints.json`.
    pub environment: Option<String>,
}

impl Config {
    pub fn for_app(app: &str) -> Self {
        Self {
            app: app.to_string(),
            success_url: "https://wemiller.com/tools/snapeye/?plan=thanks".into(),
            cancel_url: "https://wemiller.com/tools/snapeye/?plan=cancelled".into(),
            environment: environment(std::env::var("LICENSING_ENV").ok(), cfg!(debug_assertions)),
        }
    }
}

/// `LICENSING_ENV` picks the service in a debug build only. A release build always uses the file's
/// `active` one: pointed at the test service, it would take a test card's licence for a paid one.
fn environment(over: Option<String>, debug: bool) -> Option<String> {
    over.filter(|e| debug && !e.is_empty())
}

/// A plan as the service lists it (prices are the service's, never typed into the app).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanInfo {
    pub id: String,
    /// `month`, `year`, or `lifetime`.
    pub period: String,
    pub price_cents: Option<i64>,
    pub currency: Option<String>,
    /// Only the yearly plan has a trial; the service says so.
    pub trial_days: Option<i64>,
}

impl PlanInfo {
    /// `$4.99` for US dollars, `4.99 EUR` for the rest; `None` when the service gave no price.
    pub fn price_text(&self) -> Option<String> {
        let cents = self.price_cents?;
        let amount = format!("{}.{:02}", cents / 100, cents % 100);
        Some(match self.currency.as_deref().unwrap_or("usd") {
            "usd" => format!("${amount}"),
            c => format!("{amount} {}", c.to_ascii_uppercase()),
        })
    }
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "period": self.period, "price": self.price_text(), "trial_days": self.trial_days})
    }
}

/// What a restore, a claim or a refresh came to. The page translates these by code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A licence for Studio is now in place.
    Active,
    /// A purchase is waiting for the payment to land; try again in a moment.
    Pending,
    /// Nothing to restore: no licence, no purchase waiting.
    Nothing,
    /// The key or code is not one the service accepts (or it belongs to another product).
    Invalid,
    /// The service could not be reached.
    Offline,
}

impl Outcome {
    pub fn code(&self) -> &'static str {
        match self {
            Outcome::Active => "active",
            Outcome::Pending => "pending",
            Outcome::Nothing => "nothing",
            Outcome::Invalid => "invalid",
            Outcome::Offline => "offline",
        }
    }
}

struct State {
    saved: Saved,
    revocations: RevocationStore,
    /// The last grant given to the host, to tell it only changes.
    told: Option<Option<Value>>,
}

struct Inner {
    cfg: Config,
    base: String,
    verifier: Verifier,
    http: Box<dyn Http>,
    store: Store,
    state: Mutex<State>,
    on_change: Box<dyn Fn(Option<Value>) + Send + Sync>,
    now: Box<dyn Fn() -> i64 + Send + Sync>,
}

#[derive(Clone)]
pub struct Manager(Arc<Inner>);

fn endpoint_config(environment: Option<&str>) -> Result<(String, Vec<String>), String> {
    let v: Value = serde_json::from_str(ENDPOINTS).map_err(|e| e.to_string())?;
    let env = environment
        .or_else(|| v["active"].as_str())
        .ok_or("no environment")?;
    let e = &v["environments"][env];
    let base = e["baseUrl"]
        .as_str()
        .ok_or("no baseUrl")?
        .trim_end_matches('/')
        .to_string();
    let keys = e["publicKeys"]
        .as_array()
        .ok_or("no publicKeys")?
        .iter()
        .filter_map(|k| k.as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    if keys.is_empty() {
        return Err(format!("no public key for {env}"));
    }
    Ok((base, keys))
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn random_id() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut b = [0u8; 16];
    let _ = SystemRandom::new().fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn err_code(r: &Response) -> String {
    serde_json::from_str::<Value>(&r.body)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("http_{}", r.status))
}

impl Manager {
    /// `on_change` receives the grant JSON (`None` for no plan): once from [`Manager::start`] even
    /// with no plan, and again on every change.
    pub fn new(
        cfg: Config,
        store: Store,
        http: Box<dyn Http>,
        on_change: Box<dyn Fn(Option<Value>) + Send + Sync>,
        now: Box<dyn Fn() -> i64 + Send + Sync>,
    ) -> Result<Self, String> {
        let (base, keys) = endpoint_config(cfg.environment.as_deref())?;
        Self::with_keys(cfg, &base, &keys, store, http, on_change, now)
    }

    /// The same with the service address and signing keys given (the tests sign their own
    /// licences; the app always takes the pinned ones through [`Manager::new`]).
    pub fn with_keys(
        cfg: Config,
        base: &str,
        keys: &[String],
        store: Store,
        http: Box<dyn Http>,
        on_change: Box<dyn Fn(Option<Value>) + Send + Sync>,
        now: Box<dyn Fn() -> i64 + Send + Sync>,
    ) -> Result<Self, String> {
        let base = base.trim_end_matches('/').to_string();
        let keys = keys.to_vec();
        let verifier = Verifier::new(&keys, PREFIX, &cfg.app, DEFAULT_GRACE_SECONDS)?;
        let mut revocations = RevocationStore::new(&keys, PREFIX)?;
        let mut saved = store.load();
        if let Some(list) = &saved.revocations {
            if !revocations.accept(list) {
                saved.revocations = None;
            }
        }
        Ok(Self(Arc::new(Inner {
            cfg,
            base,
            verifier,
            http,
            store,
            state: Mutex::new(State {
                saved,
                revocations,
                told: None,
            }),
            on_change,
            now,
        })))
    }

    fn now(&self) -> i64 {
        (self.0.now)()
    }

    fn status(&self, st: &State) -> Option<Status> {
        let token = st.saved.licence.as_deref()?;
        Some(
            self.0
                .verifier
                .verify(token, self.now(), None, &st.revocations.ids),
        )
    }

    /// The grant the stored licence gives now, as the engine reads it.
    pub fn grant(&self) -> Option<Value> {
        let st = self.0.state.lock().ok()?;
        self.status(&st).and_then(|s| grant_json(&s))
    }

    /// Tell the host what the stored licence proves. Called with no plan too: from then on the
    /// engine enforces the gate.
    fn apply(&self) {
        let grant = self.grant();
        let changed = {
            let Ok(mut st) = self.0.state.lock() else {
                return;
            };
            let changed = st.told.as_ref() != Some(&grant);
            st.told = Some(grant.clone());
            changed
        };
        if changed {
            (self.0.on_change)(grant);
        }
    }

    fn save(&self, f: impl FnOnce(&mut Saved)) {
        if let Ok(mut st) = self.0.state.lock() {
            f(&mut st.saved);
            let _ = self.0.store.save(&st.saved);
        }
    }

    /// Hand the host the stored grant now, then keep it current in a background thread: refresh the
    /// licence before it ends, fetch the signed revocation list, finish a checkout left waiting.
    /// Nothing here blocks starting the app or opening Studio.
    pub fn start(&self) {
        self.apply();
        let me = self.clone();
        std::thread::spawn(move || loop {
            // Someone who never bought and never started a purchase costs the service nothing:
            // no licence and nothing pending means no call at all.
            if me.has_licence() || me.has_pending() {
                me.maintain();
            }
            std::thread::sleep(Duration::from_secs(30 * 60));
        });
    }

    /// Launch work without the background thread (tests).
    #[doc(hidden)]
    pub fn start_once_for_test(&self) {
        self.apply();
    }

    /// One round of background work; every step is best-effort and none can lock anyone out.
    pub fn maintain(&self) {
        self.fetch_revocations();
        self.refresh_if_due();
        let _ = self.claim_pending();
        self.apply();
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> Result<Response, String> {
        let url = format!("{}{}", self.0.base, path);
        let text = body.map(|b| b.to_string());
        self.0.http.send(&Request {
            method,
            url: &url,
            bearer,
            json: text.as_deref(),
        })
    }

    fn fetch_revocations(&self) {
        let Ok(r) = self.call("GET", &format!("/v1/revocations/{PRODUCT}"), None, None) else {
            return;
        };
        if r.status != 200 {
            return;
        }
        let Ok(mut st) = self.0.state.lock() else {
            return;
        };
        if st.revocations.accept(&r.body) {
            st.saved.revocations = Some(r.body.trim().to_string());
            let _ = self.0.store.save(&st.saved);
        }
    }

    fn refresh_if_due(&self) {
        let (token, due) = {
            let Ok(st) = self.0.state.lock() else { return };
            let Some(token) = st.saved.licence.clone() else {
                return;
            };
            let due = match self.status(&st) {
                Some(Status::Active(c)) => {
                    c.expires != 0 && self.now() > c.expires - REFRESH_BEFORE
                }
                Some(Status::Grace(..)) | Some(Status::Invalid(Reason::Expired, _)) => true,
                _ => false,
            };
            (token, due)
        };
        if !due {
            return;
        }
        let Ok(r) = self.call(
            "POST",
            "/v1/licence/refresh",
            Some(&token),
            Some(json!({"app": self.0.cfg.app})),
        ) else {
            return; // offline: the stored licence keeps working until its own end and grace
        };
        if r.status == 200 {
            let _ = self.accept_issued(&r.body);
        }
        // A refusal (the subscription ended, a refund) changes nothing here: the licence runs out
        // on its own date, and what the person made stays theirs.
    }

    /// Take the licence out of an issue/claim answer, if it verifies for this app and carries Studio.
    fn accept_issued(&self, body: &str) -> Result<(), Outcome> {
        let v: Value = serde_json::from_str(body).map_err(|_| Outcome::Invalid)?;
        let token = v["licence"].as_str().ok_or(Outcome::Invalid)?;
        self.accept_licence(token)
    }

    /// Verify a licence offline and keep it. Not for another app's licence, a revoked one, or one
    /// without Studio.
    pub fn accept_licence(&self, token: &str) -> Result<(), Outcome> {
        let token = token.trim();
        {
            let st = self.0.state.lock().map_err(|_| Outcome::Invalid)?;
            let status = self
                .0
                .verifier
                .verify(token, self.now(), None, &st.revocations.ids);
            if grant_json(&status).is_none() {
                return Err(Outcome::Invalid);
            }
        }
        self.save(|s| {
            s.licence = Some(token.to_string());
            s.pending = None;
        });
        self.apply();
        Ok(())
    }

    /// The plans the service sells for Studio, in page order, with its prices.
    pub fn plans(&self) -> Result<Vec<PlanInfo>, String> {
        let r = self.call("GET", &format!("/v1/plans/{PRODUCT}"), None, None)?;
        if r.status != 200 {
            return Err(err_code(&r));
        }
        let v: Value = serde_json::from_str(&r.body).map_err(|e| e.to_string())?;
        let mut out: Vec<PlanInfo> = v["plans"]
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .filter_map(|p| {
                let id = p["plan"].as_str()?;
                PLANS.contains(&id).then_some(())?;
                let period = match (p["kind"].as_str()?, p["interval"].as_str()) {
                    ("subscription", Some(i)) => i.to_string(),
                    _ => "lifetime".to_string(),
                };
                Some(PlanInfo {
                    id: id.to_string(),
                    period,
                    price_cents: p["price_cents"].as_i64(),
                    currency: p["currency"].as_str().map(str::to_owned),
                    trial_days: p["free_trial_days"].as_i64().filter(|d| *d > 0),
                })
            })
            .collect();
        out.sort_by_key(|p| PLANS.iter().position(|x| *x == p.id));
        Ok(out)
    }

    /// Start a purchase: ask the service for a Checkout page, remember the session so the licence
    /// can be claimed when payment lands, and return the address to open in the browser.
    pub fn begin_checkout(&self, plan: &str) -> Result<String, String> {
        if !PLANS.contains(&plan) {
            return Err("unknown_plan".into());
        }
        let r = self.call(
            "POST",
            "/v1/checkout",
            None,
            Some(json!({"product": PRODUCT, "plan": plan, "success_url": self.0.cfg.success_url, "cancel_url": self.0.cfg.cancel_url})),
        )?;
        if r.status != 200 {
            return Err(err_code(&r));
        }
        let v: Value = serde_json::from_str(&r.body).map_err(|e| e.to_string())?;
        let url = v["url"].as_str().ok_or("no_url")?;
        let session = v["session_id"].as_str().ok_or("no_session")?;
        // Only ever send the person to Stripe's own pages, whatever the answer said.
        let (host, _, _) = split_url(url)?;
        if !CHECKOUT_HOSTS.contains(&host.as_str()) {
            return Err("untrusted_checkout_address".into());
        }
        let started = self.now();
        self.save(|s| {
            s.pending = Some(Pending {
                session_id: session.to_string(),
                plan: plan.to_string(),
                started,
            })
        });
        Ok(url.to_string())
    }

    /// Whether a checkout is waiting to be claimed.
    pub fn has_pending(&self) -> bool {
        self.0.state.lock().is_ok_and(|s| s.saved.pending.is_some())
    }

    /// Claim the licence for a checkout that was started here (a Checkout session is good for 7 days).
    pub fn claim_pending(&self) -> Outcome {
        let Some(p) = self
            .0
            .state
            .lock()
            .ok()
            .and_then(|s| s.saved.pending.clone())
        else {
            return Outcome::Nothing;
        };
        if self.now() - p.started > 7 * 86_400 {
            self.save(|s| s.pending = None);
            return Outcome::Nothing;
        }
        self.claim(json!({"session_id": p.session_id, "app": self.0.cfg.app}))
    }

    fn claim(&self, body: Value) -> Outcome {
        match self.call("POST", "/v1/claim", None, Some(body)) {
            Err(_) => Outcome::Offline,
            Ok(r) if r.status == 200 => match self.accept_issued(&r.body) {
                Ok(()) => Outcome::Active,
                Err(o) => o,
            },
            Ok(r) if r.status == 202 => Outcome::Pending,
            Ok(r) if r.status == 404 || r.status == 400 || r.status == 403 => {
                // an unknown or used-up session or code
                if r.status == 404 && err_code(&r) == "unknown_session" {
                    self.save(|s| s.pending = None);
                }
                Outcome::Invalid
            }
            Ok(_) => Outcome::Offline,
        }
    }

    fn install_id(&self) -> String {
        let existing = self
            .0
            .state
            .lock()
            .ok()
            .and_then(|s| s.saved.install_id.clone());
        existing.unwrap_or_else(|| {
            let id = random_id();
            self.save(|s| s.install_id = Some(id.clone()));
            id
        })
    }

    /// Restore from what the person has: a licence key (`SNP1....`, verified here, offline), a
    /// sign-in code from an Apple purchase linked on another device, or a Checkout session id
    /// (`cs_...`). With nothing typed it re-checks the stored licence and any purchase waiting.
    pub fn restore(&self, input: &str) -> Outcome {
        let t = input.trim();
        if t.is_empty() {
            self.maintain();
            if self.grant().is_some() {
                return Outcome::Active;
            }
            return match self.claim_pending() {
                Outcome::Nothing => Outcome::Nothing,
                o => o,
            };
        }
        if t.starts_with(PREFIX) && t.contains('.') {
            return match self.accept_licence(t) {
                Ok(()) => {
                    self.refresh_if_due();
                    Outcome::Active
                }
                Err(o) => o,
            };
        }
        if t.len() > 200 || t.bytes().any(|b| b <= b' ' || b > 0x7e) {
            return Outcome::Invalid;
        }
        if t.starts_with("cs_") {
            return self.claim(json!({"session_id": t, "app": self.0.cfg.app}));
        }
        let install = self.install_id();
        self.claim(
            json!({"code": t, "app": self.0.cfg.app, "install_id": install, "label": "SnapEye"}),
        )
    }

    /// For tests and the settings page: is a stored licence on file at all.
    pub fn has_licence(&self) -> bool {
        self.0.state.lock().is_ok_and(|s| s.saved.licence.is_some())
    }

    /// Feature name the engine's licence must carry.
    pub const fn feature() -> &'static str {
        FEATURE
    }

    /// Where Manage goes: the service has no public billing portal (it is for backends), so the
    /// person is sent to the site's page that explains how to change or cancel.
    pub fn manage_url() -> &'static str {
        "https://wemiller.com/tools/snapeye/faq/"
    }

    /// Ids revoked by the newest signed list (for tests).
    pub fn revoked(&self) -> HashSet<String> {
        self.0
            .state
            .lock()
            .map(|s| s.revocations.ids.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod environment_tests {
    use super::environment;

    #[test]
    fn a_release_build_ignores_the_override() {
        assert_eq!(environment(Some("test".into()), false), None);
        assert_eq!(environment(Some("test".into()), true), Some("test".into()));
        assert_eq!(environment(Some(String::new()), true), None);
        assert_eq!(environment(None, true), None);
    }
}
