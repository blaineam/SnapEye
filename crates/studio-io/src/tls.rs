//! TLS for `rtmps://` (and later WHIP over HTTPS): rustls with the operating system's trusted
//! roots, so a certificate the user's computer trusts works and nothing is bundled.

use crate::rtmp::{RtmpError, Transport};
use rustls::pki_types::{CertificateDer, ServerName};
use std::sync::Arc;
use std::time::Duration;

/// Roots to trust: the system's, plus any extra (tests use a self-signed certificate).
pub fn client_config(extra_roots: &[CertificateDer<'static>]) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    for c in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(c);
    }
    for c in extra_roots {
        let _ = roots.add(c.clone());
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring supports the default protocol versions")
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// Open a TLS connection. Certificate problems are reported in words, not codes.
pub fn connect(
    host: &str,
    port: u16,
    timeout: Duration,
    config: Arc<rustls::ClientConfig>,
) -> Result<Box<dyn Transport>, RtmpError> {
    let tcp = crate::rtmp::tcp_connect(host, port, timeout)?;
    let name = ServerName::try_from(host.to_owned())
        .map_err(|_| RtmpError::BadUrl("bad host name".into()))?;
    let conn = rustls::ClientConnection::new(config, name)
        .map_err(|e| RtmpError::Protocol(e.to_string()))?;
    let mut tls = rustls::StreamOwned::new(conn, tcp);
    // Finish the handshake now so a bad certificate fails here, with a clear message.
    while tls.conn.is_handshaking() {
        tls.conn.complete_io(&mut tls.sock).map_err(|e| {
            RtmpError::Protocol(format!(
                "a secure connection to {host} could not be made ({e}). Check the address, and that this computer's date and time are right."
            ))
        })?;
    }
    Ok(Box::new(tls))
}

/// SHA-256 of a certificate, as lowercase hex: the pin.
pub fn fingerprint(der: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(der)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Accepts exactly the certificate whose fingerprint was pinned (or, with no pin, anything, but
/// remembering what it saw: used only to show the user the fingerprint before they trust it).
#[derive(Debug)]
struct PinVerifier {
    pin: Option<String>,
    seen: std::sync::Mutex<Option<String>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let fp = fingerprint(end_entity);
        *self.seen.lock().unwrap() = Some(fp.clone());
        match &self.pin {
            Some(p) if *p != fp => Err(rustls::Error::General(
                "this is not the certificate you trusted for this camera".into(),
            )),
            _ => Ok(rustls::client::danger::ServerCertVerified::assertion()),
        }
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            m,
            c,
            d,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            m,
            c,
            d,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn pin_config(pin: Option<String>) -> (Arc<rustls::ClientConfig>, Arc<PinVerifier>) {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let v = Arc::new(PinVerifier {
        pin,
        seen: Default::default(),
        provider: provider.clone(),
    });
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(v.clone())
        .with_no_client_auth();
    (Arc::new(cfg), v)
}

/// A configuration for a camera with a self-signed certificate: with a pin, only that
/// certificate is accepted; without one, the system's trusted roots decide as usual.
pub fn client_config_pinned(pin: Option<&str>) -> Arc<rustls::ClientConfig> {
    match pin {
        Some(p) => pin_config(Some(p.to_ascii_lowercase())).0,
        None => client_config(&[]),
    }
}

/// Connect once, trusting nothing, only to read the certificate's fingerprint so the user can be
/// asked "is this your camera?" before it is pinned. No data is sent.
pub fn fetch_fingerprint(host: &str, port: u16, timeout: Duration) -> Result<String, RtmpError> {
    let (cfg, v) = pin_config(None);
    connect(host, port, timeout, cfg)?;
    let seen = v.seen.lock().unwrap().clone();
    seen.ok_or_else(|| RtmpError::Protocol("the device presented no certificate".into()))
}
