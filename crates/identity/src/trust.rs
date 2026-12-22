//! Pinned peer keys (`docs/IDENTITY_AND_PAIRING.md` §4–§7).
//!
//! The trust store holds **public** information only (device IDs, public keys,
//! names, timestamps), so a JSON file is acceptable. It is written atomically
//! (temp file + rename).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{DeviceId, IdentityError};

const FORMAT_VERSION: u32 = 1;

/// How this device regards a peer for the current connection (never
/// persisted; serialized camelCase for the app API).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrustState {
    /// Authenticated key with no trust record: show as unverified, always ask.
    Unknown,
    /// Pairing in progress.
    Pairing,
    /// Key pinned after explicit pairing.
    Trusted,
    /// Explicitly blocked by the user.
    Blocked,
}

/// Persisted state of a record (`Unknown`/`Pairing` are never persisted).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordState {
    /// Paired and trusted.
    Trusted,
    /// Blocked.
    Blocked,
}

/// One pinned peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerRecord {
    /// Key-derived device ID.
    pub device_id: DeviceId,
    /// Pinned SPKI DER, lowercase hex.
    pub public_key_hex: String,
    /// Display name at pairing time (informational, not authenticating).
    pub display_name: String,
    /// Trust state.
    pub state: RecordState,
    /// Unix seconds of first pairing.
    pub first_paired: u64,
    /// Unix seconds of last authenticated contact.
    pub last_seen: u64,
}

#[derive(Serialize, Deserialize)]
struct FileFormat {
    version: u32,
    peers: Vec<PeerRecord>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// File-backed set of pinned peers. Changes are persisted on every mutation.
#[derive(Debug)]
pub struct TrustStore {
    path: Option<PathBuf>,
    peers: BTreeMap<DeviceId, PeerRecord>,
}

impl TrustStore {
    /// An in-memory store (tests).
    pub fn in_memory() -> Self {
        Self {
            path: None,
            peers: BTreeMap::new(),
        }
    }

    /// Opens (or starts) the store at `path`. Records whose pinned key does
    /// not hash to their device ID are rejected as corruption.
    pub fn open(path: &Path) -> Result<Self, IdentityError> {
        let err = |e: &dyn std::fmt::Display| IdentityError::TrustStore(e.to_string());
        let peers = match std::fs::read(path) {
            Ok(bytes) => {
                let file: FileFormat = serde_json::from_slice(&bytes).map_err(|e| err(&e))?;
                if file.version != FORMAT_VERSION {
                    return Err(err(&"unsupported trust store version"));
                }
                let mut peers = BTreeMap::new();
                for record in file.peers {
                    let key = (0..record.public_key_hex.len())
                        .step_by(2)
                        .map(|i| {
                            u8::from_str_radix(
                                record.public_key_hex.get(i..i + 2).unwrap_or("x"),
                                16,
                            )
                        })
                        .collect::<Result<Vec<u8>, _>>()
                        .map_err(|e| err(&e))?;
                    if DeviceId::from_spki(&key) != record.device_id {
                        return Err(err(&"record key does not match its device id"));
                    }
                    peers.insert(record.device_id.clone(), record);
                }
                peers
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(err(&e)),
        };
        Ok(Self {
            path: Some(path.to_owned()),
            peers,
        })
    }

    fn save(&self) -> Result<(), IdentityError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let err = |e: &dyn std::fmt::Display| IdentityError::TrustStore(e.to_string());
        let file = FileFormat {
            version: FORMAT_VERSION,
            peers: self.peers.values().cloned().collect(),
        };
        let json = serde_json::to_vec_pretty(&file).map_err(|e| err(&e))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| err(&e))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| err(&e))?;
        std::fs::rename(&tmp, path).map_err(|e| err(&e))
    }

    /// Trust state of an authenticated peer key.
    pub fn trust_of(&self, device_id: &DeviceId) -> TrustState {
        match self.peers.get(device_id).map(|r| r.state) {
            Some(RecordState::Trusted) => TrustState::Trusted,
            Some(RecordState::Blocked) => TrustState::Blocked,
            None => TrustState::Unknown,
        }
    }

    /// Pins `spki_der` as trusted after a successful pairing.
    pub fn trust(
        &mut self,
        spki_der: &[u8],
        display_name: &str,
    ) -> Result<DeviceId, IdentityError> {
        let device_id = DeviceId::from_spki(spki_der);
        let t = now();
        let first_paired = self.peers.get(&device_id).map_or(t, |r| r.first_paired);
        self.peers.insert(
            device_id.clone(),
            PeerRecord {
                device_id: device_id.clone(),
                public_key_hex: hex(spki_der),
                display_name: display_name.to_owned(),
                state: RecordState::Trusted,
                first_paired,
                last_seen: t,
            },
        );
        self.save()?;
        Ok(device_id)
    }

    /// Marks a known peer as blocked. Returns `false` if unknown.
    pub fn block(&mut self, device_id: &DeviceId) -> Result<bool, IdentityError> {
        let Some(record) = self.peers.get_mut(device_id) else {
            return Ok(false);
        };
        record.state = RecordState::Blocked;
        self.save()?;
        Ok(true)
    }

    /// Removes all local trust for a peer. Returns `false` if unknown.
    pub fn forget(&mut self, device_id: &DeviceId) -> Result<bool, IdentityError> {
        let removed = self.peers.remove(device_id).is_some();
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    /// Records an authenticated contact with a known peer.
    pub fn touch(&mut self, device_id: &DeviceId) -> Result<(), IdentityError> {
        if let Some(record) = self.peers.get_mut(device_id) {
            record.last_seen = now();
            self.save()?;
        }
        Ok(())
    }

    /// All records, ordered by device ID.
    pub fn list(&self) -> impl Iterator<Item = &PeerRecord> {
        self.peers.values()
    }

    /// Finds a record by unique device-ID prefix (for CLI convenience).
    pub fn find_by_prefix(&self, prefix: &str) -> Option<&PeerRecord> {
        let mut matches = self
            .peers
            .values()
            .filter(|r| r.device_id.as_str().starts_with(prefix));
        match (matches.next(), matches.next()) {
            (Some(r), None) if !prefix.is_empty() => Some(r),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DeviceIdentity;

    #[test]
    fn persists_and_detects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trust.json");
        let peer = DeviceIdentity::generate().unwrap();
        let other = DeviceIdentity::generate().unwrap();
        {
            let mut store = TrustStore::open(&path).unwrap();
            assert_eq!(store.trust_of(peer.device_id()), TrustState::Unknown);
            store.trust(peer.spki_der(), "Peer").unwrap();
        }
        let mut store = TrustStore::open(&path).unwrap();
        assert_eq!(store.trust_of(peer.device_id()), TrustState::Trusted);
        // A different key is a different device: never trusted by association.
        assert_eq!(store.trust_of(other.device_id()), TrustState::Unknown);
        assert!(store.block(peer.device_id()).unwrap());
        assert_eq!(
            TrustStore::open(&path).unwrap().trust_of(peer.device_id()),
            TrustState::Blocked
        );
        assert!(store.forget(peer.device_id()).unwrap());
        assert_eq!(
            TrustStore::open(&path).unwrap().trust_of(peer.device_id()),
            TrustState::Unknown
        );

        // Swap a pinned key in the file: the store must refuse to load it.
        store.trust(peer.spki_der(), "Peer").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let tampered = text.replace(&hex(peer.spki_der()), &hex(other.spki_der()));
        std::fs::write(&path, tampered).unwrap();
        assert!(TrustStore::open(&path).is_err());
    }
}
