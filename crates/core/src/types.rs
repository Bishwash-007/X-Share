//! Public API types (`docs/RUST_CORE_API.md` §3, §5, §6).
//!
//! Every type that crosses a bridge (Tauri, native mobile) serializes as
//! camelCase JSON; enums are tagged with `"type"` (or `"kind"` for inputs).
//! IDs are opaque strings to the UI.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use xshare_identity::TrustState;
pub use xshare_transfer::{Direction as TransferDirection, Platform, RejectReason, TransferState};

/// Opaque device identifier (key-derived; see ADR-006).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceId(pub String);

/// Opaque transfer identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TransferId(pub String);

impl std::fmt::Display for DeviceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Display for TransferId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Who may start a transfer to this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IncomingPolicy {
    /// Any non-blocked device may ask; the user always decides.
    #[default]
    AskEveryone,
    /// Only paired devices may ask; others get `PAIRING_REQUIRED`.
    PairedOnly,
}

/// Core configuration (`docs/RUST_CORE_API.md` §3). There is no auto-accept
/// option: every incoming transfer needs a user decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreConfig {
    /// Application version sent in `HELLO`.
    pub app_version: String,
    /// Protocol majors to offer. v1 supports only `[1]`.
    pub protocol_versions: Vec<u16>,
    /// Name shown to other devices (validated like `HELLO.displayName`).
    pub display_name: String,
    /// This device's platform label.
    pub platform: Platform,
    /// Allow mDNS discovery and announcements.
    pub discovery_enabled: bool,
    /// Maximum non-terminal transfers.
    pub max_active_transfers: usize,
    /// Maximum incoming requests awaiting the user.
    pub max_pending_requests: usize,
    /// Who may send to this device.
    pub incoming_policy: IncomingPolicy,
    /// How long an incoming request waits for the user (milliseconds).
    pub request_timeout_ms: u64,
}

impl CoreConfig {
    /// Defaults with the given name, platform and app version.
    pub fn new(
        display_name: impl Into<String>,
        platform: Platform,
        app_version: impl Into<String>,
    ) -> Self {
        Self {
            app_version: app_version.into(),
            protocol_versions: vec![1],
            display_name: display_name.into(),
            platform,
            discovery_enabled: true,
            max_active_transfers: 8,
            max_pending_requests: 4,
            incoming_policy: IncomingPolicy::AskEveryone,
            request_timeout_ms: 120_000,
        }
    }

    pub(crate) fn request_timeout(&self) -> Duration {
        Duration::from_millis(self.request_timeout_ms)
    }
}

/// This device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDevice {
    /// Key-derived device ID.
    pub id: DeviceId,
    /// Short fingerprint for display (`xxxx-xxxx-xxxx-xxxx`).
    pub fingerprint: String,
    /// Display name.
    pub display_name: String,
    /// Platform.
    pub platform: Platform,
}

/// Where a device can be reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointSummary {
    /// Candidate socket addresses, best first.
    pub addresses: Vec<String>,
    /// How the endpoint was learned.
    pub source: EndpointSource,
}

/// How an endpoint was learned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndpointSource {
    /// mDNS announcement (untrusted until TLS confirms the key).
    Discovered,
    /// Entered by the user ([`crate::XShareCore::connect_manual`]).
    Manual,
}

/// A device known to the core. Only `id` and `trust` are authoritative;
/// `display_name` and `platform` are the device's own unverified claims (or
/// the name saved at pairing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSummary {
    /// Device ID.
    pub id: DeviceId,
    /// Short fingerprint for display.
    pub fingerprint: String,
    /// Display name (unverified unless `trust` is `Trusted`).
    pub display_name: String,
    /// Platform claim.
    pub platform: Platform,
    /// Reachability, if known.
    pub endpoint: Option<EndpointSummary>,
    /// Protocol majors the device announced (empty if unknown).
    pub protocol_versions: Vec<u16>,
    /// Local trust decision.
    pub trust: TrustState,
    /// Unix milliseconds of the last sighting or contact (0 if never).
    pub last_seen_ms: u64,
}

/// A manually entered endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualEndpoint {
    /// `ip:port`, e.g. `192.168.1.20:47800` or `[fe80::1]:47800`.
    pub address: String,
}

/// Options for [`crate::XShareCore::start_receiving`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiveOptions {
    /// Listening address; default `0.0.0.0:47800`.
    pub listen: Option<SocketAddr>,
    /// Announce on the LAN while receiving (needs `discovery_enabled`).
    pub announce: bool,
}

impl Default for ReceiveOptions {
    fn default() -> Self {
        Self {
            listen: None,
            announce: true,
        }
    }
}

/// Where this device is listening.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivingInfo {
    /// Bound socket address.
    pub address: String,
    /// Bound port.
    pub port: u16,
    /// Whether the device is announced via mDNS.
    pub announced: bool,
}

/// A pairing awaiting the local user's confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingChallenge {
    /// The other device (key-verified).
    pub device_id: DeviceId,
    /// Its fingerprint.
    pub fingerprint: String,
    /// Its claimed name.
    pub display_name: String,
    /// The 6-digit code both screens must show.
    pub code: String,
    /// `true` if the other device started the pairing.
    pub incoming: bool,
}

/// The user's answer to a pairing code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PairingConfirmation {
    /// The codes match.
    Confirm,
    /// The codes differ or the user declined.
    Reject,
}

/// A paired device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedDevice {
    /// Device ID (its key is pinned).
    pub id: DeviceId,
    /// Fingerprint.
    pub fingerprint: String,
    /// Name saved at pairing time.
    pub display_name: String,
}

/// How a pairing ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
pub enum PairingResult {
    /// Both users confirmed; the key is pinned.
    Paired(TrustedDevice),
    /// A user declined; nothing was saved.
    Declined {
        /// `true` if the other device declined.
        by_peer: bool,
    },
}

/// A file (or, later, folder) to send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum SourceEntry {
    /// One file. Its name and size are read by the core, not trusted from the UI.
    File {
        /// Where to read it.
        source: SourceHandle,
    },
    /// A folder (not supported yet: `UNSUPPORTED_PLATFORM_FEATURE`).
    Directory {
        /// Where to read it.
        source: SourceHandle,
    },
}

/// Adapter-owned handle to readable content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum SourceHandle {
    /// A desktop filesystem path chosen by the user (picker or drag-and-drop).
    DesktopPath {
        /// Absolute path.
        path: PathBuf,
    },
    /// A mobile content URI / security-scoped bookmark (T-010/T-011; not yet
    /// supported).
    Mobile {
        /// Adapter-defined token.
        token: String,
    },
}

/// What to send and to whom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingTransferRequest {
    /// Receiving device.
    pub receiver_id: DeviceId,
    /// Files to send.
    pub entries: Vec<SourceEntry>,
    /// Send even though the receiver is not paired. The UI must have warned
    /// the user that the receiver's name is unverified.
    pub allow_unpaired: bool,
}

/// Where accepted files are saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum ReceiveDestination {
    /// An existing desktop directory chosen by the user.
    DesktopDirectory {
        /// Absolute path.
        path: PathBuf,
    },
    /// A mobile document tree (Android SAF / iOS bookmark; not yet supported).
    MobileDocumentTree {
        /// Adapter-defined token.
        opaque_token: String,
    },
    /// The adapter-provided app storage directory
    /// ([`crate::PlatformServices::app_storage_dir`]).
    AppManagedStorage,
}

/// One file in a transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSummary {
    /// Relative path (validated by the protocol layer).
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// Where the file is on this device, once known: a path on desktop, a
    /// content URI on Android. Received files: where they were saved; sent
    /// files: the source path, when the platform has one. Local only; never
    /// sent to peers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
}

/// Where one file of a transfer is on this device (see [`FileSummary::location`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileLocation {
    /// The file's name in the transfer ([`FileSummary::name`]).
    pub name: String,
    /// Path or URI.
    pub location: String,
}

/// Why a transfer ended unsuccessfully.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferErrorInfo {
    /// Wire error code, e.g. `REJECTED_BY_RECEIVER` (`docs/PROTOCOL.md` §12).
    pub code: String,
    /// `true` if the other device reported it.
    pub from_peer: bool,
    /// Whether retrying (as a new transfer) may succeed.
    pub retryable: bool,
    /// Safe diagnostic text (no secrets or paths of the other device).
    pub message: String,
}

/// Point-in-time view of a transfer (`docs/RUST_CORE_API.md` §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferSnapshot {
    /// Transfer ID.
    pub id: TransferId,
    /// Direction.
    pub direction: TransferDirection,
    /// The other device, once known.
    pub peer: Option<DeviceSummary>,
    /// State.
    pub state: TransferState,
    /// Files.
    pub files: Vec<FileSummary>,
    /// Declared total bytes.
    pub total_bytes: u64,
    /// Bytes sent / written (never above `total_bytes`).
    pub completed_bytes: u64,
    /// Number of files.
    pub files_total: u32,
    /// Files fully sent / verified.
    pub files_completed: u32,
    /// Not computed yet (always `None`).
    pub bytes_per_second: Option<u64>,
    /// Set for `rejected`, `expired`, `cancelled` and `failed`.
    pub error: Option<TransferErrorInfo>,
    /// When it ended (Unix ms); `None` while active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<u64>,
}

/// Which transfers [`crate::XShareCore::list_transfers`] returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferFilter {
    /// All known (active and recent history).
    #[default]
    All,
    /// Not in a terminal state.
    Active,
    /// In a terminal state.
    Finished,
}

/// Events published by the core (`docs/RUST_CORE_API.md` §6). Events are
/// hints: after reconnecting or a `Lagged` error, re-read snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
pub enum CoreEvent {
    /// Browsing for devices started.
    DiscoveryStarted,
    /// Browsing stopped.
    DiscoveryStopped,
    /// Listening for incoming pairing and transfers.
    ReceivingStarted(ReceivingInfo),
    /// No longer listening (running transfers continue).
    ReceivingStopped,
    /// A new device was found.
    DeviceDiscovered(DeviceSummary),
    /// A known device changed (name, addresses, trust).
    DeviceUpdated(DeviceSummary),
    /// A discovered device withdrew its announcement.
    DeviceLost {
        /// Device.
        device_id: DeviceId,
    },
    /// Another device wants to pair: show the code and call `confirm_pairing`.
    PairingRequested(PairingChallenge),
    /// A pairing ended (either direction).
    PairingCompleted {
        /// Device.
        device_id: DeviceId,
        /// Outcome, or `None` if it failed (see `error`).
        result: Option<PairingResult>,
        /// Failure reason.
        error: Option<String>,
    },
    /// A transfer appeared (outgoing: created).
    TransferCreated(TransferSnapshot),
    /// An incoming transfer needs `accept_transfer` / `reject_transfer`.
    IncomingTransferRequested(TransferSnapshot),
    /// Validated state change. Terminal states carry `error` when unsuccessful.
    TransferStateChanged {
        /// Transfer.
        transfer_id: TransferId,
        /// Previous state.
        from: TransferState,
        /// New state.
        to: TransferState,
        /// Why it ended, for unsuccessful terminal states.
        error: Option<TransferErrorInfo>,
    },
    /// Coalesced progress (at most every 100 ms, plus each completed file).
    TransferProgress {
        /// Transfer.
        transfer_id: TransferId,
        /// Bytes done.
        completed_bytes: u64,
        /// Total bytes.
        total_bytes: u64,
        /// Files done.
        files_completed: u32,
        /// Number of files.
        files_total: u32,
        /// Current speed, once known (a few seconds' average).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes_per_second: Option<u64>,
    },
    /// Something the user may need to act on (e.g. no network for discovery).
    CoreWarning {
        /// Stable code, e.g. `NO_NETWORK`, `MULTICAST_UNAVAILABLE`.
        code: String,
        /// Explanation.
        message: String,
    },
}

/// A file the platform adapter opened for reading (Rust API only, for
/// [`crate::XShareCore::create_transfer_from_opened`]).
#[derive(Debug)]
pub struct OpenedSource {
    /// Open for reading, positioned at the start. Must be a regular file.
    pub file: std::fs::File,
    /// The name the platform reports for it (validated like any file name).
    pub display_name: String,
}

/// A DNS-SD service found by a platform discovery service (Android NSD, iOS
/// Bonjour), passed to [`crate::XShareCore::report_discovered`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalServiceRecord {
    /// Unescaped instance name.
    pub instance_name: String,
    /// SRV port.
    pub port: u16,
    /// Resolved addresses.
    pub addresses: Vec<std::net::IpAddr>,
    /// TXT pairs as received (`None` for a key without `=`).
    pub txt: Vec<(String, Option<Vec<u8>>)>,
}

/// What a platform discovery service should publish while receiving.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceAnnouncement {
    /// DNS-SD type without domain, e.g. `_xshare._tcp`.
    pub service_type: String,
    /// Instance name.
    pub instance_name: String,
    /// TLS listener port.
    pub port: u16,
    /// TXT key/value pairs.
    pub txt: Vec<(String, String)>,
}
