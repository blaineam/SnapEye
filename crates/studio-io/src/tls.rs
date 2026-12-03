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
