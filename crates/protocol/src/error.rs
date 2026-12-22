//! Error-code registry and decode/encode errors (`docs/PROTOCOL.md` §12).

use serde::{Deserialize, Serialize};

use crate::path::PathError;

/// Stable, machine-readable error codes carried in `TRANSFER_ERROR`.
///
/// Serialized as `SCREAMING_SNAKE_CASE` strings. Codes received from a peer
/// that this version does not know decode as [`ErrorCode::Unrecognized`] and
/// must be treated as non-retryable failures; `Unrecognized` is never sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    // Protocol-level codes (introduced by T-002).
    /// Message is not valid JSON or does not match the envelope/payload shape.
    MalformedMessage,
    /// Frame or message exceeds a size limit.
    MessageTooLarge,
    /// Message `type` is not known to this protocol version.
    UnknownMessageType,
    /// Peer requires a capability feature this side does not support.
    UnsupportedFeature,
    /// Message type or frame kind is reserved but not yet specified.
    NotYetSupported,
    /// A count/length limit was exceeded or a field value is out of range.
    LimitExceeded,

    // Transfer error categories (`docs/TRANSFER_STATE_MACHINE.md` §5).
    /// Manifest is structurally invalid (duplicates, conflicts, size mismatch).
    InvalidManifest,
    /// No mutually supported protocol major version.
    UnsupportedVersion,
    /// Peer authentication failed.
    AuthenticationFailed,
    /// Peer must be paired before this operation.
    PairingRequired,
    /// Receiver rejected the transfer.
    RejectedByReceiver,
    /// Incoming request expired before the user responded.
    RequestExpired,
    /// A source file changed while it was being sent.
    SourceChanged,
    /// The connection was lost.
    ConnectionLost,
    /// An operation timed out.
    Timeout,
    /// Receiver lacks storage space.
    InsufficientSpace,
    /// A platform permission was denied.
    PermissionDenied,
    /// A relative path failed safety validation.
    PathUnsafe,
    /// Received data failed integrity verification.
    IntegrityMismatch,
    /// The transfer was cancelled.
    Cancelled,
    /// Unexpected internal failure.
    InternalError,

    /// A code from a newer protocol version that this side does not know.
    #[serde(other)]
    Unrecognized,
}

impl ErrorCode {
    /// Whether retrying (as a **new** transfer; resume is not supported) may succeed
    /// without user or peer changes. See the registry table in `docs/PROTOCOL.md` §12.
    pub const fn is_retryable(self) -> bool {
        matches!(
            self,
            Self::ConnectionLost | Self::Timeout | Self::RequestExpired | Self::SourceChanged
        )
    }
}

/// Error produced when decoding or encoding a frame or control message.
///
/// Messages never echo untrusted input (only positions, field names, and
/// limits) so errors are safe to log.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    /// Frame or message is larger than allowed.
    #[error("message of {size} bytes exceeds the {limit}-byte limit")]
    MessageTooLarge {
        /// Actual (or declared) size in bytes.
        size: usize,
        /// Applicable limit in bytes.
        limit: usize,
    },
    /// JSON nesting is deeper than allowed.
    #[error("JSON nesting exceeds depth {limit}")]
    NestingTooDeep {
        /// Maximum allowed depth.
        limit: usize,
    },
    /// Input is not valid JSON or does not match the expected shape.
    #[error("malformed message at line {line}, column {column}")]
    Malformed {
        /// 1-based line of the error (0 if unknown).
        line: usize,
        /// 1-based column of the error (0 if unknown).
        column: usize,
    },
    /// Frame header carries an unknown frame kind.
    #[error("unknown frame kind 0x{0:02x}")]
    UnknownFrameKind(u8),
    /// Frame declares an empty payload.
    #[error("empty frame payload")]
    EmptyFrame,
    /// A data frame arrived where a control message was required.
    #[error("unexpected data frame")]
    UnexpectedDataFrame,
    /// Envelope major version is not supported.
    #[error("unsupported protocol major version {0}")]
    UnsupportedVersion(u16),
    /// Message `type` is not part of this protocol version.
    #[error("unknown message type")]
    UnknownMessageType,
    /// Reserved message type or frame kind that is not yet specified.
    #[error("{0} is reserved and not yet supported")]
    NotYetSupported(&'static str),
    /// A field value is invalid.
    #[error("invalid `{field}`: {reason}")]
    InvalidField {
        /// Wire name of the field.
        field: &'static str,
        /// Why it is invalid.
        reason: &'static str,
    },
    /// A count or length limit was exceeded.
    #[error("`{field}` exceeds limit {limit}")]
    LimitExceeded {
        /// Wire name of the field.
        field: &'static str,
        /// Applicable limit.
        limit: u64,
    },
    /// A manifest relative path is unsafe.
    #[error("unsafe relative path in entry {index}: {reason}")]
    UnsafePath {
        /// Index of the manifest entry.
        index: usize,
        /// Which path rule failed.
        reason: PathError,
    },
    /// The manifest is structurally invalid.
    #[error("invalid manifest: {0}")]
    InvalidManifest(&'static str),
}

impl ProtocolError {
    /// The wire error code a peer should report for this error.
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::MessageTooLarge { .. } => ErrorCode::MessageTooLarge,
            Self::NestingTooDeep { .. } | Self::LimitExceeded { .. } => ErrorCode::LimitExceeded,
            Self::Malformed { .. }
            | Self::UnknownFrameKind(_)
            | Self::EmptyFrame
            | Self::UnexpectedDataFrame
            | Self::InvalidField { .. } => ErrorCode::MalformedMessage,
            Self::UnsupportedVersion(_) => ErrorCode::UnsupportedVersion,
            Self::UnknownMessageType => ErrorCode::UnknownMessageType,
            Self::NotYetSupported(_) => ErrorCode::NotYetSupported,
            Self::UnsafePath { .. } => ErrorCode::PathUnsafe,
            Self::InvalidManifest(_) => ErrorCode::InvalidManifest,
        }
    }

    pub(crate) fn from_json(err: &serde_json::Error) -> Self {
        Self::Malformed {
            line: err.line(),
            column: err.column(),
        }
    }
}
