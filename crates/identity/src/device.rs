//! Device keys, certificates, and key-derived device IDs.

use std::fmt;

use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256};
use rustls_pki_types::CertificateDer;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::IdentityError;

/// DER prefix of an ECDSA P-256 SPKI with an uncompressed point:
/// `SEQUENCE { SEQUENCE { id-ecPublicKey, prime256v1 }, BIT STRING 0x00 0x04 … }`.
const P256_SPKI_PREFIX: [u8; 27] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
];
const P256_SPKI_LEN: usize = 91;

/// Name placed in the self-signed certificate. Peers ignore it: trust comes
/// only from pinning the key (ADR-006).
const CERT_NAME: &str = "xshare.invalid";

/// Stable device identifier: lowercase hex SHA-256 of the SPKI DER (64 chars).
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct DeviceId(String);

impl DeviceId {
    /// Derives the ID of a public key.
    pub fn from_spki(spki_der: &[u8]) -> Self {
        let digest = Sha256::digest(spki_der);
        let mut s = String::with_capacity(64);
        for b in digest {
            s.push(char::from(b"0123456789abcdef"[usize::from(b >> 4)]));
            s.push(char::from(b"0123456789abcdef"[usize::from(b & 0x0f)]));
        }
        Self(s)
    }

    /// Parses a 64-character lowercase hex ID.
    pub fn parse(s: &str) -> Option<Self> {
        (s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .then(|| Self(s.to_owned()))
    }

    /// The ID as sent in `HELLO.deviceId`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Short human-readable fingerprint: first 16 hex digits in groups of 4.
    pub fn short_fingerprint(&self) -> String {
        self.0.as_bytes()[..16]
            .chunks(4)
            .map(|c| String::from_utf8_lossy(c))
            .collect::<Vec<_>>()
            .join("-")
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for DeviceId {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Self::parse(&s).ok_or_else(|| "device id must be 64 lowercase hex characters".into())
    }
}

impl From<DeviceId> for String {
    fn from(id: DeviceId) -> String {
        id.0
    }
}

/// Extracts and checks the SPKI of a DER certificate. Only ECDSA P-256 keys
/// are accepted. Signatures, validity dates and names are deliberately not
/// checked here: TLS proves key possession, and the key is pinned (ADR-006).
pub fn spki_from_cert(cert_der: &[u8]) -> Result<Vec<u8>, IdentityError> {
    let der = CertificateDer::from(cert_der);
    let cert = webpki::EndEntityCert::try_from(&der)
        .map_err(|e| IdentityError::Certificate(format!("{e:?}")))?;
    let spki = cert.subject_public_key_info();
    let bytes = spki.as_ref();
    if bytes.len() != P256_SPKI_LEN || !bytes.starts_with(&P256_SPKI_PREFIX) {
        return Err(IdentityError::Certificate("key is not ECDSA P-256".into()));
    }
    Ok(bytes.to_vec())
}

/// This installation's identity. The private key is zeroized on drop and
/// never formatted by `Debug`.
pub struct DeviceIdentity {
    key_pkcs8: Zeroizing<Vec<u8>>,
    cert_der: Vec<u8>,
    spki_der: Vec<u8>,
    device_id: DeviceId,
}

impl fmt::Debug for DeviceIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceIdentity")
            .field("device_id", &self.device_id)
            .finish_non_exhaustive()
    }
}

impl DeviceIdentity {
    /// Generates a new ECDSA P-256 identity.
    pub fn generate() -> Result<Self, IdentityError> {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
            .map_err(|e| IdentityError::Key(e.to_string()))?;
        Self::from_key_pair(&key)
    }

    /// Loads an identity from its PKCS#8 DER private key.
    pub fn from_pkcs8(pkcs8_der: &[u8]) -> Result<Self, IdentityError> {
        let key = KeyPair::try_from(pkcs8_der).map_err(|e| IdentityError::Key(e.to_string()))?;
        if key.algorithm() != &PKCS_ECDSA_P256_SHA256 {
            return Err(IdentityError::Key("stored key is not ECDSA P-256".into()));
        }
        Self::from_key_pair(&key)
    }

    fn from_key_pair(key: &KeyPair) -> Result<Self, IdentityError> {
        let params = CertificateParams::new(vec![CERT_NAME.to_owned()])
            .map_err(|e| IdentityError::Key(e.to_string()))?;
        let cert = params
            .self_signed(key)
            .map_err(|e| IdentityError::Key(e.to_string()))?;
        let cert_der = cert.der().to_vec();
        let spki_der = spki_from_cert(&cert_der)?;
        Ok(Self {
            key_pkcs8: Zeroizing::new(key.serialize_der()),
            device_id: DeviceId::from_spki(&spki_der),
            cert_der,
            spki_der,
        })
    }

    /// The device ID derived from the public key.
    pub fn device_id(&self) -> &DeviceId {
        &self.device_id
    }

    /// DER certificate presented in TLS.
    pub fn cert_der(&self) -> &[u8] {
        &self.cert_der
    }

    /// DER SubjectPublicKeyInfo.
    pub fn spki_der(&self) -> &[u8] {
        &self.spki_der
    }

    /// PKCS#8 DER private key. Handle with care: pass only to a [`crate::SecretStore`]
    /// or the TLS stack, never log it.
    pub fn private_key_pkcs8(&self) -> &[u8] {
        &self.key_pkcs8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_round_trips_and_id_is_key_derived() {
        let a = DeviceIdentity::generate().unwrap();
        let again = DeviceIdentity::from_pkcs8(a.private_key_pkcs8()).unwrap();
        assert_eq!(a.device_id(), again.device_id());
        assert_eq!(a.device_id(), &DeviceId::from_spki(a.spki_der()));
        assert_eq!(spki_from_cert(again.cert_der()).unwrap(), a.spki_der());
        let b = DeviceIdentity::generate().unwrap();
        assert_ne!(a.device_id(), b.device_id());
        assert_eq!(a.device_id().as_str().len(), 64);
        assert!(!format!("{a:?}").contains("key_pkcs8"));
    }

    #[test]
    fn rejects_non_p256_and_garbage() {
        assert!(spki_from_cert(b"not a cert").is_err());
        let ed = KeyPair::generate_for(&rcgen::PKCS_ED25519).unwrap();
        let cert = CertificateParams::new(vec![CERT_NAME.into()])
            .unwrap()
            .self_signed(&ed)
            .unwrap();
        assert!(spki_from_cert(cert.der()).is_err());
        assert!(DeviceIdentity::from_pkcs8(&ed.serialize_der()).is_err());
    }

    #[test]
    fn device_id_parsing() {
        assert!(DeviceId::parse(&"a".repeat(64)).is_some());
        assert!(DeviceId::parse(&"A".repeat(64)).is_none());
        assert!(DeviceId::parse("abc").is_none());
    }
}
