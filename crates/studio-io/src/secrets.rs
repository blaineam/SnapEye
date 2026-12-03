//! Stream keys and other secrets live in the operating system's credential store, never in
//! settings files, project files or logs. Settings keep only a [`StreamTarget`], which names the
//! account the key is stored under.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("The system credential store could not be used: {0}")]
    Store(String),
    #[error("This computer has no credential store SnapEye can use yet, so the stream key cannot be saved safely. Type it in each time instead.")]
    Unsupported,
}

pub trait SecretStore: Send + Sync {
    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError>;
    fn get(&self, account: &str) -> Result<Option<String>, SecretError>;
    fn delete(&self, account: &str) -> Result<(), SecretError>;
}

/// For tests and as the fallback while a platform's store is not written.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl SecretStore for MemoryStore {
    fn set(&self, a: &str, s: &str) -> Result<(), SecretError> {
        self.0.lock().unwrap().insert(a.into(), s.into());
        Ok(())
    }
    fn get(&self, a: &str) -> Result<Option<String>, SecretError> {
        Ok(self.0.lock().unwrap().get(a).cloned())
    }
    fn delete(&self, a: &str) -> Result<(), SecretError> {
        self.0.lock().unwrap().remove(a);
        Ok(())
    }
}

/// A store that refuses, with a friendly message (platforms whose store is not wired up).
pub struct NoStore;
impl SecretStore for NoStore {
    fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
        Err(SecretError::Unsupported)
    }
    fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
        Err(SecretError::Unsupported)
    }
    fn delete(&self, _: &str) -> Result<(), SecretError> {
        Err(SecretError::Unsupported)
    }
}

/// The platform's store: Windows Credential Manager on Windows; others report `Unsupported`
/// until their owners wire up Keychain and Secret Service.
pub fn default_store() -> Box<dyn SecretStore> {
    #[cfg(windows)]
    {
        Box::new(WindowsStore::new("SnapEye Studio"))
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(KeychainStore::new("SnapEye Studio"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Box::new(NoStore)
    }
}

#[cfg(windows)]
pub use win::WindowsStore;

#[cfg(target_os = "macos")]
pub use mac::KeychainStore;

#[cfg(target_os = "macos")]
mod mac {
    use super::{SecretError, SecretStore};
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    /// The macOS login keychain, as generic passwords under a service name.
    pub struct KeychainStore {
        service: String,
    }

    impl KeychainStore {
        pub fn new(service: &str) -> Self {
            Self {
                service: service.into(),
            }
        }
    }

    /// errSecItemNotFound
    const NOT_FOUND: i32 = -25300;

    impl SecretStore for KeychainStore {
        fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
            set_generic_password(&self.service, account, secret.as_bytes())
                .map_err(|e| SecretError::Store(e.to_string()))
        }
        fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
            match get_generic_password(&self.service, account) {
                Ok(b) => Ok(Some(String::from_utf8_lossy(&b).into_owned())),
                Err(e) if e.code() == NOT_FOUND => Ok(None),
                Err(e) => Err(SecretError::Store(e.to_string())),
            }
        }
        fn delete(&self, account: &str) -> Result<(), SecretError> {
            match delete_generic_password(&self.service, account) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == NOT_FOUND => Ok(()),
                Err(e) => Err(SecretError::Store(e.to_string())),
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use super::{SecretError, SecretStore};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_FLAGS,
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    /// Windows Credential Manager, as generic credentials named `<service>/<account>`.
    pub struct WindowsStore {
        service: String,
    }

    impl WindowsStore {
        pub fn new(service: &str) -> Self {
            Self {
                service: service.into(),
            }
        }
        fn target(&self, account: &str) -> Vec<u16> {
            format!("{}/{account}", self.service)
                .encode_utf16()
                .chain(Some(0))
                .collect()
        }
    }

    fn err(e: windows::core::Error) -> SecretError {
        SecretError::Store(e.message())
    }

    impl SecretStore for WindowsStore {
        fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
            let mut target = self.target(account);
            let mut user: Vec<u16> = account.encode_utf16().chain(Some(0)).collect();
            let blob = secret.as_bytes();
            let cred = CREDENTIALW {
                Flags: CRED_FLAGS(0),
                Type: CRED_TYPE_GENERIC,
                TargetName: windows::core::PWSTR(target.as_mut_ptr()),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_ptr() as *mut u8,
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                UserName: windows::core::PWSTR(user.as_mut_ptr()),
                ..Default::default()
            };
            // SAFETY: `cred` points at buffers that outlive the call; the OS copies them.
            unsafe { CredWriteW(&cred, 0) }.map_err(err)
        }

        fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
            let target = self.target(account);
            let mut out: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: on success `out` is a credential we free below.
            let r =
                unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut out) };
            match r {
                Ok(()) => {
                    // SAFETY: the blob is `CredentialBlobSize` bytes.
                    let s = unsafe {
                        let c = &*out;
                        let bytes = std::slice::from_raw_parts(
                            c.CredentialBlob,
                            c.CredentialBlobSize as usize,
                        );
                        let s = String::from_utf8_lossy(bytes).into_owned();
                        CredFree(out as *const _);
                        s
                    };
                    Ok(Some(s))
                }
                Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(None),
                Err(e) => Err(err(e)),
            }
        }

        fn delete(&self, account: &str) -> Result<(), SecretError> {
            let target = self.target(account);
            // SAFETY: valid NUL-terminated target.
            match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
                Ok(()) => Ok(()),
                Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
                Err(e) => Err(err(e)),
            }
        }
    }
}

/// What a settings file may say about a destination: everything except the key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamTarget {
    pub name: String,
    /// `rtmps://a.rtmp.youtube.com/live2`, an SRT address, or a WHIP endpoint.
    pub server: String,
    /// The credential-store account that holds the key.
    pub key_account: String,
}

impl StreamTarget {
    pub fn new(name: &str, server: &str) -> Self {
        let slug: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        Self {
            name: name.into(),
            server: server.into(),
            key_account: format!("stream-key/{slug}"),
        }
    }
    pub fn save_key(&self, store: &dyn SecretStore, key: &str) -> Result<(), SecretError> {
        store.set(&self.key_account, key)
    }
    pub fn load_key(&self, store: &dyn SecretStore) -> Result<Option<String>, SecretError> {
        store.get(&self.key_account)
    }
    /// Build the publishing address for RTMP(S).
    pub fn rtmp_url(
        &self,
        store: &dyn SecretStore,
    ) -> Result<crate::rtmp::RtmpUrl, crate::rtmp::RtmpError> {
        let key = self.load_key(store).ok().flatten().ok_or_else(|| {
            crate::rtmp::RtmpError::BadUrl(format!("no stream key is saved for {}", self.name))
        })?;
        crate::rtmp::RtmpUrl::new(&self.server, &key)
    }
}

/// Replace every occurrence of each secret in `text` (for log lines and error messages).
pub fn redact(text: &str, secrets: &[&str]) -> String {
    let mut out = text.to_owned();
    for s in secrets.iter().filter(|s| s.len() >= 4) {
        out = out.replace(s, "****");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_never_reaches_a_settings_file() {
        let store = MemoryStore::default();
        let t = StreamTarget::new("YouTube Main", "rtmps://a.rtmp.youtube.com/live2");
        t.save_key(&store, "abcd-efgh-1234").unwrap();
        let json = serde_json::to_string(&t).unwrap();
        assert!(!json.contains("abcd-efgh-1234"), "{json}");
        assert!(json.contains("stream-key/youtube-main"));
        assert_eq!(
            t.load_key(&store).unwrap().as_deref(),
            Some("abcd-efgh-1234")
        );
        let url = t.rtmp_url(&store).unwrap();
        assert_eq!(url.key(), "abcd-efgh-1234");
        assert!(!format!("{url:?}").contains("abcd-efgh-1234"));
        let back: StreamTarget = serde_json::from_str(&json).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn a_missing_key_is_a_clear_error() {
        let t = StreamTarget::new("Nothing saved", "rtmp://x/live");
        let e = t.rtmp_url(&MemoryStore::default()).unwrap_err().to_string();
        assert!(e.contains("no stream key is saved"), "{e}");
    }

    #[test]
    fn redaction_removes_secrets_from_text() {
        assert_eq!(
            redact("publish live/abcd-1234 failed", &["abcd-1234"]),
            "publish live/**** failed"
        );
        assert_eq!(redact("short", &["ab"]), "short");
    }

    #[test]
    fn platforms_without_a_store_say_so() {
        let e = NoStore.set("a", "b").unwrap_err().to_string();
        assert!(e.contains("Type it in each time"));
    }

    /// The real login keychain round trip (runs on the macOS CI runner and on a Mac).
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keychain_round_trip() {
        let s = KeychainStore::new("SnapEye Studio Test");
        let acct = format!("test-{}", std::process::id());
        assert_eq!(s.get(&acct).unwrap(), None);
        s.set(&acct, "k-é-123").unwrap();
        assert_eq!(s.get(&acct).unwrap().as_deref(), Some("k-é-123"));
        s.set(&acct, "replaced").unwrap();
        assert_eq!(s.get(&acct).unwrap().as_deref(), Some("replaced"));
        s.delete(&acct).unwrap();
        assert_eq!(s.get(&acct).unwrap(), None);
        s.delete(&acct).unwrap();
    }

    /// The real Credential Manager round trip (runs on the Windows CI runner).
    #[cfg(windows)]
    #[test]
    fn windows_credential_manager_round_trip() {
        let s = WindowsStore::new("SnapEye Studio Test");
        let acct = format!("test-{}", std::process::id());
        assert_eq!(s.get(&acct).unwrap(), None);
        s.set(&acct, "k-é-123").unwrap();
        assert_eq!(s.get(&acct).unwrap().as_deref(), Some("k-é-123"));
        s.set(&acct, "replaced").unwrap();
        assert_eq!(s.get(&acct).unwrap().as_deref(), Some("replaced"));
        s.delete(&acct).unwrap();
        assert_eq!(s.get(&acct).unwrap(), None);
        s.delete(&acct).unwrap(); // deleting twice is fine
    }
}
