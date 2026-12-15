//! The shared licence vectors (`Licensing/vectors/vectors.json`, the same file the TypeScript,
//! Kotlin and Swift verifiers run): this verifier must give the same answer for every case.
use serde_json::Value;
use snapeye_licence::verify::{Reason, RevocationStore, Status, Verifier};
use std::collections::HashSet;

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors.json")).unwrap()
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn every_licence_vector_matches() {
    let v = vectors();
    let cases = v["licences"].as_array().unwrap();
    assert!(cases.len() >= 30);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let verifier = Verifier::new(
            &strs(&c["keys"]),
            c["prefix"].as_str().unwrap(),
            c["product"].as_str().unwrap(),
            c["graceSeconds"].as_i64().unwrap(),
        )
        .unwrap();
        let revoked: HashSet<String> = strs(&c["revoked"]).into_iter().collect();
        let status = verifier.verify(
            c["token"].as_str().unwrap(),
            c["now"].as_i64().unwrap(),
            c["expectedAccount"].as_str(),
            &revoked,
        );
        let e = &c["expect"];
        match (&status, e["status"].as_str().unwrap()) {
            (Status::Active(cl), "active") | (Status::Grace(cl, _), "grace") => {
                for (k, got) in [
                    ("id", &cl.id),
                    ("account", &cl.account),
                    ("holder", &cl.holder),
                ] {
                    if let Some(want) = e[k].as_str() {
                        assert_eq!(got, want, "{name}: {k}");
                    }
                }
                if let Some(f) = e["features"].as_array() {
                    assert_eq!(
                        cl.features,
                        strs(&Value::Array(f.clone())),
                        "{name}: features"
                    );
                }
                if let Status::Grace(_, end) = &status {
                    assert_eq!(
                        *end,
                        e["graceEndsAt"].as_i64().unwrap(),
                        "{name}: grace end"
                    );
                }
            }
            (Status::Invalid(r, _), "invalid") => {
                let want = match e["reason"].as_str().unwrap() {
                    "malformed" => Reason::Malformed,
                    "signature" => Reason::Signature,
                    "product" => Reason::Product,
                    "expired" => Reason::Expired,
                    "revoked" => Reason::Revoked,
                    "account_mismatch" => Reason::AccountMismatch,
                    other => panic!("{name}: unknown reason {other}"),
                };
                assert_eq!(*r, want, "{name}");
            }
            (got, want) => panic!("{name}: got {got:?}, wanted {want}"),
        }
    }
}

#[test]
fn the_revocation_list_sequence_matches() {
    let v = vectors();
    let r = &v["revocations"];
    let mut store = RevocationStore::new(&strs(&r["keys"]), r["prefix"].as_str().unwrap()).unwrap();
    for step in r["steps"].as_array().unwrap() {
        let name = step["name"].as_str().unwrap();
        assert_eq!(
            store.accept(step["text"].as_str().unwrap()),
            step["accepted"].as_bool().unwrap(),
            "{name}"
        );
        let mut ids: Vec<_> = store.ids.iter().cloned().collect();
        ids.sort();
        assert_eq!(ids, strs(&step["ids"]), "{name}");
        assert_eq!(store.issued, step["issued"].as_i64().unwrap(), "{name}");
    }
}

#[test]
fn the_pinned_keys_are_real_ed25519_keys() {
    let v: Value = serde_json::from_str(include_str!("../endpoints.json")).unwrap();
    for env in ["test", "live"] {
        let keys = strs(&v["environments"][env]["publicKeys"]);
        assert!(!keys.is_empty(), "{env} has a key");
        Verifier::new(&keys, "SNP1", "snapeye-windows", 0).unwrap();
        assert!(
            v["environments"][env]["baseUrl"]
                .as_str()
                .unwrap()
                .starts_with("https://"),
            "{env} is https"
        );
    }
    assert!(["test", "live"].contains(&v["active"].as_str().unwrap()));
}
