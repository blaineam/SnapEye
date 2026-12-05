//! The Cast device-authentication check against a simulated receiver that signs like a real one: the
//! nonce and the TLS certificate of this connection, with an RSA key whose certificate a (test) root
//! issued. Every way the check can fail is exercised.
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use studio_slides_out::cast::*;
use studio_slides_out::cast_auth::*;

const DEVICE_KEY_PEM: &str = include_str!("fixtures/cast-device-test-key.pem");

struct Pki {
    root_der: Vec<u8>,
    device_der: Vec<u8>,
    device_key: Vec<u8>,
}

fn pki() -> Pki {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca_params = CertificateParams::new(vec![]).unwrap();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca = ca_params.self_signed(&ca_key).unwrap();
    let issuer = rcgen::Issuer::new(ca_params, ca_key);
    let dev_key = KeyPair::from_pem(DEVICE_KEY_PEM).unwrap();
    let dev_params = CertificateParams::new(vec!["device".into()]).unwrap();
    let dev = dev_params.signed_by(&dev_key, &issuer).unwrap();
    Pki {
        root_der: ca.der().to_vec(),
        device_der: dev.der().to_vec(),
        device_key: pem_to_der(DEVICE_KEY_PEM),
    }
}

fn pem_to_der(pem: &str) -> Vec<u8> {
    use base64::Engine;
    let b64: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .unwrap()
}

#[derive(Clone, Copy, PartialEq)]
enum Cheat {
    Honest,
    /// Sign a different TLS certificate than the one in the handshake (a man in the middle replaying
    /// a real device's answer).
    SignOtherCert,
    WrongNonce,
    Silent,
}

fn nonce_of(challenge: &[u8]) -> Vec<u8> {
    // DeviceAuthMessage.challenge (field 1) -> AuthChallenge.sender_nonce (field 2)
    let outer = &challenge[2..]; // tag + length of field 1 (short form)
    let mut i = 0;
    while i + 2 <= outer.len() {
        let (tag, len) = (outer[i], outer[i + 1] as usize);
        if tag == 0x12 {
            return outer[i + 2..i + 2 + len].to_vec();
        }
        i += if tag & 7 == 0 { 2 } else { 2 + len };
    }
    panic!("no nonce");
}

fn spawn(pki: &Pki, cheat: Cheat) -> (SocketAddr, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let tls_cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let other = rcgen::generate_simple_self_signed(vec!["elsewhere".into()]).unwrap();
    let (tls_der, other_der) = (tls_cert.cert.der().to_vec(), other.cert.der().to_vec());
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(tls_cert.signing_key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = Arc::new(
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![tls_cert.cert.der().clone()], key)
            .unwrap(),
    );
    let (device_der, device_key) = (pki.device_der.clone(), pki.device_key.clone());
    let h = std::thread::spawn(move || {
        let mut seen = Vec::new();
        let (tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(cfg).unwrap(), tcp);
        while let Ok(m) = read_message(&mut tls) {
            seen.push(m.namespace.clone());
            if m.namespace == NS_RECEIVER {
                if let Payload::Text(t) = &m.payload {
                    let v: serde_json::Value = serde_json::from_str(t).unwrap();
                    if v["type"] == "LAUNCH" {
                        let st = serde_json::json!({"type":"RECEIVER_STATUS","requestId":v["requestId"],"status":{"applications":[{"appId":DEFAULT_MEDIA_RECEIVER,"transportId":"web-1","sessionId":"s-1"}]}});
                        write_message(
                            &mut tls,
                            &CastMessage::text("receiver-0", &m.source, NS_RECEIVER, &st),
                        )
                        .unwrap();
                    }
                }
                continue;
            }
            if m.namespace != NS_DEVICEAUTH {
                continue;
            }
            if cheat == Cheat::Silent {
                continue;
            }
            let Payload::Binary(b) = &m.payload else {
                panic!("binary challenge")
            };
            let nonce = nonce_of(b);
            let signed_cert = if cheat == Cheat::SignOtherCert {
                &other_der
            } else {
                &tls_der
            };
            let mut data = nonce.clone();
            data.extend(signed_cert);
            let kp = RsaKeyPair::from_pkcs8(&device_key).unwrap();
            let mut sig = vec![0u8; kp.public().modulus_len()];
            kp.sign(
                &RSA_PKCS1_SHA256,
                &ring::rand::SystemRandom::new(),
                &data,
                &mut sig,
            )
            .unwrap();
            let resp = AuthResponse {
                signature: sig,
                client_auth_certificate: device_der.clone(),
                signature_algorithm: 1,
                sender_nonce: if cheat == Cheat::WrongNonce {
                    vec![9; 16]
                } else {
                    nonce
                },
                hash_algorithm: 1,
                intermediates: vec![],
            };
            write_message(
                &mut tls,
                &CastMessage {
                    source: "receiver-0".into(),
                    destination: m.source.clone(),
                    namespace: NS_DEVICEAUTH.into(),
                    payload: Payload::Binary(response_bytes(&resp)),
                },
            )
            .unwrap();
        }
        seen
    });
    (addr, h)
}

fn run(
    cheat: Cheat,
    cfg: AuthConfig,
    roots_from: impl FnOnce(&Pki) -> Vec<Vec<u8>>,
) -> (Result<AuthOutcome, CastError>, Vec<String>) {
    let p = pki();
    let roots = roots_from(&p);
    let (addr, h) = spawn(&p, cheat);
    let tls = connect_tls(addr, Duration::from_secs(1)).unwrap();
    let mut session = CastSession::open_raw(tls);
    // the handshake completes on the first read or write
    session.touch().unwrap();
    let cert = peer_certificate(session.stream_ref()).expect("the TV's TLS certificate");
    let r = session.authenticate(&cert, &AuthConfig { roots, ..cfg });
    drop(session);
    (r, h.join().unwrap())
}

fn report() -> AuthConfig {
    AuthConfig {
        policy: AuthPolicy::Report,
        roots: vec![],
    }
}

#[test]
fn a_genuine_device_with_a_trusted_root_is_verified() {
    let (r, seen) = run(Cheat::Honest, report(), |p| vec![p.root_der.clone()]);
    assert_eq!(r.unwrap(), AuthOutcome::Verified);
    assert!(seen.iter().any(|n| n == NS_DEVICEAUTH));
}

#[test]
fn without_roots_only_the_signature_and_channel_are_proven_and_it_says_so() {
    let (r, _) = run(Cheat::Honest, report(), |_| vec![]);
    assert_eq!(r.unwrap(), AuthOutcome::SignatureOnly);
}

#[test]
fn a_certificate_from_an_untrusted_root_fails() {
    let (r, _) = run(Cheat::Honest, report(), |_| {
        let other = KeyPair::generate().unwrap();
        let mut p = CertificateParams::new(vec![]).unwrap();
        p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        vec![p.self_signed(&other).unwrap().der().to_vec()]
    });
    match r.unwrap() {
        AuthOutcome::Failed(why) => assert!(why.contains("trusted root"), "{why}"),
        o => panic!("{o:?}"),
    }
}

#[test]
fn an_answer_replayed_on_another_connection_fails_the_channel_binding() {
    let (r, _) = run(Cheat::SignOtherCert, report(), |p| vec![p.root_der.clone()]);
    match r.unwrap() {
        AuthOutcome::Failed(why) => assert!(why.contains("signature does not match"), "{why}"),
        o => panic!("{o:?}"),
    }
}

#[test]
fn an_answer_to_a_different_challenge_fails() {
    let (r, _) = run(Cheat::WrongNonce, report(), |p| vec![p.root_der.clone()]);
    assert!(matches!(r.unwrap(), AuthOutcome::Failed(w) if w.contains("different challenge")));
}

#[test]
fn a_device_that_never_answers_is_reported_and_require_refuses_it() {
    let (r, _) = run(Cheat::Silent, report(), |_| vec![]);
    assert_eq!(r.unwrap(), AuthOutcome::NoAnswer);
    let (r, _) = run(
        Cheat::Silent,
        AuthConfig {
            policy: AuthPolicy::Require,
            roots: vec![],
        },
        |_| vec![],
    );
    assert!(matches!(r, Err(CastError::Refused(_))));
}

#[test]
fn require_accepts_only_a_proven_chain_and_skip_sends_nothing() {
    let req = AuthConfig {
        policy: AuthPolicy::Require,
        roots: vec![],
    };
    let (r, _) = run(Cheat::Honest, req.clone(), |_| vec![]);
    assert!(
        matches!(r, Err(CastError::Refused(_))),
        "signature only is not enough when required"
    );
    let (r, _) = run(Cheat::Honest, req, |p| vec![p.root_der.clone()]);
    assert_eq!(r.unwrap(), AuthOutcome::Verified);
    let (r, seen) = run(
        Cheat::Honest,
        AuthConfig {
            policy: AuthPolicy::Skip,
            roots: vec![],
        },
        |_| vec![],
    );
    assert_eq!(r.unwrap(), AuthOutcome::NotChecked);
    assert!(
        !seen.iter().any(|n| n == NS_DEVICEAUTH),
        "nothing was asked"
    );
}

#[test]
fn malformed_answers_are_failures_not_panics() {
    assert!(parse_response(&[0xff, 0xff, 0xff]).is_err());
    assert!(parse_response(&[]).is_err());
    let r = AuthResponse {
        signature: vec![1],
        client_auth_certificate: vec![2],
        signature_algorithm: 1,
        sender_nonce: vec![3],
        hash_algorithm: 1,
        intermediates: vec![vec![4]],
    };
    assert_eq!(parse_response(&response_bytes(&r)).unwrap(), r);
}

#[test]
fn open_authenticated_checks_first_then_launches_the_app() {
    let p = pki();
    let (addr, h) = spawn(&p, Cheat::Honest);
    let tls = connect_tls(addr, Duration::from_secs(2)).unwrap();
    let cfg = AuthConfig {
        policy: AuthPolicy::Report,
        roots: vec![p.root_der.clone()],
    };
    let (session, outcome) = open_authenticated(tls, &cfg).unwrap();
    assert_eq!(outcome, AuthOutcome::Verified);
    assert_eq!(session.transport_id, "web-1");
    drop(session);
    let seen = h.join().unwrap();
    let auth_at = seen.iter().position(|n| n == NS_DEVICEAUTH).unwrap();
    let launch_at = seen.iter().position(|n| n == NS_RECEIVER).unwrap();
    assert!(
        auth_at < launch_at,
        "the device is checked before the app is launched: {seen:?}"
    );
}
