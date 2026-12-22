//! # xshare-transport
//!
//! Connections between XShare peers (see `docs/SYSTEM_DESIGN.md`, `docs/SECURITY.md`).
//!
//! ## Provides (T-003)
//! - [`FrameReader`] / [`FrameWriter`]: async, bounded-memory framing of
//!   control messages and data chunks over any byte stream, with timeouts.
//! - [`tls`] (T-004): mutually authenticated TLS 1.3 connections. Each side
//!   presents its device key; the caller decides trust by pinning (ADR-006).
//! - [`tcp`]: plain-TCP helpers, **loopback only**, kept for tests and local
//!   benchmarks. Never used for real peers.
//!
//! ## Boundaries
//! - The only crate that opens network sockets for transfers. UI layers and
//!   platform adapters never open raw connections.
//! - TCP + TLS 1.3 is the MVP transport; QUIC requires an ADR.

mod framed;
pub mod tcp;
pub mod tls;

pub use framed::{FrameReader, FrameWriter, Incoming, framed};
pub use tcp::PlaintextPolicy;
pub use tls::{SecureConnection, TlsContext, TlsListener};

use std::time::Duration;

use xshare_protocol::ProtocolError;

/// Default time a peer may stay silent while we wait for its next frame, and
/// the longest a single write may block on a peer that is not reading.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// Default time allowed to establish a TCP connection.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Transport-level failure.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// The peer sent bytes that violate the protocol.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// An I/O error occurred.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    /// The peer closed the connection cleanly between frames.
    #[error("connection closed by peer")]
    Closed,
    /// The peer was idle, or did not read our writes, for too long.
    #[error("timed out after {0:?}")]
    Timeout(Duration),
    /// The address is not permitted for unencrypted connections.
    #[error("plaintext connections are limited to loopback addresses")]
    PlaintextNotAllowed,
    /// TLS configuration or handshake failure.
    #[error("tls: {0}")]
    Tls(String),
}
