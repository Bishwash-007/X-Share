# Rust Core API Specification

**Status:** Proposed v1 contract  
**Purpose:** Define a platform-neutral API used by Tauri desktop and React Native mobile adapters.

## 1. Design rules

- Rust owns discovery, identity, pairing, protocol, transport, transfer lifecycle, and safe file-write logic.
- UI adapters issue commands and subscribe to typed events; they do not own sockets or protocol state.
- All long-running work is asynchronous and cancellable.
- The core must not assume unrestricted filesystem paths on mobile.
- Platform-specific permissions, file picking, notifications, and destination handles are supplied by adapters.
- Public API types are versioned and serializable where bridge transport requires it.

## 2. Core handles

```rust
pub struct XShareCore { /* internal runtime and services */ }
pub struct DeviceId(pub String);
pub struct TransferId(pub String);
pub struct SessionId(pub String);
pub struct OperationId(pub String);
```

IDs are opaque to UI. Generate cryptographically random UUIDs or equivalent collision-resistant identifiers.

## 3. Initialization

```rust
pub struct CoreConfig {
    pub app_version: String,
    pub protocol_versions: Vec<u16>,
    pub display_name: String,
    pub discovery_enabled: bool,
    pub max_active_transfers: usize,
    pub max_pending_requests: usize,
}

pub async fn initialize(config: CoreConfig) -> Result<XShareCore, CoreError>;
pub async fn shutdown(core: &XShareCore) -> Result<(), CoreError>;
```

Initialization loads or creates device identity, initializes secure storage through a platform provider, and validates configuration. It must not silently enable auto-accept.

## 4. Command API

```rust
pub async fn start_discovery(core: &XShareCore) -> Result<(), CoreError>;
pub async fn stop_discovery(core: &XShareCore) -> Result<(), CoreError>;
pub async fn list_devices(core: &XShareCore) -> Result<Vec<DeviceSummary>, CoreError>;

pub async fn connect_manual(
    core: &XShareCore,
    endpoint: ManualEndpoint,
) -> Result<DeviceSummary, CoreError>;

pub async fn begin_pairing(
    core: &XShareCore,
    device_id: DeviceId,
) -> Result<PairingChallenge, CoreError>;

pub async fn confirm_pairing(
    core: &XShareCore,
    device_id: DeviceId,
    confirmation: PairingConfirmation,
) -> Result<TrustedDevice, CoreError>;

pub async fn forget_device(
    core: &XShareCore,
    device_id: DeviceId,
) -> Result<(), CoreError>;

pub async fn create_transfer(
    core: &XShareCore,
    request: OutgoingTransferRequest,
) -> Result<TransferId, CoreError>;

pub async fn accept_transfer(
    core: &XShareCore,
    transfer_id: TransferId,
    destination: ReceiveDestination,
) -> Result<(), CoreError>;

pub async fn reject_transfer(
    core: &XShareCore,
    transfer_id: TransferId,
    reason: Option<RejectReason>,
) -> Result<(), CoreError>;

pub async fn cancel_transfer(
    core: &XShareCore,
    transfer_id: TransferId,
) -> Result<(), CoreError>;

pub async fn get_transfer(
    core: &XShareCore,
    transfer_id: TransferId,
) -> Result<Option<TransferSnapshot>, CoreError>;

pub async fn list_transfers(
    core: &XShareCore,
    filter: TransferFilter,
) -> Result<Vec<TransferSnapshot>, CoreError>;

// Adding a device from its QR code (PROTOCOL.md "Add code"); never pairs.
pub fn my_add_code(core: &XShareCore) -> Result<String, CoreError>;
pub fn local_addresses(core: &XShareCore) -> Vec<String>;
pub async fn connect_from_code(
    core: &XShareCore,
    code: &str,
) -> Result<DeviceSummary, CoreError>;

// Transfer history (kept across restarts; never sent to peers).
pub async fn record_file_locations(
    core: &XShareCore,
    transfer_id: TransferId,
    locations: Vec<FileLocation>,
) -> Result<(), CoreError>;
pub async fn clear_history(core: &XShareCore) -> Result<(), CoreError>;
pub async fn forget_history(
    core: &XShareCore,
    device_id: DeviceId,
) -> Result<(), CoreError>;
```

**Transfer history.** Each transfer that ends (any terminal state) is written to
`transfer-history.json` in `PlatformServices.data_dir`, atomically (temporary file, then
rename). The newest 500 are kept, each with at most its first 200 files (`files_total` keeps
the real count). If the event stream drops an ending, the next `list_transfers` (or the
lag itself) records it, so no ended transfer is missing from history. `list_transfers` and `get_transfer` return live transfers
and history together, active first and then newest ended first. The peer is shown as known now,
falling back to the stored name. A damaged or newer-version file is renamed to
`transfer-history.json.bad` and history starts empty, with a `CoreWarning` (`HISTORY_RESET`).
`clear_history` and `forget_history` remove records only, never files.

**File locations.** `FileSummary.location` is where the file is on this device, if known:
- On desktop, received files get the saved path, and sent files get the source path.
- Adapters that move files after receipt (Android MediaStore or a chosen folder) report the
  final URI with `record_file_locations`.
- Locations are local only and never sent to peers.

**Add code.**
- `my_add_code` needs receiving to be on and a LAN address. Otherwise it returns `INVALID_INPUT`
  or `CONNECTION_FAILED` with a message for the user.
- `connect_from_code` connects to the code's addresses in order. A reachable device whose key
  differs is refused with `AUTHENTICATION_FAILED` ("This isn't the device in the code. Nothing
  was added."), and nothing is added.
- Anything that isn't a valid code gets `INVALID_INPUT` ("This isn't an XShare code.").

These are logical API signatures. Bridge-specific details may differ, but command semantics must remain consistent.

## 5. Core data types

```rust
pub struct DeviceSummary {
    pub id: DeviceId,
    pub display_name: String,
    pub platform: Platform,
    pub endpoint: Option<EndpointSummary>,
    pub protocol_versions: Vec<u16>,
    pub trust: TrustState,
    pub last_seen_ms: u64,
}

pub enum Platform {
    MacOS, Windows, Linux, Android, IOS, Unknown,
}

pub enum TrustState {
    Unknown, Pairing, Trusted, Blocked,
}

pub struct OutgoingTransferRequest {
    pub receiver_id: DeviceId,
    pub entries: Vec<SourceEntry>,
}

pub enum SourceEntry {
    File { source: SourceHandle, display_name: String, size: u64 },
    Directory { source: SourceHandle, display_name: String },
}

pub enum ReceiveDestination {
    DesktopDirectory { path: PathToken },
    MobileDocumentTree { opaque_token: String },
    AppManagedStorage,
}

pub struct TransferSnapshot {
    pub id: TransferId,
    pub direction: TransferDirection,
    pub peer: DeviceSummary,
    pub state: TransferState,
    pub total_bytes: u64,
    pub completed_bytes: u64,
    pub files_total: u32,
    pub files_completed: u32,
    pub bytes_per_second: Option<u64>,
    pub error: Option<TransferErrorInfo>,
    pub files: Vec<FileSummary>,      // name, size, location (local only)
    pub ended_at_ms: Option<u64>,     // set once the transfer ended
}

pub enum TransferDirection { Send, Receive }
```

`SourceHandle` and `PathToken` are adapter-owned abstractions. Do not expose raw mobile filesystem paths as if they were universally accessible.

## 6. Event API

The core publishes typed events through an event stream. Suggested events:

- `DiscoveryStarted`
- `DiscoveryStopped`
- `DeviceDiscovered`
- `DeviceUpdated`
- `DeviceLost`
- `PairingRequested`
- `PairingProgress`
- `PairingCompleted`
- `IncomingTransferRequested`
- `TransferStateChanged`
- `TransferProgress`
- `TransferFileCompleted`
- `TransferCompleted`
- `TransferFailed`
- `TransferCancelled`
- `CoreWarning`

Events must include correlation IDs where applicable. Progress events may be coalesced to avoid UI flooding. UI must be able to recover current state through snapshot queries after reconnecting to the event stream.

## 7. Error model

```rust
pub enum CoreError {
    InvalidInput,
    PermissionDenied,
    DeviceUnavailable,
    ProtocolMismatch,
    AuthenticationFailed,
    PairingFailed,
    ConnectionFailed,
    TransferRejected,
    TransferCancelled,
    StorageUnavailable,
    InsufficientSpace,
    IntegrityFailure,
    ResourceLimit,
    UnsupportedPlatformFeature,
    Internal,
}
```

Bridge responses should contain a stable machine-readable code, a safe user-facing message, and optional diagnostic correlation ID. Never serialize secrets, private keys, or sensitive internal details.

## 8. Bridge strategy

- Desktop: expose selected commands and events through Tauri commands/events.
- Mobile: prototype a Rust library bridge with a minimal native module before choosing a long-term binding generator.
- Android: JNI/Kotlin adapter.
- iOS: Swift/Objective-C FFI adapter.
- Keep the core API independent of React, Tauri, JNI, and Swift.

## 9. API acceptance criteria

- A mock adapter can initialize core, start discovery, and receive events.
- Commands return typed errors rather than panicking.
- Cancellation is idempotent.
- Snapshot queries reflect the authoritative core state.
- Core logic is testable without a UI.

## 10. v1 implementation notes (T-007)

`crates/core` (`xshare-core`) implements this contract. The signatures above are logical. Where the
implementation differs or adds to them, the difference is listed here.

- **Shape.** Commands are `async` methods on `XShareCore`, which is cheap to clone. `initialize`
  also takes `PlatformServices`, which holds three things: the identity key's `SecretStore`, an
  app-private `data_dir` for the trusted-device list (public keys only; `None` keeps the list in
  memory), and an optional `app_storage_dir` for `AppManagedStorage`.
- **Added commands.**
  - `subscribe()` returns the event stream.
  - `local_device()` returns this device's ID and fingerprint.
  - `start_receiving(options)` / `stop_receiving()` open and close one TLS listener that serves both
    pairing and transfers (PROTOCOL §10.8). They also announce the device on the LAN, which happens
    only while receiving (ADR-005). Transfers already running continue after `stop_receiving`.
  - `block_device` blocks a device. For now this only works for paired devices, because blocking
    pins a key.
  - `pending_pairings()` lists pairings that are waiting for the local user.
- **Configuration additions.** `CoreConfig` adds three fields:
  - `platform`.
  - `incoming_policy`: `askEveryone` (the default) or `pairedOnly`, which answers `PAIRING_REQUIRED`.
  - `request_timeout_ms`: how long an incoming request may wait for a decision.

  There is no auto-accept option.
- **Pairing.**
  - `begin_pairing` connects and checks the device's TLS key. It returns once the handshake has
    finished and the code can be shown.
  - The other device receives `PairingRequested`, with `incoming: true`.
  - Both sides answer with `confirm_pairing`. It returns `PairingResult::Paired(TrustedDevice)` or
    `Declined { byPeer }`, rather than only `TrustedDevice`, because declining is a normal outcome,
    not an error.
  - A failure is an error: `PAIRING_FAILED`, or `AUTHENTICATION_FAILED` when the key does not match.
- **`connect_manual`** learns the device's key-derived ID through a TLS handshake. The name stays
  unknown until the device announces itself, pairs, or transfers.
- **Sending.**
  - `SourceEntry::File` carries only a `SourceHandle`. The core reads the name and size itself, so
    values supplied by the UI are never trusted.
  - `SourceEntry::Directory` with a desktop path sends every regular file inside it, named
    `<folder>/<path inside>` (for example `Trip/day 1/a.jpg`), in path order. Links are skipped,
    never followed, so nothing outside the folder is sent. Empty subfolders are not sent. Items
    whose names can't be sent (control characters, characters Windows forbids, and so on) are
    left out, with a `CoreWarning` (`FOLDER_ITEMS_SKIPPED`) giving the count. A folder with no
    sendable files, or more than 10,000, fails the transfer locally.
  - `create_transfer_from_opened` names may include folders the same way. That is how the phone
    sends a folder: the platform adapter walks it and opens each file. The names are validated
    like any relative path. An unsendable name inside a folder (it contains `/`) is left out and
    counted as above; one on a file picked on its own fails with `PATH_UNSAFE`.
  - Mobile `SourceHandle`s in `create_transfer` return `UNSUPPORTED_PLATFORM_FEATURE`. Mobile
    adapters use `create_transfer_from_opened`.
  - `OutgoingTransferRequest.allow_unpaired` must be set to send to an unpaired device. Otherwise
    the call fails with `PAIRING_REQUIRED`.
  - Every connection checks that the TLS key matches the target device ID, so discovery metadata
    is never treated as identity.
- **Receiving.**
  - `accept_transfer` checks the destination before answering. If the destination is unusable, it
    returns `STORAGE_UNAVAILABLE` and the request stays pending, so the user can choose again.
  - `MobileDocumentTree` is not supported yet.
- **Errors.** `CoreError { code, message }`. The codes are those of §7 plus `PAIRING_REQUIRED`,
  serialized in SCREAMING_SNAKE_CASE. Transfer snapshots carry `TransferErrorInfo { code, fromPeer,
  retryable, message }`, where `code` is the wire code (PROTOCOL §12).
- **Events.**
  - Emitted as listed in §6, with these changes:
    - `TransferCreated` is added (for outgoing transfers).
    - `ReceivingStarted` / `ReceivingStopped` are added.
    - `PairingCompleted` carries the result or error.
  - Not emitted separately:
    - `TransferCompleted`, `TransferFailed` and `TransferCancelled` are `TransferStateChanged` with a
      terminal `to`.
    - File completion shows up in `TransferProgress.filesCompleted`.
    - `PairingProgress` has no intermediate steps to report.
  - Progress is coalesced to at most one event every 100 ms, plus one for each completed file.
  - Events are hints. After a lagged stream (which raises the `EVENTS_DROPPED` warning) or a
    reconnect, re-read state with `list_transfers` / `list_devices`.
- **Serialization.** Every type serializes to camelCase JSON. Tagged enums use `"type"` for events
  and results, and `"kind"` for inputs.
- **Speed.** `bytesPerSecond` (on `TransferSnapshot` and `transferProgress`) is the average over
  the last 3 seconds of progress, absent until half a second of progress is known, and absent once
  a transfer ends. Apps work out time left from it.
- **Tests.**
  - `crates/core/tests/mock_adapter.rs` drives two cores through commands and events only. It
    covers pairing, accept, reject, cancel, expiry, policy, an impostor at a known address,
    restarts and errors.
  - `tests/live_discovery.rs` is `#[ignore]` and tests mDNS discovery through the API.
