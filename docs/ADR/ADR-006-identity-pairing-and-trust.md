# ADR-006: Device identity, pairing, and trust model

- Status: Accepted for the T-004 spike. **Independent cryptographic review is required before
  production** (`docs/IDENTITY_AND_PAIRING.md`, `docs/SECURITY.md`).
- Date: 2026-12-21

## Context
`docs/IDENTITY_AND_PAIRING.md` §8 left the key algorithm, TLS identity binding, verification-code
encoding, pairing shape, and secure-storage approach open. T-004 must prove that a trusted peer
authenticates, and that an unknown or changed identity is never silently trusted.

## Decision
- **Identity key:** one ECDSA P-256 key pair per installation (per CLI profile). P-256 is the only
  curve supported by every platform's hardware key store (Secure Enclave, Android Keystore/StrongBox,
  TPM/CNG), which keeps hardware-backed keys possible later.
- **Device ID:** lowercase hex SHA-256 of the public key's DER SubjectPublicKeyInfo (64 characters).
  Because the ID *is* the key hash, a changed key is by definition a different, unknown device.
- **TLS:** TLS 1.3 only, with mutual authentication. Each side presents a self-signed certificate
  that only carries its device key. CAs, names, and validity dates are ignored. The handshake proves
  key possession, and trust comes from **pinning** the key. Only ECDSA P-256/SHA-256 handshake
  signatures are accepted. Single-certificate chains only. No session resumption, tickets, or 0-RTT.
- **Binding:** the application derives the peer's device ID from the TLS certificate. A `HELLO` whose
  `deviceId` differs is rejected with `AUTHENTICATION_FAILED`. Display names and platforms stay
  unauthenticated labels.
- **Pairing:** bilateral numeric comparison (`docs/PROTOCOL.md` §10.8). Both sides export 32 bytes
  from the TLS session (RFC 8446 §7.5, label `EXPORTER-xshare-pairing-v1`) and show the same
  6-digit code (first 8 bytes, big-endian, mod 10^6). Each user confirms, and **both** confirmations
  are required before either side pins the key. A man-in-the-middle holds two separate TLS sessions
  with different exporter secrets, so its codes match only by chance (10^-6 per attempt).
- **Trust states:** Unknown (authenticated key, no record), Trusted (pinned after pairing), Blocked.
  Unknown peers are always labelled unverified and always need explicit consent. Receivers can
  refuse them entirely (`PAIRING_REQUIRED`). Blocked peers are disconnected without explanation.
  Forgetting removes the record.
- **Storage:** private keys go through a `SecretStore` interface. Desktop and dev tools use the OS
  keychain (macOS Keychain, Windows Credential Manager, Linux Secret Service, via `keyring`). Mobile
  adapters come in T-010/T-011. Keys are zeroized in memory and never logged. The trust store holds
  only public data (IDs, public keys, names, timestamps) in a JSON file that is written atomically
  and rejected if a pinned key does not hash to its ID.
- **Crypto backend:** rustls with the `ring` provider.

## Alternatives
- *Ed25519 identity keys:* simpler and faster, but no Secure Enclave and only partial Android
  Keystore support. Rejected for hardware-key portability.
- *`aws-lc-rs` backend:* rustls's default, with FIPS options and hybrid post-quantum key exchange.
  Its mobile cross-builds need CMake/NDK configuration, which complicates T-010.
- *Raw public keys (RFC 7250) instead of self-signed certificates:* cleaner, but less widely
  supported by TLS stacks we may need on mobile. Re-evaluate later.
- *Manual fingerprint entry only:* simpler, but defers the real UX and is easy to skip.
- *Receiver-approved (one-sided) pairing:* weaker. One user's mistake would pin a MITM key on both sides.

## Consequences
- **Post-quantum gap (open):** rustls ≥ 0.23.48 deprecates the `ring` provider because it lacks
  hybrid post-quantum key exchange (X25519MLKEM768). Traffic recorded today could be decrypted by a
  future quantum computer. The provider is chosen in one function
  (`crates/transport/src/tls.rs::provider`). Switching to `aws-lc-rs` is a small change, and this
  should be revisited in T-010 once the mobile cross-build path is known.
- Reinstalling the app creates a new identity. Peers must re-pair. The CLI warns when an unknown key
  reuses a paired device's name.
- A blocked peer cannot tell it was blocked (it sees the connection close).
- 6 digits give about 20 bits. That is adequate for interactive comparison with one attempt per
  session, but not for unattended use. QR pairing (Phase 6) must bind the same exporter secret.
- On Linux, the keychain needs a running Secret Service (GNOME Keyring/KWallet). Headless fallbacks
  are not decided.
- Key rotation and identity migration remain undecided.

## Validation
- `crates/transport` tests:
  - Mutual authentication.
  - Matching exporter secrets per session, fresh secrets per connection.
  - A simulated MITM yields different secrets.
  - Anonymous clients are rejected.
  - Non-P-256 keys never connect.
  - Payload bytes never appear in plaintext on the wire.
- `crates/transfer/tests/identity.rs`:
  - Pairing, then a trusted reconnect and transfer.
  - A declined pairing pins nothing.
  - A changed key is Unknown.
  - A `HELLO` claiming another ID is rejected.
  - `PAIRING_REQUIRED`.
- `crates/identity` tests: key round-trip, P-256 enforcement, trust persistence, and trust-store
  tamper detection.
- Manual: CLI peers across processes with real keychain storage on macOS.
