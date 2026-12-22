# Transfer Protocol State Machine

**Status:** Proposed v1 lifecycle contract

## 1. Outgoing transfer states

```mermaid
stateDiagram-v2
  [*] --> Draft
  Draft --> Preparing: validate sources
  Preparing --> Connecting: source manifest ready
  Preparing --> Failed: invalid source
  Connecting --> Negotiating: secure connection established
  Connecting --> Failed: timeout / connection error
  Negotiating --> AwaitingReceiver: request sent
  Negotiating --> Failed: protocol/auth error
  AwaitingReceiver --> Accepted: receiver accepts
  AwaitingReceiver --> Rejected: receiver rejects
  AwaitingReceiver --> Cancelled: sender cancels / request expires
  Accepted --> Transferring: transfer begins
  Transferring --> Verifying: all bytes sent
  Transferring --> Cancelled: cancel
  Transferring --> Interrupted: connection lost
  Transferring --> Failed: unrecoverable error
  Interrupted --> Connecting: retry / resume
  Interrupted --> Cancelled: user cancels
  Verifying --> Completed: integrity and finalization succeed
  Verifying --> Failed: integrity / finalization error
  Completed --> [*]
  Rejected --> [*]
  Cancelled --> [*]
  Failed --> [*]
```

## 2. Incoming transfer states

```mermaid
stateDiagram-v2
  [*] --> RequestReceived
  RequestReceived --> AwaitingUser: request validated
  RequestReceived --> Rejected: invalid / policy denied
  AwaitingUser --> Accepted: user accepts
  AwaitingUser --> Rejected: user rejects
  AwaitingUser --> Expired: request timeout
  Accepted --> PreparingStorage: destination selected
  PreparingStorage --> Receiving: storage ready
  PreparingStorage --> Failed: permission / space error
  Receiving --> Verifying: all data received
  Receiving --> Interrupted: connection lost
  Receiving --> Cancelled: user cancels
  Receiving --> Failed: storage / protocol error
  Interrupted --> Receiving: retry / resume negotiated
  Interrupted --> Cancelled: user cancels
  Verifying --> Finalizing: integrity passed
  Verifying --> Failed: integrity failed
  Finalizing --> Completed: safe final write
  Finalizing --> Failed: finalization error
  Completed --> [*]
  Rejected --> [*]
  Expired --> [*]
  Cancelled --> [*]
  Failed --> [*]
```

## 2.1 v1 implementation rules (T-006)

The diagrams above are the long-term contract. v1 implements them with these
decisions (`crates/transfer/src/state.rs` is the authoritative table; its
tests enumerate legal and illegal transitions):

- **Any non-terminal state may move to `Cancelled` or `Failed`.** The
  diagrams draw only the most common edges; in v1, cancel and fatal errors
  are allowed from every active state (e.g. `Negotiating --> Cancelled`).
- **No `Interrupted` in v1.** Resume is not specified (§6), so connection
  loss is `Failed` with `CONNECTION_LOST` (retryable) and partial data is
  removed. `Interrupted` exists in the type only for the future resume
  contract; no v1 transition reaches it. UI "Retry" creates a new transfer.
- **Outgoing request expiry is `Expired`, not `Cancelled`.** The sender
  mirrors the receiver: `AwaitingReceiver --> Expired` on `REQUEST_EXPIRED`.
  A sender-side cancel while waiting is `Cancelled`.
- **`PAIRING_REQUIRED` is a rejection.** `AwaitingReceiver --> Rejected`
  (sender) and `RequestReceived`/`AwaitingUser --> Rejected` (receiver),
  with error code `PAIRING_REQUIRED`.
- **Policy refusals before asking the user** (pending-request limit →
  `BUSY`) are `RequestReceived --> Rejected`.
- **Sender `Verifying`** means all bytes and `FILE_END`s are sent and the
  sender waits for `TRANSFER_COMPLETE`. Sender `Completed` requires that
  confirmation.
- **Receiver `Verifying`** is entered when the last file's `FILE_END`
  arrives (each file is hashed while streaming and checked at its own
  `FILE_END`); `Finalizing` moves all verified files to final names.
- **Terminal state from an error code:** `CANCELLED` → `Cancelled`;
  `REJECTED_BY_RECEIVER` / `PAIRING_REQUIRED` → `Rejected`;
  `REQUEST_EXPIRED` → `Expired` (only while awaiting a decision, otherwise
  `Failed`); everything else → `Failed`. The error stays on the snapshot.
- **Events:** `Created`, `StateChanged{from,to,error}`, `IncomingRequest`
  and coalesced `Progress` (at most every 100 ms, plus every file
  completion). Events are a hint; after a lagged subscriber or app restart,
  snapshots (`TransferRegistry::list`) are authoritative.
- **Limits (Proposed):** 8 active transfers, 4 incoming requests awaiting
  the user (more are rejected with `BUSY`), last 100 finished transfers kept
  for snapshots. Request expiry uses `TransferConfig::decision_timeout`.

## 3. State invariants

- A transfer has one authoritative state in the core.
- Terminal states are `Completed`, `Rejected`, `Expired`, `Cancelled`, and `Failed`.
- A terminal transfer cannot restart; retry creates a new transfer or a defined resume session.
- Receiver consent precedes data transfer.
- `Completed` means integrity verification and destination finalization succeeded.
- `Interrupted` is non-terminal and must expose whether safe resume is possible.
- Cancellation is idempotent.
- State transitions must be validated; invalid transitions return a protocol/core error.
- Progress must never exceed total bytes.
- Files are not presented as complete before finalization.

## 4. Request expiration and resource limits

- Incoming requests expire after a configurable bounded interval.
- Limit pending requests, manifest entries, filename/path length, total declared size, and concurrent transfers.
- Apply connection and request rate limits.
- A peer cannot keep an unbounded transfer session alive without activity.

## 5. Error categories

- `INVALID_MANIFEST`
- `UNSUPPORTED_VERSION`
- `AUTHENTICATION_FAILED`
- `PAIRING_REQUIRED`
- `REJECTED_BY_RECEIVER`
- `REQUEST_EXPIRED`
- `SOURCE_CHANGED`
- `CONNECTION_LOST`
- `TIMEOUT`
- `INSUFFICIENT_SPACE`
- `PERMISSION_DENIED`
- `PATH_UNSAFE`
- `INTEGRITY_MISMATCH`
- `CANCELLED`
- `INTERNAL_ERROR`

Each error should define retryability, user-facing wording, and whether partial data is retained or removed.

The wire registry, which adds protocol-level codes and defines retryability, is in `docs/PROTOCOL.md` §12.

## 6. Resume contract (future capability)

Resume must not be improvised. Before implementation, specify:
- stable transfer/session identity
- chunk boundaries and chunk hashes
- receiver's verified chunk map
- sender source-change detection
- authenticated resume token
- expiry and replay behavior
- cleanup policy for abandoned partial files

Until this contract is approved, interruption should safely fail or restart from the beginning; never claim resume support.
