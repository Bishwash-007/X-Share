//! # xshare-transfer
//!
//! Streaming transfer engine (see `docs/PROTOCOL.md` §10.7, `docs/TRANSFER_STATE_MACHINE.md`).
//!
//! ## Provides
//! - [`send`] / [`receive`] (T-003): one transfer over an established framed
//!   connection: handshake, manifest, receiver consent, bounded-memory
//!   streaming, SHA-256 verification, safe finalization, progress, and
//!   cancellation.
//! - [`pair_initiate`] / [`pair_respond`] (T-004): bilateral numeric-comparison
//!   pairing (`docs/PROTOCOL.md` §10.8). The caller pins the key only after
//!   [`PairingOutcome::Paired`].
//! - [`TransferState`] / [`Tracker`] / [`TransferRegistry`] (T-006): the
//!   typed lifecycle with validated transitions, snapshots, a coalesced event
//!   stream, incoming approval, request expiry, and limits.
//! - Identity binding (T-004): with [`TransferConfig::peer_device_id`] set to
//!   the ID proven by TLS, a `HELLO` claiming another ID fails with
//!   `AUTHENTICATION_FAILED`.
//!
//! ## Guarantees
//! - Memory per transfer is bounded by the chunk size and frame limits, not
//!   by file size.
//! - Receiver consent is an explicit [`Decision`] from the caller; there is
//!   no implicit auto-accept.
//! - The receiver reports success only after every file is verified and
//!   finalized. The sender reports success only after `TRANSFER_COMPLETE`.
//! - On failure or cancellation all temporary data is removed (no resume).
//!
//! ## Not yet (later tasks)
//! - Deciding trust: callers (`xshare-identity`, later `xshare-core`) decide
//!   whether a TLS-authenticated key is trusted, unknown, or blocked.
//! - Platform-neutral core commands over this API (T-007).

mod inbound;
mod pairing;
mod receive;
mod send;
mod session;
pub mod state;
mod tracker;

use std::fmt;
use std::time::Duration;

pub use inbound::{Inbound, InboundKind, accept_inbound};
pub use pairing::{PairingOutcome, PairingPrompt, pair_initiate, pair_respond};
pub use receive::{Decision, IncomingOffer, OfferedFile, ReceiveOutcome, SavedFile, receive};
pub use send::{
    FolderSources, OpenedFile, SendOutcome, SourceFile, SourceLocation, prepare_folder,
    prepare_opened, prepare_sources, send,
};
pub use state::{Direction, IllegalTransition, TransferState};
pub use tokio_util::sync::CancellationToken;
pub use tracker::{
    PROGRESS_EVENT_INTERVAL, RegistryError, RegistryLimits, Tracker, TransferEvent,
    TransferRegistry, TransferSnapshot,
};
pub use xshare_protocol::ErrorCode;
pub use xshare_protocol::message::{Platform, RejectReason};

use xshare_protocol::limits::MAX_DATA_FRAME_PAYLOAD_BYTES;

/// Self-description this peer sends in `HELLO`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalPeer {
    /// Opaque device identifier (`[A-Za-z0-9_-]`, ≤ 128 bytes).
    pub device_id: String,
    /// Display name.
    pub display_name: String,
    /// Platform label.
    pub platform: Platform,
    /// Application version.
    pub app_version: String,
}

/// What the remote peer says about itself in `HELLO`. Only `device_id` can be
/// authenticated (when [`TransferConfig::peer_device_id`] is set); names and
/// platform are always unverified labels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerInfo {
    /// Device identifier (verified against TLS when the config binds it).
    pub device_id: String,
    /// Claimed display name.
    pub display_name: String,
    /// Claimed platform.
    pub platform: Platform,
    /// Claimed application version.
    pub app_version: String,
}

/// Tunables for one transfer or pairing session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferConfig {
    /// Bytes per data frame (clamped to 1 B – 256 KiB).
    pub chunk_size: usize,
    /// How long the receiver waits for the user's decision before the request
    /// expires (`REQUEST_EXPIRED`). The sender waits slightly longer.
    pub decision_timeout: Duration,
    /// How long the sender waits for `TRANSFER_COMPLETE` after the last file.
    pub completion_timeout: Duration,
    /// Device ID proven by the transport (hash of the TLS peer key). When set,
    /// the peer's `HELLO.deviceId` must equal it or the session fails with
    /// `AUTHENTICATION_FAILED`. `None` only for unauthenticated test transports.
    pub peer_device_id: Option<String>,
}

impl Default for TransferConfig {
    fn default() -> Self {
        Self {
            chunk_size: MAX_DATA_FRAME_PAYLOAD_BYTES,
            decision_timeout: Duration::from_secs(120),
            completion_timeout: Duration::from_secs(120),
            peer_device_id: None,
        }
    }
}

/// Progress snapshot. `bytes_done` never exceeds `bytes_total`. On the
/// receiver, bytes count as done when written (verification follows per file).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    /// Declared total bytes.
    pub bytes_total: u64,
    /// Bytes sent (sender) or written (receiver).
    pub bytes_done: u64,
    /// Number of files.
    pub files_total: u32,
    /// Files fully sent (sender) or verified (receiver).
    pub files_done: u32,
}

/// Which side detected or initiated a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Detected or initiated by this peer.
    Local,
    /// Reported by the remote peer.
    Peer,
}

/// Why a transfer did not complete. `code` is the stable protocol error code;
/// `detail` is diagnostic text (may include peer-supplied text: do not show
/// verbatim as UI copy).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct TransferError {
    /// Stable error code.
    pub code: ErrorCode,
    /// Which side the failure came from.
    pub origin: Origin,
    /// Diagnostic detail.
    pub detail: String,
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = match self.origin {
            Origin::Local => "local",
            Origin::Peer => "peer",
        };
        write!(f, "{:?} ({side}): {}", self.code, self.detail)
    }
}
