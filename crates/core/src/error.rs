//! Error model (`docs/RUST_CORE_API.md` §7).

use serde::{Deserialize, Serialize};
use xshare_transfer::{ErrorCode, TransferError};

/// Stable, machine-readable error category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CoreErrorCode {
    /// Bad argument or a command that does not apply in the current state.
    InvalidInput,
    /// The OS or user denied access.
    PermissionDenied,
    /// The device is not reachable or not known.
    DeviceUnavailable,
    /// No common protocol version / required feature.
    ProtocolMismatch,
    /// The device's key does not match (possible impersonation).
    AuthenticationFailed,
    /// The receiver requires pairing, or sending to an unpaired device was not
    /// allowed by the caller.
    PairingRequired,
    /// Pairing did not complete.
    PairingFailed,
    /// Could not connect.
    ConnectionFailed,
    /// The receiver declined.
    TransferRejected,
    /// Cancelled.
    TransferCancelled,
    /// The destination or source cannot be used.
    StorageUnavailable,
    /// Not enough space.
    InsufficientSpace,
    /// Data failed verification.
    IntegrityFailure,
    /// A limit was reached (active transfers, pending requests, sizes).
    ResourceLimit,
    /// Not available on this platform or not implemented yet.
    UnsupportedPlatformFeature,
    /// A bug or unexpected condition.
    Internal,
}

/// A command error: stable code plus a safe message. Never contains secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{code:?}: {message}")]
pub struct CoreError {
    /// Category.
    pub code: CoreErrorCode,
    /// Explanation for logs and UI.
    pub message: String,
}

impl CoreError {
    /// Builds an error.
    pub fn new(code: CoreErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new(CoreErrorCode::InvalidInput, message)
    }

    pub(crate) fn internal(message: impl std::fmt::Display) -> Self {
        Self::new(CoreErrorCode::Internal, message.to_string())
    }
}

/// Maps a protocol error code to the API category.
pub(crate) fn category(code: ErrorCode) -> CoreErrorCode {
    use CoreErrorCode as C;
    match code {
        ErrorCode::UnsupportedVersion | ErrorCode::UnsupportedFeature => C::ProtocolMismatch,
        ErrorCode::AuthenticationFailed => C::AuthenticationFailed,
        ErrorCode::PairingRequired => C::PairingRequired,
        ErrorCode::RejectedByReceiver | ErrorCode::RequestExpired => C::TransferRejected,
        ErrorCode::Cancelled => C::TransferCancelled,
        ErrorCode::ConnectionLost | ErrorCode::Timeout => C::ConnectionFailed,
        ErrorCode::InsufficientSpace => C::InsufficientSpace,
        ErrorCode::PermissionDenied => C::PermissionDenied,
        ErrorCode::PathUnsafe | ErrorCode::SourceChanged => C::StorageUnavailable,
        ErrorCode::IntegrityMismatch => C::IntegrityFailure,
        ErrorCode::InvalidManifest => C::InvalidInput,
        ErrorCode::LimitExceeded | ErrorCode::MessageTooLarge => C::ResourceLimit,
        _ => C::Internal,
    }
}

impl From<TransferError> for CoreError {
    fn from(e: TransferError) -> Self {
        Self::new(category(e.code), e.to_string())
    }
}

impl From<xshare_identity::IdentityError> for CoreError {
    fn from(e: xshare_identity::IdentityError) -> Self {
        Self::internal(e)
    }
}

/// The wire spelling of a protocol error code (`REJECTED_BY_RECEIVER`).
pub(crate) fn wire_code(code: ErrorCode) -> String {
    match serde_json::to_value(code) {
        Ok(serde_json::Value::String(s)) => s,
        _ => format!("{code:?}"),
    }
}
