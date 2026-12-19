//! Who may record and go live from Studio, decided in one place.
//!
//! Studio is fully playable without a subscription: every camera, scene, title, overlay and slide
//! works, and the program can be watched. What needs the plan is what makes it real: **recording**
//! (the program and each camera) and **going live** (streaming, SRT, NDI, the virtual camera and
//! microphone, slides sent to another screen, and on the Mac the program monitor window and the
//! program on another display). Stopping is never refused, and nothing here ever
//! deletes or locks away anything already made.
//!
//! The host (the app that embeds the engine) proves a subscription with its platform's own means
//! (StoreKit on Apple, the licensing service elsewhere) and hands the engine a [`Grant`] with
//! [`crate::StudioState::set_entitlement`]. The engine does not care *which* purchase it came from
//! (standalone monthly or yearly, lifetime, Miller Suite, Miller Ultimate): `source` is only for
//! the settings page. The wire protocol has no way to set a grant, so a phone remote, the page or
//! any other client of `handle` can only be refused, never grant itself anything.
//!
//! Design: `design/studio-paid.md`. What needs the plan lives in [`gate`]; change it there and in
//! the table in the design note, nowhere else.

use serde_json::{json, Value};

/// Days a lapsed subscription keeps working while the host cannot reach its platform (a trip
/// without a network, a store outage). After it, recording and going live stop; nothing already
/// made is lost.
pub const GRACE_DAYS: i64 = 7;
const DAY: i64 = 86_400;

/// The one sentence every interface shows when recording or going live is refused, in every
/// platform (interfaces translate it by `code`; this is the English of record).
pub const REASON: &str =
    "Recording and going live need SnapEye Studio. You can try everything else.";

/// What the platform proved. Seconds are Unix time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    /// An introductory trial (not yet paid for) rather than a paid period.
    pub trial: bool,
    /// When the paid or trial period ends; `None` for one that never ends (a lifetime purchase).
    pub expires_at: Option<i64>,
    /// Where the proof came from, for the log and the settings page ("storekit", "licensing",
    /// "suite", ...).
    pub source: String,
}

impl Grant {
    /// Read a grant from the host's JSON: `{"plan": "active"|"trial", "expires_at": 1767225600,
    /// "source": "storekit"}`. `free` and `null` are no grant; any other plan is an error.
    pub fn from_json(v: &Value) -> Result<Option<Grant>, String> {
        if v.is_null() {
            return Ok(None);
        }
        let trial = match v["plan"].as_str() {
            Some("trial") => true,
            Some("active") => false,
            Some("free") | None => return Ok(None),
            Some(other) => return Err(format!("no plan called '{other}'")),
        };
        let expires_at = match &v["expires_at"] {
            Value::Null => None,
            n => Some(n.as_i64().ok_or("expires_at is Unix seconds")?),
        };
        Ok(Some(Grant {
            trial,
            expires_at,
            source: v["source"].as_str().unwrap_or("host").to_string(),
        }))
    }
}

/// Where a person stands, as the interfaces say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Never subscribed.
    Free,
    /// In the introductory trial: everything works.
    Trial,
    /// Subscribed (or bought for life): everything works.
    Active,
    /// The period ended and the host has not renewed it yet: everything still works for
    /// [`GRACE_DAYS`].
    Grace,
    /// Subscribed once, the grace ran out: recording and going live are off, and the interfaces
    /// offer to renew.
    Expired,
}

impl Plan {
    pub fn name(self) -> &'static str {
        match self {
            Plan::Free => "free",
            Plan::Trial => "trial",
            Plan::Active => "active",
            Plan::Grace => "grace",
            Plan::Expired => "expired",
        }
    }
    /// Whether recording and going live work.
    pub fn paid(self) -> bool {
        matches!(self, Plan::Trial | Plan::Active | Plan::Grace)
    }
}

/// The plan a grant gives at `now` (Unix seconds).
pub fn plan_at(grant: Option<&Grant>, now: i64) -> Plan {
    let Some(g) = grant else { return Plan::Free };
    let running = if g.trial { Plan::Trial } else { Plan::Active };
    match g.expires_at {
        None => running,
        Some(end) if now < end => running,
        Some(end) if now < end + GRACE_DAYS * DAY => Plan::Grace,
        Some(_) => Plan::Expired,
    }
}

/// What a refusal is about, so an interface can mark the right button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    /// Starting a recording (the program and each camera).
    Recording,
    /// Sending the program out of the app: streaming, SRT, NDI, the virtual camera and
    /// microphone, slides on another screen, the program monitor window and the program on
    /// another display.
    Live,
}

impl Feature {
    pub fn name(self) -> &'static str {
        match self {
            Feature::Recording => "recording",
            Feature::Live => "live",
        }
    }
}

/// Which feature a press needs the plan for, if any. `recording_started` is whether a recording is
/// under way or being prepared (`record` is a toggle: pressing it then stops or cancels, which is
/// never refused). Every other press is free.
///
/// Ending something is always free: `stream_stop`, `vcam_on`/`vmic_on` with `false`, `stream_ndi`
/// with `"on": false`, a slide output turned off. Anything that only sets up (`stream_key`,
/// `stream_dest_save`, `stream_select`, `stream_backup`) is free too.
pub fn gate(id: &str, arg: &Value, recording_started: bool) -> Option<Feature> {
    match id {
        "record" => (!recording_started).then_some(Feature::Recording),
        "stream_start" => Some(Feature::Live),
        "stream_ndi" => (arg["on"].as_bool() != Some(false)).then_some(Feature::Live),
        // A bare toggle (null) is treated as a start: a client turning one off says `false`.
        // `monitor_on` is the Mac's program monitor window: the program in a window of its own,
        // which can be put full screen on another display, so it is an output too.
        "vcam_on" | "vmic_on" | "monitor_on" => {
            (arg.as_bool() != Some(false)).then_some(Feature::Live)
        }
        // Slides to a display, a cast device or a browser go to an audience, so they are an
        // output; the slide rail and the preview inside the app are not.
        "pres_output" => (arg["on"].as_bool() == Some(true)).then_some(Feature::Live),
        // The monitor's sound output (`set_option`, not a press; `arg` is the output's id). Choosing
        // an output other than the system default can send the program's sound to a virtual cable
        // that other apps hear as a microphone, which is the paid virtual microphone by another
        // door. Going back to the default ("") is never refused.
        "monitor_output" => arg
            .as_str()
            .is_some_and(|v| !v.is_empty())
            .then_some(Feature::Live),
        _ => None,
    }
}

/// The refusal a client receives: `ok: false`, the one English `error`, and the `code`, `feature`
/// and `plan` it translates and chooses its button by ("Subscribe" for free, "Renew" for expired).
pub fn refusal(feature: Feature, plan: Plan) -> Value {
    json!({
        "ok": false,
        "error": REASON,
        "code": "paid_feature",
        "feature": feature.name(),
        "plan": plan.name(),
    })
}

/// The state item every interface reads to show what is locked.
pub fn item(plan: Plan, grant: Option<&Grant>) -> Value {
    // Small on purpose: this rides in every state answer, which has a byte budget
    // (tests/slim_state.rs). The sentence is `REASON`, which interfaces translate by code;
    // `source` and `expires_at` appear only when there is a grant to describe.
    let mut v = json!({
        "kind": "entitlement",
        "id": "entitlement",
        "plan": plan.name(),
        "paid": plan.paid(),
        "locked": if plan.paid() { json!([]) } else { json!(["recording", "live"]) },
    });
    if let Some(g) = grant {
        v["source"] = json!(g.source);
        if let Some(e) = g.expires_at {
            v["expires_at"] = json!(e);
        }
    }
    v
}

/// The grant the host gave, shared by the engine and the gate.
///
/// **Off until the host speaks.** An app that has not told the engine about the subscription
/// (`set`, even with `None`) is not gated at all: nothing refuses until the host says it knows
/// how to prove a plan. That keeps the headless tests, the command line and any build that has not
/// been wired yet working as before.
#[derive(Default)]
pub struct Entitlements {
    grant: std::sync::Mutex<Option<Grant>>,
    enforced: std::sync::atomic::AtomicBool,
}

impl Entitlements {
    /// What the platform proved (`None` for nothing). Calling this at all, including with `None`,
    /// turns the gate on for this engine.
    pub fn set(&self, grant: Option<Grant>) {
        if let Ok(mut g) = self.grant.lock() {
            *g = grant;
        }
        self.enforced
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    /// Whether the host has opted in (see the type's note).
    pub fn enforced(&self) -> bool {
        self.enforced.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub fn plan(&self) -> Plan {
        self.plan_at(unix_now())
    }
    pub fn plan_at(&self, now: i64) -> Plan {
        let g = self.grant.lock().ok();
        plan_at(g.as_deref().and_then(Option::as_ref), now)
    }
    pub fn item(&self) -> Value {
        // One lock for both reads: `plan()` takes the same lock, and a std mutex taken twice by one
        // thread never returns (every state answer hung, so the engine looked dead).
        let g = self.grant.lock().ok();
        let grant = g.as_deref().and_then(Option::as_ref);
        let mut v = item(plan_at(grant, unix_now()), grant);
        v["enforced"] = json!(self.enforced());
        // A host that has not spoken is not gated, so nothing is drawn locked.
        if !self.enforced() {
            v["locked"] = json!([]);
        }
        v
    }
    /// The refusal for press `id` with `arg`, or `None` when it may go ahead.
    pub fn refuse(&self, id: &str, arg: &Value, recording_started: bool) -> Option<Value> {
        self.refuse_at(unix_now(), id, arg, recording_started)
    }
    pub fn refuse_at(
        &self,
        now: i64,
        id: &str,
        arg: &Value,
        recording_started: bool,
    ) -> Option<Value> {
        if !self.enforced() {
            return None;
        }
        let plan = self.plan_at(now);
        if plan.paid() {
            return None;
        }
        gate(id, arg, recording_started).map(|f| refusal(f, plan))
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_item_can_be_read_with_and_without_a_grant() {
        // Reading the item twice took the grant lock twice on one thread and hung for good.
        let e = Entitlements::default();
        assert_eq!(e.item()["plan"], "free");
        assert_eq!(
            e.item()["locked"],
            json!([]),
            "not enforced until the host speaks"
        );
        e.set(None);
        assert_eq!(e.item()["locked"], json!(["recording", "live"]));
        e.set(Some(Grant {
            trial: false,
            expires_at: None,
            source: "t".into(),
        }));
        assert_eq!(
            (e.item()["plan"].clone(), e.item()["paid"].clone()),
            (json!("active"), json!(true))
        );
    }

    fn g(trial: bool, end: Option<i64>) -> Grant {
        Grant {
            trial,
            expires_at: end,
            source: "test".into(),
        }
    }

    #[test]
    fn the_plan_follows_the_period_then_the_grace_then_ends_and_a_lifetime_never_does() {
        assert_eq!(plan_at(None, 0), Plan::Free);
        let paid = g(false, Some(1_000));
        assert_eq!(plan_at(Some(&paid), 999), Plan::Active);
        assert_eq!(plan_at(Some(&paid), 1_000), Plan::Grace);
        assert_eq!(
            plan_at(Some(&paid), 1_000 + GRACE_DAYS * DAY - 1),
            Plan::Grace
        );
        assert_eq!(
            plan_at(Some(&paid), 1_000 + GRACE_DAYS * DAY),
            Plan::Expired
        );
        assert_eq!(plan_at(Some(&g(true, Some(1_000))), 10), Plan::Trial);
        assert_eq!(plan_at(Some(&g(false, None)), i64::MAX), Plan::Active);
        assert!(Plan::Trial.paid() && Plan::Active.paid() && Plan::Grace.paid());
        assert!(!Plan::Free.paid() && !Plan::Expired.paid());
    }

    #[test]
    fn a_grant_reads_from_the_hosts_json_and_nothing_else_grants() {
        assert_eq!(Grant::from_json(&Value::Null), Ok(None));
        assert_eq!(Grant::from_json(&json!({"plan": "free"})), Ok(None));
        let got =
            Grant::from_json(&json!({"plan": "trial", "expires_at": 5, "source": "storekit"}))
                .unwrap()
                .unwrap();
        assert!(got.trial && got.expires_at == Some(5) && got.source == "storekit");
        let life =
            Grant::from_json(&json!({"plan": "active", "expires_at": null, "source": "licensing"}))
                .unwrap()
                .unwrap();
        assert_eq!(life.expires_at, None);
        assert!(Grant::from_json(&json!({"plan": "gold"})).is_err());
        assert!(Grant::from_json(&json!({"plan": "active", "expires_at": "soon"})).is_err());
    }

    #[test]
    fn only_recording_and_going_live_need_the_plan() {
        let none = Value::Null;
        assert_eq!(gate("record", &none, false), Some(Feature::Recording));
        assert_eq!(gate("stream_start", &none, false), Some(Feature::Live));
        assert_eq!(gate("stream_ndi", &json!({}), false), Some(Feature::Live));
        assert_eq!(
            gate("stream_ndi", &json!({"on": true}), false),
            Some(Feature::Live)
        );
        assert_eq!(gate("vcam_on", &json!(true), false), Some(Feature::Live));
        assert_eq!(
            gate("vcam_on", &none, false),
            Some(Feature::Live),
            "a bare toggle may start"
        );
        assert_eq!(gate("vmic_on", &json!(true), false), Some(Feature::Live));
        assert_eq!(gate("monitor_on", &json!(true), false), Some(Feature::Live));
        assert_eq!(
            gate("monitor_output", &json!("usb"), false),
            Some(Feature::Live),
            "a chosen monitor output can be a virtual cable"
        );
        assert_eq!(
            gate("monitor_output", &json!(""), false),
            None,
            "the default is free"
        );
        assert_eq!(
            gate("monitor_on", &none, false),
            Some(Feature::Live),
            "a bare toggle may start"
        );
        let on = json!({"id": "screen-2", "on": true});
        assert_eq!(gate("pres_output", &on, false), Some(Feature::Live));
        // Everything else is the free preview: cameras, scenes, titles, overlays, slides in the app.
        for id in [
            "take",
            "cut",
            "source_add",
            "source_remove",
            "layout_save",
            "builtin_scene_add",
            "design_add",
            "design_layer_edit",
            "overlay_add",
            "overlay_edit",
            "bug_set",
            "pres_enable",
            "pres_import",
            "pres_goto",
            "project_save",
            "project_open",
            "project_new",
            "media_import",
            "caption_say",
            "standby",
            "auto_arm",
            "stream_key",
            "stream_dest_save",
            "stream_select",
            "stream_backup",
        ] {
            assert_eq!(
                gate(id, &none, false),
                None,
                "{id} is part of the free preview"
            );
        }
    }

    #[test]
    fn stopping_and_turning_off_are_never_refused() {
        let none = Value::Null;
        // `record` while a recording is under way is stop or cancel.
        assert_eq!(gate("record", &none, true), None);
        assert_eq!(gate("stream_stop", &none, false), None);
        assert_eq!(gate("stream_ndi", &json!({"on": false}), false), None);
        assert_eq!(gate("vcam_on", &json!(false), false), None);
        assert_eq!(gate("vmic_on", &json!(false), false), None);
        assert_eq!(gate("monitor_on", &json!(false), false), None);
        let off = json!({"id": "screen-2", "on": false});
        assert_eq!(gate("pres_output", &off, false), None);
        // Changing what a running slide output shows, without turning it on, is not a start.
        let role = json!({"id": "screen-2", "content": "stage"});
        assert_eq!(gate("pres_output", &role, false), None);
    }

    #[test]
    fn the_gate_refuses_only_without_the_plan_and_a_lapse_never_traps_a_recording() {
        let e = Entitlements::default();
        let none = Value::Null;
        // Until the host speaks the gate is off.
        assert!(e.refuse_at(0, "record", &none, false).is_none());
        e.set(None);
        assert!(e.refuse_at(0, "record", &none, false).is_some());
        assert!(e.refuse_at(0, "overlay_add", &none, false).is_none());
        e.set(Some(g(false, Some(1_000))));
        assert!(e.refuse_at(10, "record", &none, false).is_none(), "paid");
        assert!(
            e.refuse_at(1_000, "stream_start", &none, false).is_none(),
            "grace"
        );
        let gone = 1_000 + GRACE_DAYS * DAY;
        assert_eq!(
            e.refuse_at(gone, "stream_start", &none, false).unwrap()["plan"],
            "expired"
        );
        // A recording that was running when the plan lapsed can still be stopped.
        assert!(e.refuse_at(gone, "record", &none, true).is_none());
        // A lifetime purchase never lapses.
        e.set(Some(g(false, None)));
        assert!(e.refuse_at(i64::MAX / 2, "record", &none, false).is_none());
    }

    #[test]
    fn a_refusal_carries_the_one_sentence_the_code_the_feature_and_the_plan() {
        let r = refusal(Feature::Recording, Plan::Expired);
        assert_eq!(r["ok"], false);
        assert_eq!(r["code"], "paid_feature");
        assert_eq!(r["feature"], "recording");
        assert_eq!(r["plan"], "expired");
        assert_eq!(r["error"], REASON);
        assert_eq!(refusal(Feature::Live, Plan::Free)["error"], REASON);
        assert_eq!(item(Plan::Active, None)["locked"], json!([]));
        assert_eq!(
            item(Plan::Free, None)["locked"],
            json!(["recording", "live"])
        );
        assert!(
            item(Plan::Free, None).get("reason").is_none(),
            "the sentence is not in every poll"
        );
    }
}
