//! # xshare-identity
//!
//! Device identity, pairing, and trust (see `docs/IDENTITY_AND_PAIRING.md`,
//! `docs/SECURITY.md`, ADR-006).
//!
//! ## Provides (T-004)
//! - [`DeviceIdentity`]: the installation's ECDSA P-256 key pair and a
//!   self-signed certificate used only to carry the key in TLS 1.3.
//! - [`DeviceId`]: lowercase hex SHA-256 of the public key's SPKI DER. Because the
//!   ID *is* the key hash, a changed key is a different, untrusted device.
//! - [`SecretStore`]: where the private key lives ([`MemorySecretStore`] for
//!   tests; `OsKeyringStore` behind the `os-keyring` feature).
//! - [`TrustStore`]: pinned peer keys with explicit `Trusted` / `Blocked` states.
//! - [`pairing`]: 6-digit numeric-comparison code derivation.
//!
//! ## Boundaries
//! - Private keys never touch plaintext storage or logs. In memory they are
//!   held in zeroizing buffers.
//! - Trust is bound to the cryptographic key only, never to IP addresses,
//!   hostnames, display names, or discovery metadata.

mod device;
pub mod pairing;
mod secret;
mod trust;

pub use device::{DeviceId, DeviceIdentity, spki_from_cert};
#[cfg(feature = "os-keyring")]
pub use secret::OsKeyringStore;
pub use secret::{MemorySecretStore, SecretStore, load_or_create_identity};
pub use trust::{PeerRecord, RecordState, TrustState, TrustStore};

/// Identity, key-storage, or trust-store failure.
#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    /// Key generation, parsing, or certificate creation failed.
    #[error("key error: {0}")]
    Key(String),
    /// The certificate is malformed or does not hold an ECDSA P-256 key.
    #[error("unsupported or malformed certificate: {0}")]
    Certificate(String),
    /// The secret store failed.
    #[error("secret store error: {0}")]
    SecretStore(String),
    /// The trust store could not be read or written.
    #[error("trust store error: {0}")]
    TrustStore(String),
}
