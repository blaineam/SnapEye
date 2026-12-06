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
    /// True when what is stored survives closing the app (an operating-system credential store).
    /// False for the in-memory fallback, which the UI words as "kept until SnapEye closes".
    fn persistent(&self) -> bool {
        true
    }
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

/// The honest fallback where the system has no credential store SnapEye can use (a Linux desktop without
/// `secret-tool`): keys live in memory for this run only, are never written anywhere, and the UI says so.
#[derive(Default)]
pub struct SessionStore(MemoryStore);
impl SecretStore for SessionStore {
    fn set(&self, a: &str, s: &str) -> Result<(), SecretError> {
        self.0.set(a, s)
    }
    fn get(&self, a: &str) -> Result<Option<String>, SecretError> {
        self.0.get(a)
    }
    fn delete(&self, a: &str) -> Result<(), SecretError> {
        self.0.delete(a)
    }
    fn persistent(&self) -> bool {
        false
    }
}

/// The platform's store: Windows Credential Manager on Windows; others report `Unsupported`
/// until their owners wire up Keychain and Secret Service.
/// Tests of programs that build their own store with [`default_store`] (the Studio host) call
/// this first, so nothing is written to the real credential store.
#[doc(hidden)]
pub fn use_memory_store_for_tests() {
    let _ = TEST_STORE.set(std::sync::Arc::new(MemoryStore::default()));
}

static TEST_STORE: std::sync::OnceLock<std::sync::Arc<MemoryStore>> = std::sync::OnceLock::new();

struct SharedStore(std::sync::Arc<MemoryStore>);
impl SecretStore for SharedStore {
    fn set(&self, a: &str, s: &str) -> Result<(), SecretError> {
        self.0.set(a, s)
    }
    fn get(&self, a: &str) -> Result<Option<String>, SecretError> {
        self.0.get(a)
    }
    fn delete(&self, a: &str) -> Result<(), SecretError> {
        self.0.delete(a)
    }
}

pub fn default_store() -> Box<dyn SecretStore> {
    if let Some(m) = TEST_STORE.get() {
        return Box::new(SharedStore(m.clone()));
    }
    platform_store()
}

fn platform_store() -> Box<dyn SecretStore> {
    #[cfg(windows)]
    {
        Box::new(WindowsStore::new("SnapEye Studio"))
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        // macOS: the login keychain. iOS and iPadOS: the app's Keychain, this device only and not synced.
        Box::new(KeychainStore::new("SnapEye Studio"))
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "ios")))]
    {
        // Linux: the desktop's Secret Service (GNOME Keyring, KWallet) through `secret-tool`
        // when that is installed; otherwise keys are held in memory for this run only (and the UI says so).
        match SecretToolStore::new("SnapEye Studio") {
            Some(s) => Box::new(s),
            None => Box::new(SessionStore::default()),
        }
    }
}

#[cfg(all(unix, not(target_os = "ios")))]
pub use secret_tool::SecretToolStore;

#[cfg(windows)]
pub use win::WindowsStore;

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use mac::KeychainStore;

/// The freedesktop Secret Service through the `secret-tool` program (libsecret's command line;
/// run as a separate program, never linked or bundled). The secret goes in on standard input and
/// out on standard output, never on a command line.
#[cfg(all(unix, not(target_os = "ios")))]
mod secret_tool {
    use super::{SecretError, SecretStore};
    use std::io::Write;
    use std::process::{Command, Stdio};

    pub struct SecretToolStore {
        program: std::path::PathBuf,
        service: String,
    }

    impl SecretToolStore {
        /// `None` when `secret-tool` is not on the PATH.
        pub fn new(service: &str) -> Option<Self> {
            let path = std::env::var_os("PATH")?;
            let program = std::env::split_paths(&path)
                .map(|d| d.join("secret-tool"))
                .find(|p| p.is_file())?;
            Some(Self::with_program(program, service))
        }

        pub fn with_program(program: std::path::PathBuf, service: &str) -> Self {
            Self {
                program,
                service: service.into(),
            }
        }

        fn run(
            &self,
            args: &[&str],
            account: &str,
            stdin: Option<&str>,
        ) -> Result<(bool, String, String), SecretError> {
            let mut c = Command::new(&self.program);
            c.args(args)
                .args(["service", &self.service, "account", account])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = c
                .spawn()
                .map_err(|e| SecretError::Store(format!("secret-tool: {e}")))?;
            if let Some(mut si) = child.stdin.take() {
                if let Some(t) = stdin {
                    let _ = si.write_all(t.as_bytes());
                }
            }
            let out = child
                .wait_with_output()
                .map_err(|e| SecretError::Store(format!("secret-tool: {e}")))?;
            Ok((
                out.status.success(),
                String::from_utf8_lossy(&out.stdout).into_owned(),
                String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            ))
        }
    }

    impl SecretStore for SecretToolStore {
        fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
            let label = format!("{} ({account})", self.service);
            let label_arg = format!("--label={label}");
            let (ok, _, err) = self.run(&["store", &label_arg], account, Some(secret))?;
            if ok {
                Ok(())
            } else {
                Err(SecretError::Store(err))
            }
        }
        fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
            let (ok, out, err) = self.run(&["lookup"], account, None)?;
            match (ok, out.is_empty(), err.is_empty()) {
                (true, false, _) => Ok(Some(out)),
                (_, true, true) => Ok(None), // not found: no output, no complaint
                (_, _, false) => Err(SecretError::Store(err)),
                _ => Ok(None),
            }
        }
        fn delete(&self, account: &str) -> Result<(), SecretError> {
            let (ok, _, err) = self.run(&["clear"], account, None)?;
            if ok || err.is_empty() {
                Ok(())
            } else {
                Err(SecretError::Store(err))
            }
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod mac {
    use super::{SecretError, SecretStore};
    #[cfg(not(target_os = "ios"))]
    use security_framework::passwords::set_generic_password;
    use security_framework::passwords::{delete_generic_password, get_generic_password};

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
            #[cfg(target_os = "ios")]
            {
                use security_framework::access_control::{ProtectionMode, SecAccessControl};
                use security_framework::passwords::{
                    set_generic_password_options, PasswordOptions,
                };
                // This device only (never synced to iCloud, never in a backup that restores elsewhere), readable
                // once the device has been unlocked after boot so a stream can keep running with the screen off.
                let mut o = PasswordOptions::new_generic_password(&self.service, account);
                let ac = SecAccessControl::create_with_protection(
                    Some(ProtectionMode::AccessibleAfterFirstUnlockThisDeviceOnly),
                    0,
                )
                .map_err(|e| SecretError::Store(e.to_string()))?;
                o.set_access_control(ac);
                o.set_access_synchronized(Some(false));
                set_generic_password_options(secret.as_bytes(), o)
                    .map_err(|e| SecretError::Store(e.to_string()))
            }
            #[cfg(not(target_os = "ios"))]
            {
                set_generic_password(&self.service, account, secret.as_bytes())
                    .map_err(|e| SecretError::Store(e.to_string()))
            }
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

    /// The real login keychain: save, "relaunch" (a second store object), read back, replace, delete.
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_keychain_round_trip_survives_a_new_store_object() {
        let service = format!("SnapEye Studio Test {}", std::process::id());
        let acct = "stream-key/test";
        let a = KeychainStore::new(&service);
        assert_eq!(a.get(acct).unwrap(), None);
        a.set(acct, "k-é-123").unwrap();
        let relaunched = KeychainStore::new(&service);
        assert_eq!(relaunched.get(acct).unwrap().as_deref(), Some("k-é-123"));
        relaunched.set(acct, "replaced").unwrap();
        assert_eq!(a.get(acct).unwrap().as_deref(), Some("replaced"));
        assert!(a.persistent());
        a.delete(acct).unwrap();
        assert_eq!(a.get(acct).unwrap(), None);
        a.delete(acct).unwrap();
    }

    #[test]
    fn the_session_fallback_keeps_keys_in_memory_and_says_so() {
        let s = SessionStore::default();
        assert!(!s.persistent());
        s.set("a", "k1").unwrap();
        assert_eq!(s.get("a").unwrap().as_deref(), Some("k1"));
        assert_eq!(
            SessionStore::default().get("a").unwrap(),
            None,
            "a new run starts empty"
        );
        s.delete("a").unwrap();
        assert_eq!(s.get("a").unwrap(), None);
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

    /// The Secret Service store against a stand-in `secret-tool` (a shell script that keeps
    /// secrets in files and behaves like the real one: secret on stdin for `store`, printed
    /// without a newline by `lookup`, exit 1 and silence when absent, a complaint when the
    /// service is unreachable). Runs everywhere with a POSIX shell.
    #[cfg(unix)]
    #[test]
    fn secret_tool_store_round_trip_with_a_stand_in_program() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("snapeye-st-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prog = dir.join("secret-tool");
        std::fs::write(
            &prog,
            format!(
                r#"#!/bin/sh
d="{}"
cmd="$1"; shift
while [ "${{1#--}}" != "$1" ]; do shift; done
[ "$1" = service ] && [ "$3" = account ] || exit 2
f="$d/$4"
[ -n "$BREAK" ] && {{ echo "Cannot autolaunch D-Bus without X11 \$DISPLAY" >&2; exit 1; }}
case "$cmd" in
 store) cat > "$f";;
 lookup) [ -f "$f" ] || exit 1; printf '%s' "$(cat "$f")";;
 clear) rm -f "$f";;
esac
"#,
                dir.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        let s = SecretToolStore::with_program(prog, "SnapEye Studio Test");
        assert_eq!(s.get("acct").unwrap(), None);
        s.set("acct", "k-é-123 with spaces").unwrap();
        assert_eq!(
            s.get("acct").unwrap().as_deref(),
            Some("k-é-123 with spaces")
        );
        s.set("acct", "replaced").unwrap();
        assert_eq!(s.get("acct").unwrap().as_deref(), Some("replaced"));
        s.delete("acct").unwrap();
        assert_eq!(s.get("acct").unwrap(), None);
        s.delete("acct").unwrap();
        // the secret never appears on a command line: it is on stdin only
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real thing: only when asked (the Linux CI job starts a keyring under dbus).
    #[cfg(unix)]
    #[test]
    fn real_secret_service_round_trip_when_asked() {
        if std::env::var_os("SNAPEYE_REAL_SECRET_SERVICE").is_none() {
            return;
        }
        let s = SecretToolStore::new("SnapEye Studio Test").expect("secret-tool is installed");
        let acct = format!("test-{}", std::process::id());
        assert_eq!(s.get(&acct).unwrap(), None);
        s.set(&acct, "k-é-123")
            .expect("saving to the Secret Service");
        assert_eq!(s.get(&acct).unwrap().as_deref(), Some("k-é-123"));
        s.delete(&acct).unwrap();
        assert_eq!(s.get(&acct).unwrap(), None);
    }
}
