# Transfer Protocol

**Status:** Draft — not yet a stable public contract  
**Protocol version:** Initial proposal `1`

> Sections 1–9 are the original design proposal. **Sections 10–12 are the normative v1
> control-protocol specification** added in T-002 (Protocol primitives), extended in T-003
> (transfer flow) and T-004 (TLS, identity binding, pairing, §10.8), and implemented by
> `crates/protocol`. Where they are more specific, §10–§12 take precedence. Numeric limits are
> **Proposed** until prototypes are measured.

## 1. Design goals

- LAN-first direct device-to-device transfer
- Authenticated encrypted connections
- Explicit receiver consent
- Streaming large files
- Version and capability negotiation
- Clear cancellation and failure semantics
- Safe folder transfer with relative paths only

## 2. Layers

1. Discovery: mDNS/DNS-SD service announcement and browsing
2. Connection: direct endpoint connection
3. Security: TLS 1.3 plus application-level device identity/pairing
4. Control: structured messages for negotiation and transfer lifecycle
5. Data: binary streaming frames or a separately negotiated stream
6. Integrity: per-file and/or chunk integrity verification

## 3. Discovery metadata

Proposed service metadata:

- service type: to be selected and registered for the project
- protocol major/minor version
- device identifier
- display name
- platform identifier
- connection port
- supported capabilities

Discovery metadata is public to the local network and must not contain secrets.

### 3.1 DNS-SD record (normative, T-005, ADR-005)

| Field         | Value                                                                                                                                  |
| ------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| Service type  | `_xshare._tcp` (local domain; IANA registration pending)                                                                               |
| Instance name | `xshare-` + first 16 hex characters of the device ID                                                                                   |
| SRV port      | TCP port of the TLS listener                                                                                                           |
| TXT `txtvers` | `1` (required). Other values: the record is ignored.                                                                                   |
| TXT `id`      | Device ID, 64 lowercase hex (§10.8) (required)                                                                                         |
| TXT `name`    | Display name, UTF-8, ≤ 249 bytes, same character rules as `HELLO.displayName` (required). Announcers truncate on a character boundary. |
| TXT `pf`      | Platform wire name (optional; unknown → `unknown`)                                                                                     |
| TXT `pv`      | Supported protocol majors, comma-separated, ≤ 16 (required)                                                                            |

Receivers of a record:

- Treat keys case-insensitively. The first occurrence wins, and unknown keys are ignored.
- Ignore the record if a required key is missing or malformed, or if the instance name does not
  match `id`.
- List a record without a common major as _incompatible_ rather than hiding it.
- Ignore their own `id`.
- Keep at most 16 addresses, ordered IPv4 private/global, IPv4 link-local, IPv6 global, loopback.
  Skip unspecified, multicast, and IPv6 link-local addresses.

Rules:

- Everything in a record is untrusted. After connecting, the device ID derived from the TLS
  certificate (§10.8) must equal the announced `id`. Otherwise the client closes the connection and
  reports a spoofed or stale announcement.
- A device announces only while ready to accept connections, and withdraws the announcement (mDNS
  goodbye) when it stops.
- The protocol minor version and capabilities proposed above are **not** announced: they are
  negotiated after connecting.
- **Manual fallback:** a receiver shows its `ip:port` endpoints and fingerprint. A sender may
  connect to an endpoint directly. TLS authentication and trust rules are unchanged.

## 4. Control message envelope

Proposed JSON envelope:

```json
{
  "version": 1,
  "messageId": "uuid",
  "type": "TRANSFER_REQUEST",
  "sessionId": "uuid",
  "payload": {}
}
```

JSON is for control messages only. File contents should be streamed as binary, not base64-encoded into JSON.

## 5. Initial message types

- `HELLO`
- `CAPABILITIES`
- `PAIRING_REQUIRED`
- `PAIRING_CHALLENGE`
- `PAIRING_RESULT`
- `TRANSFER_REQUEST`
- `TRANSFER_ACCEPT`
- `TRANSFER_REJECT`
- `TRANSFER_START`
- `FILE_BEGIN`
- `FILE_DATA`
- `FILE_END`
- `TRANSFER_CANCEL`
- `TRANSFER_ERROR`
- `TRANSFER_COMPLETE`

Exact fields, state transitions, maximum message sizes, and error codes must be defined before implementation.

## 6. Transfer manifest

Proposed file entry:

```json
{
  "fileId": "uuid",
  "relativePath": "folder/photo.jpg",
  "size": 123456,
  "mediaType": "image/jpeg",
  "sha256": "hex digest when available"
}
```

Rules:

- Paths are relative and normalized.
- Reject absolute paths, traversal segments, device-reserved names, and invalid path encodings.
- Manifest size and file count must be bounded.
- Do not trust sender-provided media types or filenames.
- Receiver must confirm available space where possible. The reference receiver checks free space
  on the destination after accepting and before any data, and fails with `INSUFFICIENT_SPACE` if
  less than `totalSize` plus 32 MiB of headroom is free (Proposed value). A disk that fills up
  later is still caught when a write fails.

## 7. Transfer semantics

- Receiver approval happens before file data is accepted.
- Progress is based on bytes written/verified, and its meaning must be consistent across platforms.
- Cancellation must stop further writes and leave either safely removable temporary data or a clearly marked resumable state.
- Final completion is reported only after verification and finalization.
- Retries must not silently overwrite completed files.

## 8. Versioning

- Major version changes may break compatibility.
- Minor versions add optional capabilities.
- Peers negotiate the highest mutually supported compatible version.
- Unknown mandatory features cause a clear incompatibility response.
- Maintain protocol fixtures and cross-version tests.

## 9. Decisions still required

- TCP framing and connection lifecycle: _decided in §10.1 and §10.7 (ADR-007, T-003)_
- TLS certificate / public-key identity binding: _decided in §10.8 (ADR-006, T-004)_
- Pairing and trust establishment: _numeric comparison decided in §10.8 (ADR-006); QR pairing open_
- Chunk framing and flow control: _data frames of 1 B–256 KiB; flow control is TCP backpressure (§10.7)_
- Resume tokens and chunk verification
- Concurrent transfer limits
- Timeout and error-code registry: _error-code registry decided in §12; timeouts Proposed in §11.1_
- Service name and discovery TXT record format: _decided in §3.1 (ADR-005, T-005)_

---

## 10. Version 1 control protocol (normative, T-002)

Implemented by `crates/protocol` (`xshare-protocol`). Conformance fixtures live in
`crates/protocol/fixtures/{valid,invalid}`. Invalid fixtures are named
`<ERROR_CODE>--<case>.json`, and decoding one must fail with that code.

### 10.1 Framing (ADR-007)

Every message on a connection is carried in a frame:

```text
+------------------+----------+-------------------------+
| length: u32 BE   | kind: u8 | payload: `length` bytes |
+------------------+----------+-------------------------+
```

- `length` counts payload bytes only. It must be ≥ 1.
- Kind `0x01`: one UTF-8 JSON control message (§10.2), at most 1 MiB (`MAX_FRAME_PAYLOAD_BYTES`).
- Kind `0x02`: a data frame. Its payload is raw bytes of the file opened by the most recent
  `FILE_BEGIN`, at most 256 KiB (`MAX_DATA_FRAME_PAYLOAD_BYTES`). Data frames carry no header
  fields of their own: they are valid only between `FILE_BEGIN` and `FILE_END` (§10.7).
- Any other kind is rejected with `MALFORMED_MESSAGE`.
- The header is validated before the payload is buffered. Any frame error is fatal for the
  connection, because the stream cannot be resynchronized.

### 10.2 Envelope

```json
{
  "version": 1,
  "messageId": "6f1c3c1e-8a4b-4c2d-9e7f-000000000001",
  "type": "TRANSFER_START",
  "sessionId": "0b7e2f4a-1c3d-4e5f-8a9b-0c1d2e3f4a5b",
  "payload": { "transferId": "3d5e7f9a-2b4c-4d6e-8f0a-1b2c3d4e5f60" }
}
```

| Field       | Rule                                                                                            |
| ----------- | ----------------------------------------------------------------------------------------------- |
| `version`   | Protocol **major** version. Must be `1`. Otherwise reject with `UNSUPPORTED_VERSION`.           |
| `messageId` | Unique per message.                                                                             |
| `type`      | A registered type (§10.5), matched case-sensitively.                                            |
| `sessionId` | Chosen by the connecting peer in its first `HELLO`. Echoed in every message on that connection. |
| `payload`   | A JSON object whose shape depends on `type`. Messages with no fields use `{}`.                  |

**Identifiers** (`messageId`, `sessionId`, `transferId`, `fileId`) are UUIDs in canonical
lowercase hyphenated form. The nil UUID and other textual forms (uppercase, braced, URN, simple)
are rejected. The core generates them from a cryptographically secure random source.

### 10.3 Decoding rules and unknown input

Applied in order. The first failure wins.

1. Message larger than 1 MiB → `MESSAGE_TOO_LARGE`.
2. JSON object/array nesting deeper than 64 → `LIMIT_EXCEEDED`. This is checked before parsing.
3. Invalid JSON, a missing or mistyped field, or a **duplicate known key** → `MALFORMED_MESSAGE`.
4. `version` ≠ 1 → `UNSUPPORTED_VERSION`.
5. Unknown `type` → `UNKNOWN_MESSAGE_TYPE`. A reserved type (§10.5) → `NOT_YET_SUPPORTED`.
6. Any type other than `TRANSFER_REQUEST` larger than 64 KiB → `MESSAGE_TOO_LARGE`.
7. Payload field and semantic validation (§10.5–§10.6) → the code given there.

Forward compatibility rule (**strict types, lenient fields**):

- **Unknown fields** in the envelope or a payload are **ignored**. A minor version may add
  optional fields.
- **Unknown message types** are **rejected**. New types need capability negotiation or a new major.
- **Unknown enum values** are mapped to a fallback: `platform` → `unknown`, `reason` → `UNSPECIFIED`,
  and error `code` → _unrecognized_ (treated as non-retryable, never re-sent).
- **Mandatory features** are declared in `CAPABILITIES.required`. A peer that lacks any of them
  replies `TRANSFER_ERROR` with `UNSUPPORTED_FEATURE` and closes the connection.

A sender validates its own messages with the same rules and never emits a message the peer would
be required to reject. All decoded content is untrusted peer input: validation proves shape and
safety, not identity or authorization. Error descriptions never echo untrusted input.

### 10.4 Version negotiation

1. Each peer sends `HELLO` first, listing `supportedVersions` (`{major, minor}` pairs). The list
   must include major 1 (the envelope major).
2. The selected version is the **highest major** both peers list. Its minor is the **lower** of
   the two peers' highest minors for that major.
3. The connecting peer sends `CAPABILITIES` with the selected `protocol` version and its features.
   The accepting peer replies with its own `CAPABILITIES`.
4. With no common major, reply `TRANSFER_ERROR { code: UNSUPPORTED_VERSION }` (encoded at
   major 1) and close. If the peer's first message could not be decoded at all (for example its
   envelope `version` is 2), its session ID is unknown; the reply then uses a fresh session ID
   and carries no `transferId`.

The connection-level ordering of these messages is finalized with the TLS and identity
handshake in T-004.

### 10.5 Message registry and payloads

| Type                | Status                                                                                                                | Payload                                                                                   |
| ------------------- | --------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| `HELLO`             | Specified                                                                                                             | `deviceId`, `displayName`, `platform`, `appVersion`, `supportedVersions`                  |
| `CAPABILITIES`      | Specified                                                                                                             | `protocol`, `features`, `required`                                                        |
| `PAIRING_REQUIRED`  | Specified (T-004)                                                                                                     | `transferId`. Receiver's reply to `TRANSFER_REQUEST` when it only accepts paired devices. |
| `PAIRING_CHALLENGE` | Specified (T-004)                                                                                                     | `method` (`NUMERIC_COMPARISON_V1`; unknown values decode as unrecognized and are refused) |
| `PAIRING_RESULT`    | Specified (T-004)                                                                                                     | `accepted` (boolean)                                                                      |
| `TRANSFER_REQUEST`  | Specified                                                                                                             | `transferId`, `totalSize`, `entries[]` (manifest, §10.6)                                  |
| `TRANSFER_ACCEPT`   | Specified                                                                                                             | `transferId`                                                                              |
| `TRANSFER_REJECT`   | Specified                                                                                                             | `transferId`, `reason`                                                                    |
| `TRANSFER_START`    | Specified                                                                                                             | `transferId`                                                                              |
| `FILE_BEGIN`        | Specified                                                                                                             | `transferId`, `fileId`                                                                    |
| `FILE_DATA`         | **Realized as data frames** (kind `0x02`, §10.1). A JSON message with this type is rejected with `NOT_YET_SUPPORTED`. | —                                                                                         |
| `FILE_END`          | Specified                                                                                                             | `transferId`, `fileId`, `size`, `sha256`                                                  |
| `TRANSFER_CANCEL`   | Specified                                                                                                             | `transferId`                                                                              |
| `TRANSFER_ERROR`    | Specified                                                                                                             | `transferId?`, `code`, `message?`                                                         |
| `TRANSFER_COMPLETE` | Specified                                                                                                             | `transferId`. Sent by the receiver only after verification and finalization.              |

Field rules. Unless noted, violations are `MALFORMED_MESSAGE`, and exceeded counts or lengths are
`LIMIT_EXCEEDED`.

- **`HELLO`**. All fields are **self-asserted**. Over TLS, `deviceId` is checked against the peer's
  key (§10.8). The other fields are never identity proof (`docs/IDENTITY_AND_PAIRING.md`).
  - `deviceId`: 1–128 bytes of `[A-Za-z0-9_-]`. Since T-004 it is the 64-character lowercase hex
    SHA-256 of the identity key's SubjectPublicKeyInfo (§10.8).
  - `displayName`: 1–255 characters, not blank, with no control or bidirectional-override characters.
  - `platform`: `macos` | `windows` | `linux` | `android` | `ios` | `unknown`.
  - `appVersion`: 1–64 bytes of printable ASCII.
  - `supportedVersions`: 1–16 entries with no duplicates, including major 1.
- **`CAPABILITIES`**.
  - `protocol.major` must be 1.
  - `features` and `required` each hold at most 64 unique names matching `[a-z0-9][a-z0-9._-]*`
    (1–64 bytes).
  - `required` ⊆ `features`.
  - No feature names are registered yet. They are added to this document as they are specified.
- **`TRANSFER_REJECT.reason`**: `DECLINED` | `BUSY` | `INSUFFICIENT_SPACE` | `POLICY` | `UNSPECIFIED`.
- **`FILE_END`**. `size` ≤ 2^53 − 1. `sha256` is the digest of the bytes the sender streamed, as
  64 lowercase hex characters.
- **`TRANSFER_ERROR`**.
  - `transferId` is omitted for connection-level errors.
  - `code` comes from §12.
  - `message` is an optional diagnostic of at most 512 characters with no control characters. It is
    untrusted: log it, but never display it verbatim as UI copy. It never contains secrets or full
    local paths.
  - Retryability is defined by the code, not by a field.

### 10.6 Manifest (`TRANSFER_REQUEST`)

```json
{
  "transferId": "3d5e7f9a-2b4c-4d6e-8f0a-1b2c3d4e5f60",
  "totalSize": 1536,
  "entries": [
    {
      "fileId": "a1000000-0000-4000-8000-000000000001",
      "relativePath": "Photos/2026/beach.jpg",
      "size": 1024,
      "mediaType": "image/jpeg",
      "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    }
  ]
}
```

- 1–10,000 entries. Each entry is one regular file. Directories are implied by paths, and empty
  directories are not transferred in v1.
- `size` and `totalSize` ≤ 2^53 − 1, so every JSON implementation reads them exactly.
  `totalSize` must equal the sum of `size` → otherwise `INVALID_MANIFEST`.
- `mediaType` is optional, printable ASCII, ≤ 255 bytes, and an untrusted hint.
  `sha256` is optional (when known before sending).
- Duplicate `fileId`s → `INVALID_MANIFEST`.
- Two paths that are equal after lowercasing (they collide on case-insensitive filesystems)
  → `INVALID_MANIFEST`.
- A path that is also a directory prefix of another path (`docs` and `docs/readme.md`)
  → `INVALID_MANIFEST`.

**Relative-path rules**. A violation is `PATH_UNSAFE`. Paths must be valid on every target OS:

- `/` is the only separator. Backslashes are rejected.
- The path is not empty, does not start with `/`, and has no empty, `.` or `..` segments.
- At most 4,096 bytes in total, 255 bytes per segment, and 64 segments.
- No control characters (U+0000–U+001F, U+007F–U+009F) and no bidirectional formatting characters
  (U+200E, U+200F, U+202A–U+202E, U+2066–U+2069), which enable extension spoofing.
- None of the Windows-reserved characters `< > : " | ? *` (this also rules out drive letters).
- No segment ends in `.` or a space.
- No Windows device names, case-insensitively and with or without an extension: `CON`, `PRN`,
  `AUX`, `NUL`, `CONIN$`, `CONOUT$`, `COM0`–`COM9`, `LPT0`–`LPT9`, and `COM`/`LPT` followed by
  `¹`, `²` or `³`.
- The path must be in Unicode Normalization Form C (NFC). Senders normalize, and receivers reject
  anything else.

These are wire-level rules. `xshare-storage` additionally enforces destination containment,
symlink handling, and the no-overwrite policy when writing (`docs/SECURITY.md` §5).

### 10.7 Transfer flow (T-003)

One connection carries one transfer. The connecting peer is the **sender**.

```text
sender                                   receiver
  HELLO                ───────────────►
                       ◄───────────────  HELLO
  CAPABILITIES         ───────────────►
                       ◄───────────────  CAPABILITIES
  TRANSFER_REQUEST     ───────────────►  (validate, ask the user)
                       ◄───────────────  TRANSFER_ACCEPT | TRANSFER_REJECT
  TRANSFER_START       ───────────────►
  for each entry, in manifest order:
    FILE_BEGIN         ───────────────►  (create the temporary file)
    data frames …      ───────────────►  (write, hash, enforce the declared size)
    FILE_END           ───────────────►  (verify size and SHA-256, then sync)
                                         (finalize every file, no overwrite)
                       ◄───────────────  TRANSFER_COMPLETE
```

Rules:

- **Session:** every message carries the `sessionId` of the sender's first `HELLO`. A mismatch
  is `MALFORMED_MESSAGE`.
- **Ordering:** `FILE_BEGIN` must name the next manifest entry. A data frame outside
  `FILE_BEGIN`…`FILE_END`, or any other out-of-order message, is `MALFORMED_MESSAGE`.
- **Integrity:** more data than an entry's declared `size`, a `FILE_END` whose `size` differs, or
  a SHA-256 that differs from the receiver's own digest (or from the manifest's `sha256` when
  present) is `INTEGRITY_MISMATCH`.
- **Source changes:** if a source file's length differs from its manifest `size` while it is
  being read, the sender aborts with `SOURCE_CHANGED`. The sender also records each file's
  modification time when it is selected, and checks size and modification time again when it
  opens the file and after the last byte is read. A difference is `SOURCE_CHANGED`. This catches
  in-place edits that keep the same size, which would otherwise arrive as a mix of old and new
  bytes with a matching digest (T-012). Edits within the file system's timestamp resolution can
  still go unnoticed.
- **Storage:**
  - Each file is written to a temporary `.<fileId>.xshare-partial` in its destination folder.
  - Finalization happens only after **every** file has been verified.
  - A final name is claimed atomically and never overwrites anything. On conflict the receiver
    uses `name (1).ext`, `name (2).ext`, and so on.
  - Parent paths that exist as symlinks or non-directories are `PATH_UNSAFE`.
- **Completion:**
  - The receiver sends `TRANSFER_COMPLETE` only after all files are finalized.
  - The sender reports success only after receiving it.
  - If the connection drops before then, the sender reports failure even though the receiver
    may have completed.
- **Cancellation and errors:**
  - Either side may send `TRANSFER_CANCEL` or `TRANSFER_ERROR` at any time, then closes its side.
  - A receiver that aborts keeps reading and discarding incoming bytes for up to 2 s before
    closing, so the sender reliably reads the reason instead of a connection reset.
  - All temporary files and newly created empty folders are removed.
  - If finalizing file _k_ fails, files already finalized stay in place (they are complete and
    verified) and the rest are removed.
- **Flow control:** TCP backpressure. Memory per transfer is bounded by the frame limits (§11).
  It never depends on file size.
- **Security status:** since T-004 every peer connection runs over TLS 1.3 with mutual key
  authentication (§10.8). Plaintext framing remains only for loopback tests.

### 10.8 TLS, identity binding, and pairing (T-004)

Decided in ADR-006. **Requires independent cryptographic review before production.**

**TLS.**

- TLS 1.3 only, with mutual authentication: the connecting side must present a certificate.
- Each side presents one self-signed X.509 certificate carrying its ECDSA P-256 identity key.
- Certificate chains, names, validity dates, and CAs are ignored: trust comes from pinning the key.
- Handshake signatures: `ecdsa_secp256r1_sha256` only.
- No session resumption, tickets, or 0-RTT: every connection runs a full handshake.
- The SNI value is the placeholder `xshare.invalid`.

**Device ID and binding.**

- `deviceId` = lowercase hex SHA-256 of the certificate's DER SubjectPublicKeyInfo.
- After the handshake each side derives the peer's device ID from the presented certificate. If the
  peer's `HELLO.deviceId` differs, the session fails with `AUTHENTICATION_FAILED` before any further
  message is processed.
- A different key is a different device. Trust decisions use only the derived ID, never names,
  addresses, or discovery data.

**Trust policy** (applied by the application layer):

- Peers whose key is **Blocked** are disconnected without a protocol message.
- **Trusted** (pinned) peers proceed.
- **Unknown** peers are authenticated but unverified:
  - They are labelled as such.
  - They always require explicit user consent.
  - A receiver may refuse them with `PAIRING_REQUIRED`.

**Pairing flow.** One connection carries one pairing session. The connecting peer is the initiator.

```text
initiator                                responder
  HELLO / CAPABILITIES handshake (identity-bound, as in §10.7)
  PAIRING_CHALLENGE {method}  ─────────►
     both derive: secret = TLS-Exporter("EXPORTER-xshare-pairing-v1", no context, 32 bytes)
                  code   = big-endian u64(secret[0..8]) mod 1,000,000, as 6 digits
     both users compare the codes
  PAIRING_RESULT {accepted}   ◄────────► PAIRING_RESULT {accepted}
```

- Each side sends exactly one `PAIRING_RESULT`, as soon as its user decides. A side may receive the
  peer's result before its own user has decided.
- `accepted: false` from either side ends the session. Nothing is pinned.
- A side pins the peer key **only after both results are `accepted: true`**.
- An unsupported `method` fails with `UNSUPPORTED_FEATURE`.
- The user decision times out with `REQUEST_EXPIRED`.
- A man-in-the-middle holds two TLS sessions with different exporter secrets. Its victims' codes
  match only by chance (10^-6 per attempt), and both users must confirm.

**`PAIRING_REQUIRED`.** A receiver that accepts only paired senders replies to `TRANSFER_REQUEST`
with `PAIRING_REQUIRED { transferId }` instead of `TRANSFER_ACCEPT`/`TRANSFER_REJECT`, then closes.
The sender fails the transfer with `PAIRING_REQUIRED` (origin: peer).

**One listener per device (T-007).** A device listens on a single TLS port for both pairing and
transfers. After the `HELLO`/`CAPABILITIES` handshake, the connecting side's first message selects
the session type: `PAIRING_CHALLENGE` starts pairing and `TRANSFER_REQUEST` starts a transfer. Any
other first message fails with `MALFORMED_MESSAGE`, and an unsupported pairing method fails with
`UNSUPPORTED_FEATURE`. Connections from blocked keys are closed before the handshake.

### 10.9 Add code (QR)

A device that is receiving can show an **add code**, usually as a QR code, so another device can
find it without discovery:

```
xshare://add?v=1&id=<device ID: 64 lowercase hex>&a=<ip:port>[&a=<ip:port>…]&n=<display name>
```

- `v` must be `1`. `id` is the device ID (§10.8). There are 1–4 `a` addresses, best first; IPv6 is
  written in brackets (`[fe80::1]:47800`). `n` is optional and percent-encoded.
- The whole code is at most 1024 bytes. Each parameter appears once, except `a`. Unknown parameters
  are ignored, so later versions can add some. Anything else is not an add code.
- A scanner connects to the addresses in order and **must** check that the TLS key matches `id`
  (§10.8). A reachable device with another key is refused, and nothing is added.
- A scanner **must** ignore addresses that are not on a local network (loopback, IPv4 private or
  link-local, IPv6 unique-local or link-local). Connecting shows the scanner's certificate, so a
  hostile code pointing at an internet host would learn the scanner's device ID. A code with no
  local address is refused without connecting.
- The code is not secret and is **not pairing**. It only says where to connect and which key to
  expect. Trust still needs the verification code (IDENTITY_AND_PAIRING.md). The name is not
  authenticated: it is shown only until the device's own name is known.
- Reference parser: `xshare_protocol::AddCode`.

## 11. Limits (Proposed)

| Limit                                                 | Value                        |
| ----------------------------------------------------- | ---------------------------- |
| Frame payload                                         | 1 MiB                        |
| Control message (all types except `TRANSFER_REQUEST`) | 64 KiB                       |
| `TRANSFER_REQUEST` message                            | 1 MiB                        |
| JSON nesting depth                                    | 64                           |
| Manifest entries                                      | 10,000                       |
| Relative path / segment / segments                    | 4,096 bytes / 255 bytes / 64 |
| Display name                                          | 255 characters               |
| Device ID                                             | 128 bytes                    |
| App version                                           | 64 bytes                     |
| Supported versions                                    | 16                           |
| Features per list / feature name                      | 64 / 64 bytes                |
| Media type                                            | 255 bytes                    |
| Error message                                         | 512 characters               |
| Integer size fields                                   | ≤ 2^53 − 1                   |

| Data frame payload | 256 KiB |

A manifest that exceeds 1 MiB must be split once chunked manifests are specified. Until then
such a transfer cannot be sent. This remains an open item for T-006.

### 11.1 Timeouts (Proposed)

| Timeout                                                                 | Value                                    | On expiry                                           |
| ----------------------------------------------------------------------- | ---------------------------------------- | --------------------------------------------------- |
| TCP connect                                                             | 10 s                                     | `TIMEOUT`                                           |
| TLS handshake (after TCP connects)                                      | 10 s                                     | Connection closed                                   |
| Idle read (handshake, waiting for `TRANSFER_START`, `FILE_BEGIN`, data) | 30 s                                     | `TIMEOUT`                                           |
| A single write blocked by a peer that is not reading                    | 30 s                                     | `TIMEOUT`                                           |
| Receiver waits for the user's decision                                  | 120 s                                    | Receiver sends `TRANSFER_ERROR { REQUEST_EXPIRED }` |
| Sender waits for a decision                                             | 135 s (receiver's 120 s plus 15 s grace) | `REQUEST_EXPIRED`                                   |
| Sender waits for `TRANSFER_COMPLETE` after the last `FILE_END`          | 120 s                                    | `TIMEOUT`                                           |
| User's pairing decision                                                 | 120 s                                    | `REQUEST_EXPIRED`                                   |
| Waiting for the peer's `PAIRING_RESULT` after ours                      | 135 s                                    | `TIMEOUT`                                           |

## 12. Error-code registry

Wire values are `SCREAMING_SNAKE_CASE`. The registry extends the categories in
`docs/TRANSFER_STATE_MACHINE.md` §5. v1 has no resume, so **partial data is always removed** on
failure or cancellation. "Retryable" means a _new_ transfer may succeed without user or peer
changes. User-facing wording is owned by the UI layer (localized).

| Code                    | Retryable | Meaning                                             |
| ----------------------- | --------- | --------------------------------------------------- |
| `MALFORMED_MESSAGE`     | No        | Invalid JSON, frame, envelope, or field shape/value |
| `MESSAGE_TOO_LARGE`     | No        | Frame or message exceeds a size limit               |
| `UNKNOWN_MESSAGE_TYPE`  | No        | Unregistered `type`                                 |
| `UNSUPPORTED_FEATURE`   | No        | Peer requires an unsupported capability             |
| `NOT_YET_SUPPORTED`     | No        | Reserved type or frame kind                         |
| `LIMIT_EXCEEDED`        | No        | Count, length, depth, or integer range exceeded     |
| `INVALID_MANIFEST`      | No        | Manifest duplicates, conflicts, or size mismatch    |
| `UNSUPPORTED_VERSION`   | No        | No common protocol major                            |
| `AUTHENTICATION_FAILED` | No        | Peer authentication failed                          |
| `PAIRING_REQUIRED`      | No        | Pairing needed first                                |
| `REJECTED_BY_RECEIVER`  | No        | Receiver declined                                   |
| `REQUEST_EXPIRED`       | Yes       | Request timed out awaiting the user                 |
| `SOURCE_CHANGED`        | Yes       | Source modified during send                         |
| `CONNECTION_LOST`       | Yes       | Connection dropped                                  |
| `TIMEOUT`               | Yes       | Operation timed out                                 |
| `INSUFFICIENT_SPACE`    | No        | Receiver out of space                               |
| `PERMISSION_DENIED`     | No        | Platform permission denied                          |
| `PATH_UNSAFE`           | No        | Relative path violates §10.6                        |
| `INTEGRITY_MISMATCH`    | No        | Digest verification failed                          |
| `CANCELLED`             | No        | Cancelled by either side                            |
| `INTERNAL_ERROR`        | No        | Unexpected failure                                  |

Codes added by newer versions decode as _unrecognized_ and are handled as non-retryable failures.
