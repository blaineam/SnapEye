//! From a verified licence to what the engine is told (`studio_host::entitlement::Grant::from_json`).
//!
//! The licence's `exp` is passed as the grant's `expires_at` and no second grace is added here:
//! the engine already gives 7 days after `expires_at` (`GRACE_DAYS`), which is the licence
//! verifier's offline grace too. A licence the verifier calls expired (past that grace) still maps
//! to a grant, with its past `expires_at`, so the engine says "expired" and the page offers Renew
//! instead of treating the person as someone who never subscribed.

use crate::verify::{Claims, Reason, Status};
use serde_json::{json, Value};

/// The licence feature that unlocks Studio recording and going live.
pub const FEATURE: &str = "studio";

fn studio(c: &Claims) -> bool {
    c.features.iter().any(|f| f == FEATURE)
}

/// `{"plan": "active", "expires_at": 1767225600 | null, "source": "licence"}`, or `None` for no plan.
/// `exp == 0` (never) is a grant with no end.
pub fn grant_json(status: &Status) -> Option<Value> {
    let claims = match status {
        Status::Active(c) | Status::Grace(c, _) => c,
        Status::Invalid(Reason::Expired, Some(c)) => c,
        Status::Invalid(..) => return None,
    };
    studio(claims).then(|| {
        json!({
            "plan": "active",
            "expires_at": if claims.expires == 0 { Value::Null } else { json!(claims.expires) },
            "source": "licence",
        })
    })
}
