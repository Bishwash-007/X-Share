//! Private-key storage.

use std::collections::HashMap;
use std::sync::Mutex;

use zeroize::Zeroizing;

use crate::{DeviceIdentity, IdentityError};

/// Storage for secret bytes (the identity private key). Implementations must
/// keep secrets out of plaintext files and logs: OS keychains, hardware-backed
/// keystores, or memory.
pub trait SecretStore {
    /// Loads a secret, or `None` if absent.
    fn load(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, IdentityError>;
    /// Stores (or replaces) a secret.
    fn store(&self, name: &str, secret: &[u8]) -> Result<(), IdentityError>;
    /// Deletes a secret; deleting an absent secret succeeds.
    fn delete(&self, name: &str) -> Result<(), IdentityError>;
}

/// Volatile in-memory store (tests and ephemeral identities).
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    secrets: Mutex<HashMap<String, Zeroizing<Vec<u8>>>>,
}

impl SecretStore for MemorySecretStore {
    fn load(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, IdentityError> {
        let map = self
            .secrets
            .lock()
            .map_err(|_| IdentityError::SecretStore("poisoned".into()))?;
        Ok(map.get(name).cloned())
    }
    fn store(&self, name: &str, secret: &[u8]) -> Result<(), IdentityError> {
        let mut map = self
            .secrets
            .lock()
            .map_err(|_| IdentityError::SecretStore("poisoned".into()))?;
        map.insert(name.to_owned(), Zeroizing::new(secret.to_vec()));
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), IdentityError> {
        let mut map = self
            .secrets
            .lock()
            .map_err(|_| IdentityError::SecretStore("poisoned".into()))?;
        map.remove(name);
        Ok(())
    }
}

/// OS keychain store: macOS Keychain, Windows Credential Manager, or Linux
/// Secret Service, via the `keyring` crate. Entries are
/// `(service, name)` pairs holding raw secret bytes.
#[cfg(feature = "os-keyring")]
#[derive(Debug, Clone)]
pub struct OsKeyringStore {
    service: String,
}

#[cfg(feature = "os-keyring")]
impl OsKeyringStore {
    /// Creates a store that namespaces entries under `service`
    /// (e.g. `dev.xshare.cli`).
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, name: &str) -> Result<keyring::Entry, IdentityError> {
        keyring::Entry::new(&self.service, name)
            .map_err(|e| IdentityError::SecretStore(e.to_string()))
    }
}

#[cfg(feature = "os-keyring")]
impl SecretStore for OsKeyringStore {
    fn load(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, IdentityError> {
        match self.entry(name)?.get_secret() {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(IdentityError::SecretStore(e.to_string())),
        }
    }
    fn store(&self, name: &str, secret: &[u8]) -> Result<(), IdentityError> {
        self.entry(name)?
            .set_secret(secret)
            .map_err(|e| IdentityError::SecretStore(e.to_string()))
    }
    fn delete(&self, name: &str) -> Result<(), IdentityError> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(IdentityError::SecretStore(e.to_string())),
        }
    }
}

/// Loads the identity stored under `name`, creating and storing a new one if
/// absent. Returns the identity and whether it was newly created.
pub fn load_or_create_identity(
    store: &dyn SecretStore,
    name: &str,
) -> Result<(DeviceIdentity, bool), IdentityError> {
    if let Some(pkcs8) = store.load(name)? {
        return Ok((DeviceIdentity::from_pkcs8(&pkcs8)?, false));
    }
    let identity = DeviceIdentity::generate()?;
    store.store(name, identity.private_key_pkcs8())?;
    Ok((identity, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_persists_in_store() {
        let store = MemorySecretStore::default();
        let (a, created) = load_or_create_identity(&store, "p").unwrap();
        assert!(created);
        let (b, created) = load_or_create_identity(&store, "p").unwrap();
        assert!(!created);
        assert_eq!(a.device_id(), b.device_id());
        store.delete("p").unwrap();
        let (c, created) = load_or_create_identity(&store, "p").unwrap();
        assert!(created);
        assert_ne!(a.device_id(), c.device_id());
    }
}
