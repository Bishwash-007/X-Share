# Device Identity and Pairing

**Status:** Proposed design; cryptographic review required before production.

## 1. Goals

- Give each installation a stable cryptographic identity.
- Authenticate a peer independently of IP address, hostname, or discovery metadata.
- Make first-time pairing understandable and resistant to accidental impersonation.
- Support trusted-device recognition and explicit removal.
- Keep private key material out of logs and application UI.

## 2. Identity

Each installation creates a key pair using a modern, vetted cryptographic library and stores the private key through a platform secure-storage provider.

Identity record:

- `device_id`: stable opaque identifier derived from or bound to the public key
- `public_key`: encoded public key
- `display_name`: user-editable, non-authenticating label
- `platform`: informational platform label
- `created_at`: local timestamp
- `key_version`: identity format version

Never use display name or IP address as identity proof.

## 3. Pairing model

First-time pairing must authenticate the peer's public key and establish a trusted-device record. Discovery only locates a candidate.

Proposed user flow:

1. User selects an unknown device.
2. Both peers establish an encrypted provisional connection.
3. Peers exchange identity public keys and protocol capabilities.
4. A pairing challenge is generated from both identities and session context.
5. Both sides display a short verification code or QR confirmation derived from the challenge.
6. Users compare/confirm through a clearly defined out-of-band step.
7. Both sides persist the peer identity as trusted.
8. Future connections verify the stored identity and reject unexpected key changes unless the user explicitly re-pairs.

Do not treat a QR code containing only an IP address or device ID as secure pairing. The QR payload must bind to the intended cryptographic identity and session/challenge.

## 4. Trust states

- `UNKNOWN`: discovered, not authenticated/trusted
- `PAIRING`: pairing handshake underway
- `TRUSTED`: public key pinned and verified
- `BLOCKED`: user has blocked the peer

Trust transitions must be explicit and auditable in local state.

## 5. Connection authentication

- Use TLS 1.3 with a documented peer identity binding strategy.
- Verify the presented identity against the pairing record.
- For unknown peers, use a provisional authenticated pairing flow with user verification; do not silently accept arbitrary certificates.
- Reject identity changes for trusted devices and show a recovery/re-pair flow.
- Prevent replay by binding messages to fresh session nonces and the negotiated connection.

## 6. Trusted device storage

Persist:

- device ID
- public key / identity fingerprint
- display name
- first paired and last seen timestamps
- trust state

Do not persist:

- private key in plaintext
- transfer file contents
- unnecessary full file paths
- pairing secrets in logs

## 7. Recovery and revocation

- User can forget a device at any time.
- Forgetting removes local trust and cached identity metadata.
- A changed key requires explicit user confirmation and a fresh pairing.
- If identity key is lost, treat the installation as a new device and re-pair.

## 8. Open security decisions

Decisions taken for the T-004 spike are recorded in
[ADR-006](ADR/ADR-006-identity-pairing-and-trust.md) and `PROTOCOL.md` §10.8.

- Exact key algorithm and library: _ECDSA P-256; rustls (`ring` provider), rcgen, webpki (ADR-006).
  The `ring` provider lacks post-quantum key exchange, which remains open._
- Exact TLS certificate and public-key pinning mechanism: _self-signed certificate carrying the
  device key; device ID = SHA-256 of SPKI; pin by device ID (ADR-006)_
- Exact QR and verification-code encoding: _6-digit code from the TLS exporter decided. The QR
  "add code" (PROTOCOL.md §10.9) carries address and device ID only. It finds a device and pins
  the expected key for that connection, but it never pairs: trust still needs the 6-digit code._
- Whether pairing is bilateral or receiver-approved with authenticated confirmation: _bilateral_
- Secure storage implementation and fallback behavior on each OS: _desktop/dev uses the OS keychain
  via `keyring`; mobile (T-010/T-011) and headless-Linux fallbacks open_
- Key rotation and identity migration: _open_
- Independent review of the final pairing protocol: _open (required before production)_
