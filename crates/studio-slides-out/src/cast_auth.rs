//! The Cast device-authentication check (`urn:x-cast:com.google.cast.tp.deviceauth`).
//!
//! A Cast receiver proves it is a genuine device: it signs our random nonce together with the TLS
//! certificate it just showed us, using a key whose certificate chains to Google's Cast root. We send the
//! challenge, verify the signature against the certificate the receiver sends back, check that the nonce
//! is the one we sent and that the signed data names *this* TLS channel (so a man in the middle cannot
//! replay a genuine device's answer), and, when trust anchors are supplied, verify the certificate chain.
//!
//! Google's Cast root certificates are not bundled: the host passes the roots it trusts in
//! [`AuthConfig::roots`]. Without roots the result is [`AuthOutcome::SignatureOnly`]: the signature and
//! channel binding are proven, but not who issued the device's certificate.

use std::io::{Read, Write};

use rustls::pki_types::{CertificateDer, UnixTime};
use serde_json::Value;

use crate::cast::{
    put_bytes, put_varint, read_message, write_message, CastError, CastMessage, CastSession,
    Payload, PLATFORM_RECEIVER, SENDER_ID,
};

/// Signature algorithms accepted along the certificate chain (SHA-1 chains, which some old Cast
/// certificates use, are deliberately not accepted).
static CHAIN_ALGS: &[&dyn rustls::pki_types::SignatureVerificationAlgorithm] = &[
    webpki::ring::ECDSA_P256_SHA256,
    webpki::ring::ECDSA_P384_SHA384,
    webpki::ring::RSA_PKCS1_2048_8192_SHA256,
    webpki::ring::RSA_PKCS1_2048_8192_SHA384,
    webpki::ring::RSA_PKCS1_2048_8192_SHA512,
];

pub const NS_DEVICEAUTH: &str = "urn:x-cast:com.google.cast.tp.deviceauth";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AuthPolicy {
    /// Do not ask.
    Skip,
    /// Ask and report; connect either way.
    #[default]
    Report,
    /// Ask, and refuse to continue unless the chain to a supplied root is proven.
    Require,
}

#[derive(Clone, Debug, Default)]
pub struct AuthConfig {
    pub policy: AuthPolicy,
    /// DER certificates of the roots to trust (Google's Cast roots, supplied by the host).
    pub roots: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthOutcome {
    /// Signature, channel binding and chain to a supplied root all check out.
    Verified,
    /// Signature and channel binding check out; no roots were supplied, so the issuer is unproven.
    SignatureOnly,
    /// Not asked ([`AuthPolicy::Skip`]).
    NotChecked,
    /// The device did not answer the challenge.
    NoAnswer,
    Failed(String),
}

/// `DeviceAuthMessage { challenge = 1 }` with RSASSA-PKCS1v1.5 and SHA-256.
pub fn challenge_bytes(nonce: &[u8]) -> Vec<u8> {
    let mut ch = Vec::new();
    put_varint(&mut ch, 1 << 3); // signature_algorithm
    put_varint(&mut ch, 1); // RSASSA_PKCS1v15
    put_bytes(&mut ch, 2, nonce); // sender_nonce
    put_varint(&mut ch, 3 << 3); // hash_algorithm
    put_varint(&mut ch, 1); // SHA256
    let mut o = Vec::new();
    put_bytes(&mut o, 1, &ch);
    o
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct AuthResponse {
    pub signature: Vec<u8>,
    pub client_auth_certificate: Vec<u8>,
    pub signature_algorithm: u64,
    pub sender_nonce: Vec<u8>,
    pub hash_algorithm: u64,
    pub intermediates: Vec<Vec<u8>>,
}

fn read_varint(b: &mut &[u8]) -> Option<u64> {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let (&x, rest) = b.split_first()?;
        *b = rest;
        v |= ((x & 0x7f) as u64) << shift;
        if x & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

/// Walk the fields of a protobuf message: (field number, varint value or bytes).
fn fields(mut b: &[u8]) -> Option<Vec<(u32, u64, Vec<u8>)>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let key = read_varint(&mut b)?;
        let (field, wire) = ((key >> 3) as u32, key & 7);
        match wire {
            0 => out.push((field, read_varint(&mut b)?, Vec::new())),
            2 => {
                let len = read_varint(&mut b)? as usize;
                if len > b.len() {
                    return None;
                }
                out.push((field, 0, b[..len].to_vec()));
                b = &b[len..];
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Read a `DeviceAuthMessage` and return its response (field 2), or the error it carries (field 3).
pub fn parse_response(bytes: &[u8]) -> Result<AuthResponse, String> {
    let top = fields(bytes).ok_or("malformed device-auth message")?;
    if let Some((_, _, err)) = top.iter().find(|f| f.0 == 3) {
        let code = fields(err)
            .and_then(|f| f.into_iter().find(|x| x.0 == 1).map(|x| x.1))
            .unwrap_or(0);
        return Err(format!(
            "the device reported an authentication error ({code})"
        ));
    }
    let resp = top
        .iter()
        .find(|f| f.0 == 2)
        .ok_or("no response in the device-auth message")?;
    let mut r = AuthResponse::default();
    for (f, v, data) in fields(&resp.2).ok_or("malformed response")? {
        match f {
            1 => r.signature = data,
            2 => r.client_auth_certificate = data,
            3 => r.signature_algorithm = v,
            4 => r.sender_nonce = data,
            5 => r.hash_algorithm = v,
            7 => r.intermediates.push(data),
            _ => {}
        }
    }
    Ok(r)
}

/// Encode a response the way a receiver does (used by the simulated receiver in tests).
pub fn response_bytes(r: &AuthResponse) -> Vec<u8> {
    let mut resp = Vec::new();
    put_bytes(&mut resp, 1, &r.signature);
    put_bytes(&mut resp, 2, &r.client_auth_certificate);
    put_varint(&mut resp, 3 << 3);
    put_varint(&mut resp, r.signature_algorithm);
    put_bytes(&mut resp, 4, &r.sender_nonce);
    put_varint(&mut resp, 5 << 3);
    put_varint(&mut resp, r.hash_algorithm);
    for i in &r.intermediates {
        put_bytes(&mut resp, 7, i);
    }
    let mut o = Vec::new();
    put_bytes(&mut o, 2, &resp);
    o
}

/// Check a response to our challenge. `tls_peer_cert` is the certificate the TLS handshake showed us.
pub fn verify(
    resp: &AuthResponse,
    nonce: &[u8],
    tls_peer_cert: &[u8],
    cfg: &AuthConfig,
) -> AuthOutcome {
    if resp.sender_nonce != nonce {
        return AuthOutcome::Failed("the answer is for a different challenge".into());
    }
    if resp.signature_algorithm != 1 || resp.hash_algorithm != 1 {
        return AuthOutcome::Failed(
            "the device used a signature scheme this sender does not check (only RSA PKCS#1 with SHA-256)".into(),
        );
    }
    let leaf_der = CertificateDer::from(resp.client_auth_certificate.clone());
    let Ok(leaf) = webpki::EndEntityCert::try_from(&leaf_der) else {
        return AuthOutcome::Failed("the device's certificate is not readable".into());
    };
    // the signature covers the nonce and the TLS certificate of this very connection
    let mut signed = nonce.to_vec();
    signed.extend_from_slice(tls_peer_cert);
    if leaf
        .verify_signature(
            webpki::ring::RSA_PKCS1_2048_8192_SHA256,
            &signed,
            &resp.signature,
        )
        .is_err()
    {
        return AuthOutcome::Failed(
            "the signature does not match this connection's certificate".into(),
        );
    }
    if cfg.roots.is_empty() {
        return AuthOutcome::SignatureOnly;
    }
    let root_ders: Vec<CertificateDer<'_>> = cfg
        .roots
        .iter()
        .map(|r| CertificateDer::from(r.as_slice()))
        .collect();
    let anchors: Vec<_> = root_ders
        .iter()
        .filter_map(|d| webpki::anchor_from_trusted_cert(d).ok())
        .collect();
    let inter: Vec<CertificateDer<'_>> = resp
        .intermediates
        .iter()
        .map(|i| CertificateDer::from(i.as_slice()))
        .collect();
    match leaf.verify_for_usage(
        CHAIN_ALGS,
        &anchors,
        &inter,
        UnixTime::now(),
        webpki::KeyUsage::client_auth(),
        None,
        None,
    ) {
        Ok(_) => AuthOutcome::Verified,
        Err(e) => AuthOutcome::Failed(format!(
            "the device's certificate does not chain to a trusted root ({e})"
        )),
    }
}

impl<S: Read + Write> CastSession<S> {
    /// Challenge the device and judge its answer. `tls_peer_cert` is the DER certificate from the TLS
    /// handshake (see [`peer_certificate`]). With [`AuthPolicy::Require`] anything but `Verified` is an
    /// error; with `Report` the outcome is returned and the session carries on.
    pub fn authenticate(
        &mut self,
        tls_peer_cert: &[u8],
        cfg: &AuthConfig,
    ) -> Result<AuthOutcome, CastError> {
        if cfg.policy == AuthPolicy::Skip {
            return Ok(AuthOutcome::NotChecked);
        }
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|e| CastError::Protocol(e.to_string()))?;
        let msg = CastMessage {
            source: SENDER_ID.into(),
            destination: PLATFORM_RECEIVER.into(),
            namespace: NS_DEVICEAUTH.into(),
            payload: Payload::Binary(challenge_bytes(&nonce)),
        };
        write_message(self.stream_mut(), &msg)?;
        let outcome = loop {
            let m = match read_message(self.stream_mut()) {
                Ok(m) => m,
                Err(CastError::Timeout) => break AuthOutcome::NoAnswer,
                Err(e) => return Err(e),
            };
            if m.namespace != NS_DEVICEAUTH {
                continue;
            }
            break match &m.payload {
                Payload::Binary(b) => match parse_response(b) {
                    Ok(r) => verify(&r, &nonce, tls_peer_cert, cfg),
                    Err(e) => AuthOutcome::Failed(e),
                },
                Payload::Text(t) => AuthOutcome::Failed(format!(
                    "unexpected text answer: {}",
                    serde_json::from_str::<Value>(t)
                        .map(|v| v.to_string())
                        .unwrap_or_default()
                )),
            };
        };
        if cfg.policy == AuthPolicy::Require && outcome != AuthOutcome::Verified {
            return Err(CastError::Refused(format!(
                "device authentication is required and did not pass: {outcome:?}"
            )));
        }
        Ok(outcome)
    }
}

/// The DER certificate the TV showed in the TLS handshake.
pub fn peer_certificate(tls: &crate::cast::TlsStream) -> Option<Vec<u8>> {
    tls.conn
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| c.as_ref().to_vec())
}

/// Connect to a TV, check it is a genuine Cast device as `cfg` says, then launch the media receiver.
/// The outcome is returned beside the session so the UI can show "verified", "signature only" or the
/// reason it failed.
pub fn open_authenticated(
    tls: crate::cast::TlsStream,
    cfg: &AuthConfig,
) -> Result<(CastSession<crate::cast::TlsStream>, AuthOutcome), CastError> {
    let mut s = CastSession::open_raw(tls);
    s.touch()?;
    let cert = peer_certificate(s.stream_ref())
        .ok_or_else(|| CastError::Protocol("the TV showed no certificate".into()))?;
    let outcome = s.authenticate(&cert, cfg)?;
    s.launch()?;
    Ok((s, outcome))
}
