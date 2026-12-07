//! Where the phone remote's private key lives: the operating system's credential store (the one
//! that holds stream keys), or, on a Linux desktop without one, a file only its owner can read.

use crate::secrets::{default_store, SecretStore};
use snapeye_remote::{FileIdentity, IdentityStore};
use std::path::PathBuf;
use std::sync::Arc;

const ACCOUNT: &str = "remote-identity";

pub struct RemoteIdentity {
    store: Box<dyn SecretStore>,
    file: FileIdentity,
}

impl RemoteIdentity {
    /// True when the key is (or would be) kept in the file, so the app can say so.
    pub fn in_file(&self) -> bool {
        !self.store.persistent() || self.file.0.exists()
    }
}

impl IdentityStore for RemoteIdentity {
    fn load(&self) -> Result<Option<String>, String> {
        if let Some(saved) = self.file.load()? {
            return Ok(Some(saved));
        }
        if !self.store.persistent() {
            return Ok(None);
        }
        self.store.get(ACCOUNT).map_err(|e| e.to_string())
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        if self.store.persistent() && self.store.set(ACCOUNT, secret).is_ok() {
            let _ = std::fs::remove_file(&self.file.0);
            return Ok(());
        }
        self.file.save(secret)
    }
}

/// `file` is used only where there is no credential store.
pub fn remote_identity(file: PathBuf) -> Arc<RemoteIdentity> {
    Arc::new(RemoteIdentity {
        store: default_store(),
        file: FileIdentity(file),
    })
}
