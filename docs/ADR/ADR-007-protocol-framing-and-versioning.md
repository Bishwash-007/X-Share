# ADR-007: Protocol framing and version negotiation

- Status: Accepted (limits Proposed)
- Date: 2026-12-21

## Context
`docs/PROTOCOL.md` §9 left TCP framing, error codes, limits, and the handling of unknown or
mandatory features open. T-002 (Protocol primitives) needs a concrete, testable contract that
desktop and mobile share through the Rust core.

## Decision
- **Framing:** a 4-byte big-endian payload length, a 1-byte kind, then the payload. Kind `0x01` is a
  JSON control message (≤ 1 MiB). Kind `0x02` is a raw data chunk (≤ 256 KiB) belonging to the file
  opened by the last `FILE_BEGIN` (layout added in T-003). The header is validated before the
  payload is buffered.
- **Envelope:** JSON `{version, messageId, type, sessionId, payload}`. `version` is the protocol
  major. IDs are canonical lowercase UUIDs.
- **Unknown input:** strict types, lenient fields. Unknown message types are rejected, and unknown
  fields are ignored. Unknown enum values map to explicit fallbacks. Mandatory features are declared
  in `CAPABILITIES.required`.
- **Negotiation:** the highest common major, then the lower of the two peers' highest minors.
- **Scope:** pairing payloads were reserved in T-002 and specified in T-004 (`PROTOCOL.md` §10.8,
  ADR-006).
- **Limits:** conservative defaults (64 KiB control, 1 MiB manifest, 10,000 entries, 4,096-byte
  paths, depth 64). Marked Proposed pending measurement.

## Alternatives
- *Newline-delimited JSON:* simpler, but it cannot carry binary data frames and makes size
  enforcement harder.
- *Binary encodings (CBOR/Protobuf):* more compact, but harder to debug, and JSON was already
  proposed for control messages. The data path is binary regardless.
- *Fully strict parsing (reject unknown fields):* safest, but every field addition would require a
  major version bump.
- *Generous limits (256 KiB / 8 MiB / 100k entries):* fewer chunked-manifest cases, but a larger
  denial-of-service surface.

## Consequences
- Manifests above 1 MiB cannot be sent until chunked manifests are specified.
- Ignoring unknown fields means security-relevant additions must be gated by `required` features
  or a new major, never by an optional field alone.
- Frame errors are fatal for the connection (no resynchronization).

## Validation
`crates/protocol` unit tests and fixture conformance tests (`fixtures/valid`, `fixtures/invalid`).
Cross-version fixtures are added when v1.1 or v2 exists.
