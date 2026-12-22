use medalcraft_core::{Error, Result, cloud::CredentialRef};
use std::{collections::HashMap, sync::Mutex};

/// Secret storage: Secret Service on Linux / Credential Manager on Windows.
/// Values never appear in Debug output or logs; there is no plaintext fallback.
pub trait CredentialStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>>;
    fn set(&self, key: &str, secret: &str) -> Result<()>;
    fn remove(&self, key: &str) -> Result<()>;
    fn delete(&self, credentials: &CredentialRef) -> Result<()> {
        self.remove(&credentials.0)
    }
}

/// Process-local store for tests and for users who refuse persistent storage.
#[derive(Default)]
pub struct MemoryCredentialStore {
    values: Mutex<HashMap<String, String>>,
}

impl CredentialStore for MemoryCredentialStore {
    fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .values
            .lock()
            .map_err(|_| Error::InvalidState("credential store poisoned"))?
            .get(key)
            .cloned())
    }
    fn set(&self, key: &str, secret: &str) -> Result<()> {
        self.values
            .lock()
            .map_err(|_| Error::InvalidState("credential store poisoned"))?
            .insert(key.to_owned(), secret.to_owned());
        Ok(())
    }
    fn remove(&self, key: &str) -> Result<()> {
        self.values
            .lock()
            .map_err(|_| Error::InvalidState("credential store poisoned"))?
            .remove(key);
        Ok(())
    }
}

#[cfg(feature = "google-drive")]
pub use keyring_store::KeyringCredentialStore;

#[cfg(feature = "google-drive")]
mod keyring_store {
    use super::CredentialStore;
    use medalcraft_core::{Error, Result};

    pub const SERVICE: &str = "MedalCraft";

    /// OS keyring. A locked or missing Secret Service is reported as an error.
    pub struct KeyringCredentialStore {
        service: String,
    }

    impl KeyringCredentialStore {
        /// A profile keeps its own secrets, so signing out there leaves the others alone.
        pub fn new(profile: Option<&str>) -> Self {
            Self {
                service: profile.map_or(SERVICE.into(), |p| format!("{SERVICE} {p}")),
            }
        }

        fn entry(&self, key: &str) -> Result<keyring::Entry> {
            keyring::Entry::new(&self.service, key)
                .map_err(|e| Error::Storage(format!("secure storage unavailable: {e}")))
        }
    }

    impl CredentialStore for KeyringCredentialStore {
        fn get(&self, key: &str) -> Result<Option<String>> {
            match self.entry(key)?.get_password() {
                Ok(v) => Ok(Some(v)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(Error::Storage(format!("secure storage read failed: {e}"))),
            }
        }
        fn set(&self, key: &str, secret: &str) -> Result<()> {
            self.entry(key)?
                .set_password(secret)
                .map_err(|e| Error::Storage(format!("secure storage write failed: {e}")))
        }
        fn remove(&self, key: &str) -> Result<()> {
            match self.entry(key)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(Error::Storage(format!("secure storage delete failed: {e}"))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trip() {
        let s = MemoryCredentialStore::default();
        assert_eq!(s.get("k").unwrap(), None);
        s.set("k", "v").unwrap();
        assert_eq!(s.get("k").unwrap().as_deref(), Some("v"));
        s.delete(&CredentialRef("k".into())).unwrap();
        assert_eq!(s.get("k").unwrap(), None);
    }
}
