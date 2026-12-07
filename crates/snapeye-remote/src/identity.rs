//! Who the computer is: one ECDSA P-256 key. Phones remember the hash of its public half (the
//! "pin", from the pairing code) and refuse any other, so no certificate authority is involved.

use base64::Engine as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;

/// Where the private key is kept. The apps use the operating system's credential store.
pub trait IdentityStore: Send + Sync {
    /// `Ok(None)` only when nothing was ever saved. A key that exists but cannot be read is an
    /// error: replacing it silently would break every pairing without saying why.
    fn load(&self) -> Result<Option<String>, String>;
    fn save(&self, secret: &str) -> Result<(), String>;
}

/// A file only its owner can read, for computers without a credential store.
pub struct FileIdentity(pub PathBuf);

impl IdentityStore for FileIdentity {
    fn load(&self) -> Result<Option<String>, String> {
        match std::fs::read_to_string(&self.0) {
            Ok(s) => Ok(Some(s.trim().to_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
    fn save(&self, secret: &str) -> Result<(), String> {
        write_private(&self.0, secret.as_bytes()).map_err(|e| e.to_string())
    }
}

/// Write `bytes` to `path` so that only the owner can read it, replacing it in one step.
pub(crate) fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("part");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&part)?.write_all(bytes)?;
    std::fs::rename(&part, path)
}

pub(crate) struct Identity {
    pub pin: String,
    pub tls: Arc<rustls::ServerConfig>,
}

/// The pin of a public key given as SubjectPublicKeyInfo DER: base64url (no padding) of its SHA-256.
pub fn pin_of(spki: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(spki))
}

fn b64() -> base64::engine::general_purpose::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

impl Identity {
    /// The saved identity, or a new one when there is none (or `replace` is asked).
    pub fn open(store: &dyn IdentityStore, replace: bool) -> Result<Self, String> {
        let saved = if replace { None } else { store.load()? };
        let key = match saved {
            Some(text) => {
                let der = b64().decode(text.trim()).map_err(|_| unreadable())?;
                rcgen::KeyPair::try_from(der.as_slice()).map_err(|_| unreadable())?
            }
            None => {
                let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
                    .map_err(|e| e.to_string())?;
                store.save(&b64().encode(key.serialize_der()))?;
                key
            }
        };
        let cert = rcgen::CertificateParams::new(vec!["snapeye.local".into()])
            .and_then(|p| p.self_signed(&key))
            .map_err(|e| e.to_string())?;
        let spki = rcgen::PublicKeyData::subject_public_key_info(&key);
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| e.to_string())?
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(cert.der().to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )
            .map_err(|e| e.to_string())?;
        Ok(Self {
            pin: pin_of(&spki),
            tls: Arc::new(tls),
        })
    }
}

pub(crate) fn unreadable() -> String {
    "The remote's saved identity could not be read. Reset pairing to make a new one.".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same vector the iOS and Android tests use.
    #[test]
    fn the_pin_matches_the_shared_vector() {
        let spki = b64()
            .decode("MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAECJ+flhfWJBXMBOiZ4BZWi8v9Kr1hYEfoHyIfwYoQw2nvokd96fdBJ3CGO+BghmJLXNW4Crkx+hMFEsK28Tvk+g==")
            .unwrap();
        assert_eq!(pin_of(&spki), "0H8Cg1cC9po305Qt9m6nD7vg6b1BGEwrUr5a7swTWxU");
    }
}
