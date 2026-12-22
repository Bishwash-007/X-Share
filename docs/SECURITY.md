# Security Design

**Status:** Draft threat model

## 1. Security objectives

- Protect file contents and control messages in transit.
- Authenticate paired devices and prevent trivial impersonation.
- Require receiver consent for unknown peers.
- Prevent malicious filenames and directory traversal.
- Avoid exposing local files or accepting arbitrary writes.
- Minimize stored sensitive metadata.

## 2. Threat model

Consider:
- Malicious or compromised device on the same Wi-Fi
- Spoofed discovery announcements
- Man-in-the-middle during initial connection or pairing
- Malformed protocol messages
- Oversized manifests and resource exhaustion
- Path traversal and filename collisions
- Interrupted writes or disk-full conditions
- Replay of old requests
- Untrusted sender metadata
- Public or shared networks

## 3. Proposed controls

- TLS 1.3 for transport encryption.
- Bind authenticated device identity to the TLS connection.
- QR/code pairing must authenticate the intended peer, not merely encode an IP address.
- Explicit acceptance for unknown devices.
- Rate-limit connection attempts and incoming requests.
- Validate every message and enforce limits.
- Reject unsafe paths and filenames.
- Write to temporary files and atomically finalize where supported.
- Verify file integrity before marking transfer complete.
- Store private keys in OS-provided secure storage where available.
- Keep diagnostics opt-in and redact paths or personal device names.

## 4. Trust states

Proposed device states:
- `UNKNOWN`: discovered but not paired
- `PAIRING`: identity verification in progress
- `TRUSTED`: identity verified and stored
- `BLOCKED`: user explicitly blocked device

Trust must be tied to cryptographic identity, not IP address, hostname, or discovery metadata.

## 5. Secure file handling

- Normalize relative paths.
- Reject absolute paths and traversal.
- Avoid following symlinks during directory extraction unless explicitly designed and secured.
- Enforce file count, path length, and total-size limits.
- Prevent overwrite by default; offer safe conflict choices.
- Ensure temporary files are not mistaken for completed downloads.
- Handle disk-full and permission errors without claiming success.

## 6. Mobile considerations

- Request local network permissions only when needed and explain why.
- Use platform-managed file access and sharing APIs.
- Respect OS background restrictions.
- Do not promise unattended receive when the app cannot reliably listen in the background.
- Protect identity keys using Keychain / Android Keystore integration as appropriate.

## 7. Security review checklist

- [ ] Threat model reviewed
- [ ] TLS configuration reviewed
- [ ] Peer identity and pairing design reviewed
- [ ] Protocol limits documented
- [ ] Path traversal tests added
- [ ] Malformed message tests added
- [ ] Replay and request-expiry behavior specified
- [ ] Partial file cleanup / recovery specified
- [ ] Secrets and private keys never logged
- [ ] Security-sensitive errors do not leak unnecessary data
