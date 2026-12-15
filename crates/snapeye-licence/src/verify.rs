//! Licence verification, offline: `<PREFIX>.<base64url(claims JSON)>.<base64url(Ed25519 signature)>`
//! checked against the public keys pinned in `endpoints.json`. The same rules and the same order as
//! the TypeScript, Kotlin and Swift verifiers in the Licensing repository (`docs/LICENCE-FORMAT.md`);
//! `tests/vectors.json` is their shared test file and runs here too.

use crate::b64u::decode_strict;
use ring::signature::{UnparsedPublicKey, ED25519};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Malformed,
    Signature,
    Product,
    Expired,
    Revoked,
    AccountMismatch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    pub id: String,
    /// The app the licence is for (`snapeye-windows`, ...).
    pub product: String,
    pub features: Vec<String>,
    pub account: String,
    pub issued: i64,
    /// Unix seconds; `0` = never.
    pub expires: i64,
    pub holder: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Active(Claims),
    /// Past `exp` but inside the offline grace.
    Grace(Claims, i64),
    Invalid(Reason, Option<Claims>),
}

pub struct Verifier {
    keys: Vec<[u8; 32]>,
    prefix: String,
    product: String,
    grace_seconds: i64,
}

pub const DEFAULT_GRACE_SECONDS: i64 = 7 * 86_400;

fn sig_ok(keys: &[[u8; 32]], payload: &str, sig: &[u8]) -> bool {
    keys.iter().any(|k| {
        UnparsedPublicKey::new(&ED25519, k)
            .verify(payload.as_bytes(), sig)
            .is_ok()
    })
}

pub fn parse_keys(keys: &[String]) -> Result<Vec<[u8; 32]>, String> {
    keys.iter()
        .map(|k| {
            decode_strict(k)
                .and_then(|b| <[u8; 32]>::try_from(b).ok())
                .ok_or_else(|| "Ed25519 public keys are 32 bytes of base64url".to_string())
        })
        .collect()
}

impl Verifier {
    /// `public_keys` are raw 32-byte Ed25519 keys as base64url (more than one during a rotation).
    pub fn new(
        public_keys: &[String],
        prefix: &str,
        product: &str,
        grace_seconds: i64,
    ) -> Result<Self, String> {
        Ok(Self {
            keys: parse_keys(public_keys)?,
            prefix: prefix.to_string(),
            product: product.to_string(),
            grace_seconds,
        })
    }

    pub fn verify(
        &self,
        token: &str,
        now: i64,
        expected_account: Option<&str>,
        revoked: &HashSet<String>,
    ) -> Status {
        let bad = |r: Reason| Status::Invalid(r, None);
        let parts: Vec<&str> = token.trim().split('.').collect();
        if parts.len() != 3 || parts[0] != self.prefix {
            return bad(Reason::Malformed);
        }
        let Some(sig) = decode_strict(parts[2]).filter(|s| s.len() == 64) else {
            return bad(Reason::Malformed);
        };
        if !sig_ok(&self.keys, &format!("{}.{}", parts[0], parts[1]), &sig) {
            return bad(Reason::Signature);
        }
        let Some(claims) = parse_claims(parts[1]) else {
            return bad(Reason::Malformed);
        };
        let with = |r| Status::Invalid(r, Some(claims.clone()));
        if claims.product != self.product {
            return with(Reason::Product);
        }
        if revoked.contains(&claims.id) {
            return with(Reason::Revoked);
        }
        if expected_account.is_some_and(|a| a != claims.account) {
            return with(Reason::AccountMismatch);
        }
        if claims.expires == 0 || now < claims.expires {
            return Status::Active(claims);
        }
        let grace_end = claims.expires + self.grace_seconds;
        if now < grace_end {
            Status::Grace(claims, grace_end)
        } else {
            with(Reason::Expired)
        }
    }
}

fn parse_claims(b64: &str) -> Option<Claims> {
    let raw = decode_strict(b64)?;
    let v: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    let o = v.as_object()?;
    if o.get("v")?.as_i64()? != 1 {
        return None;
    }
    let s = |k: &str| o.get(k).and_then(|x| x.as_str()).map(str::to_owned);
    let n = |k: &str| {
        o.get(k)
            .and_then(|x| x.as_f64())
            .filter(|f| f.is_finite())
            .map_or(0, |f| f.trunc() as i64)
    };
    let id = s("id").filter(|x| !x.is_empty())?;
    let account = s("a").filter(|x| !x.is_empty())?;
    Some(Claims {
        id,
        product: s("p").unwrap_or_default(),
        account,
        issued: n("iat"),
        expires: n("exp"),
        features: o
            .get("f")
            .and_then(|f| f.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        holder: s("h").unwrap_or_default(),
    })
}

/// Keeps the newest validly signed revocation list. An older or forged list is ignored;
/// revocation only ever adds.
pub struct RevocationStore {
    keys: Vec<[u8; 32]>,
    prefix: String,
    pub issued: i64,
    pub ids: HashSet<String>,
}

impl RevocationStore {
    pub fn new(public_keys: &[String], licence_prefix: &str) -> Result<Self, String> {
        let base = licence_prefix.strip_suffix('1').unwrap_or(licence_prefix);
        Ok(Self {
            keys: parse_keys(public_keys)?,
            prefix: format!("{base}R1"),
            issued: 0,
            ids: HashSet::new(),
        })
    }

    pub fn accept(&mut self, text: &str) -> bool {
        let p: Vec<&str> = text.trim().split('.').collect();
        if p.len() != 3 || p[0] != self.prefix {
            return false;
        }
        let Some(sig) = decode_strict(p[2]).filter(|s| s.len() == 64) else {
            return false;
        };
        if !sig_ok(&self.keys, &format!("{}.{}", p[0], p[1]), &sig) {
            return false;
        }
        let Some(body) = decode_strict(p[1]) else {
            return false;
        };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else {
            return false;
        };
        let Some(ids) = v.get("ids").and_then(|i| i.as_array()) else {
            return false;
        };
        let Some(ids) = ids
            .iter()
            .map(|x| x.as_str().map(str::to_owned))
            .collect::<Option<HashSet<_>>>()
        else {
            return false;
        };
        let iat = v
            .get("iat")
            .and_then(|x| x.as_f64())
            .map_or(0, |f| f.trunc() as i64);
        if iat <= self.issued {
            return false;
        }
        self.issued = iat;
        self.ids = ids;
        true
    }
}
