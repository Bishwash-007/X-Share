//! Helpers shared by sender and receiver: envelopes, error mapping, handshake.

use std::future::Future;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use xshare_protocol::message::{
    Capabilities, Hello, MessageBody, TransferError as TransferErrorMsg, TransferRef,
};
use xshare_protocol::{
    Envelope, ErrorCode, MessageId, ProtocolVersion, SessionId, TransferId, negotiate,
};
use xshare_storage::{StorageError, StorageErrorKind};
use xshare_transport::{FrameReader, FrameWriter, Incoming, TransportError};

use crate::{LocalPeer, Origin, PeerInfo, TransferError};

/// Time allowed for best-effort notifications sent while aborting.
const ABORT_SEND_TIMEOUT: Duration = Duration::from_secs(2);

/// Features this implementation supports (none are registered yet).
const LOCAL_FEATURES: &[&str] = &[];

pub(crate) fn random_uuid() -> Uuid {
    Uuid::new_v4()
}

pub(crate) fn new_session_id() -> SessionId {
    SessionId::from_uuid(random_uuid()).expect("v4 UUIDs are never nil")
}

pub(crate) fn new_transfer_id() -> TransferId {
    TransferId::from_uuid(random_uuid()).expect("v4 UUIDs are never nil")
}

pub(crate) fn envelope(session_id: SessionId, body: MessageBody) -> Envelope {
    Envelope {
        message_id: MessageId::from_uuid(random_uuid()).expect("v4 UUIDs are never nil"),
        session_id,
        body,
    }
}

pub(crate) fn local(code: ErrorCode, detail: impl Into<String>) -> TransferError {
    TransferError {
        code,
        origin: Origin::Local,
        detail: detail.into(),
    }
}

pub(crate) fn from_transport(err: TransportError) -> TransferError {
    let code = match &err {
        TransportError::Protocol(p) => p.code(),
        TransportError::Io(_) | TransportError::Closed => ErrorCode::ConnectionLost,
        TransportError::Timeout(_) => ErrorCode::Timeout,
        TransportError::PlaintextNotAllowed => ErrorCode::PermissionDenied,
        TransportError::Tls(_) => ErrorCode::AuthenticationFailed,
    };
    local(code, err.to_string())
}

pub(crate) fn from_storage(err: StorageError) -> TransferError {
    let code = match err.kind {
        StorageErrorKind::InsufficientSpace => ErrorCode::InsufficientSpace,
        StorageErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
        StorageErrorKind::UnsafePath => ErrorCode::PathUnsafe,
        StorageErrorKind::InvalidDestination
        | StorageErrorKind::NameConflict
        | StorageErrorKind::Io => ErrorCode::InternalError,
    };
    local(code, err.to_string())
}

/// Maps a message that is not the one we expected: peer-reported errors and
/// cancellations pass through; anything else is a protocol violation.
pub(crate) fn unexpected(body: MessageBody, expected: &str) -> TransferError {
    match body {
        MessageBody::TransferError(e) => TransferError {
            code: e.code,
            origin: Origin::Peer,
            detail: e.message.unwrap_or_else(|| "peer reported an error".into()),
        },
        MessageBody::TransferCancel(_) => TransferError {
            code: ErrorCode::Cancelled,
            origin: Origin::Peer,
            detail: "cancelled by peer".into(),
        },
        other => local(
            ErrorCode::MalformedMessage,
            format!("expected {expected}, got {}", other.message_type().as_str()),
        ),
    }
}

/// Runs `fut` unless `cancel` fires first.
pub(crate) async fn cancellable<T>(
    cancel: &CancellationToken,
    fut: impl Future<Output = Result<T, TransferError>>,
) -> Result<T, TransferError> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(local(ErrorCode::Cancelled, "cancelled locally")),
        r = fut => r,
    }
}

/// Reads the next control message of this session. Data frames are violations.
pub(crate) async fn recv_body<R: AsyncRead + Unpin>(
    reader: &mut FrameReader<R>,
    session_id: SessionId,
    per_read: Option<Duration>,
) -> Result<MessageBody, TransferError> {
    match reader.next_within(per_read).await.map_err(from_transport)? {
        Incoming::Message(env) if env.session_id == session_id => Ok(env.body),
        Incoming::Message(_) => Err(local(ErrorCode::MalformedMessage, "sessionId mismatch")),
        Incoming::Data(_) => Err(local(ErrorCode::MalformedMessage, "unexpected data frame")),
    }
}

pub(crate) async fn send_body<W: AsyncWrite + Unpin>(
    writer: &mut FrameWriter<W>,
    session_id: SessionId,
    body: MessageBody,
) -> Result<(), TransferError> {
    writer
        .send_message(&envelope(session_id, body))
        .await
        .map_err(from_transport)
}

/// Tells the peer why we are stopping (best-effort), closes our side, and
/// returns `err`. Peer-originated failures are not echoed back.
/// Like [`abort`], for a failure before the peer's session ID is known (its
/// first message could not be decoded, e.g. a newer major version).
/// PROTOCOL.md §10.4 still requires a reply, so it goes out under a fresh
/// session ID. A dead, silent or cancelled connection gets nothing.
pub(crate) async fn abort_before_session<W: AsyncWrite + Unpin>(
    writer: &mut FrameWriter<W>,
    err: TransferError,
) -> TransferError {
    let silent = matches!(
        err.code,
        ErrorCode::ConnectionLost | ErrorCode::Timeout | ErrorCode::Cancelled
    );
    if err.origin == Origin::Local && !silent {
        abort(writer, new_session_id(), None, err).await
    } else {
        err
    }
}

pub(crate) async fn abort<W: AsyncWrite + Unpin>(
    writer: &mut FrameWriter<W>,
    session_id: SessionId,
    transfer_id: Option<TransferId>,
    err: TransferError,
) -> TransferError {
    let notify = match (err.origin, err.code, transfer_id) {
        // Already told the peer (TRANSFER_REJECT / PAIRING_REQUIRED / PAIRING_RESULT).
        (Origin::Peer, _, _)
        | (_, ErrorCode::RejectedByReceiver | ErrorCode::PairingRequired, _) => None,
        (Origin::Local, ErrorCode::Cancelled, Some(transfer_id)) => {
            Some(MessageBody::TransferCancel(TransferRef { transfer_id }))
        }
        (Origin::Local, code, transfer_id) => Some(MessageBody::TransferError(TransferErrorMsg {
            transfer_id,
            code,
            message: None,
        })),
    };
    if let Some(body) = notify {
        let _ = tokio::time::timeout(ABORT_SEND_TIMEOUT, send_body(writer, session_id, body)).await;
    }
    let _ = tokio::time::timeout(ABORT_SEND_TIMEOUT, writer.shutdown()).await;
    err
}

fn hello(local: &LocalPeer) -> MessageBody {
    MessageBody::Hello(Hello {
        device_id: local.device_id.clone(),
        display_name: local.display_name.clone(),
        platform: local.platform,
        app_version: local.app_version.clone(),
        supported_versions: vec![ProtocolVersion::CURRENT],
    })
}

fn peer_info(h: Hello) -> PeerInfo {
    PeerInfo {
        device_id: h.device_id,
        display_name: h.display_name,
        platform: h.platform,
        app_version: h.app_version,
    }
}

fn capabilities(protocol: ProtocolVersion) -> MessageBody {
    MessageBody::Capabilities(Capabilities {
        protocol,
        features: Vec::new(),
        required: Vec::new(),
    })
}

fn check_required(c: &Capabilities) -> Result<(), TransferError> {
    let unmet = c.unmet_required(LOCAL_FEATURES);
    if unmet.is_empty() {
        Ok(())
    } else {
        Err(local(
            ErrorCode::UnsupportedFeature,
            format!("peer requires {unmet:?}"),
        ))
    }
}

/// Fails unless the claimed device ID equals the one proven by the transport.
fn check_binding(claimed: &str, proven: Option<&str>) -> Result<(), TransferError> {
    match proven {
        Some(id) if id != claimed => Err(local(
            ErrorCode::AuthenticationFailed,
            "HELLO device id does not match the TLS-authenticated key",
        )),
        _ => Ok(()),
    }
}

/// Connecting side: HELLO →, ← HELLO, CAPABILITIES →, ← CAPABILITIES.
pub(crate) async fn handshake_connect<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    reader: &mut FrameReader<R>,
    writer: &mut FrameWriter<W>,
    local_peer: &LocalPeer,
    proven_peer_id: Option<&str>,
    session_id: SessionId,
) -> Result<PeerInfo, TransferError> {
    send_body(writer, session_id, hello(local_peer)).await?;
    let peer_hello = match recv_body(
        reader,
        session_id,
        Some(xshare_transport::DEFAULT_IDLE_TIMEOUT),
    )
    .await?
    {
        MessageBody::Hello(h) => h,
        other => return Err(unexpected(other, "HELLO")),
    };
    check_binding(&peer_hello.device_id, proven_peer_id)?;
    let version = negotiate(&[ProtocolVersion::CURRENT], &peer_hello.supported_versions)
        .ok_or_else(|| local(ErrorCode::UnsupportedVersion, "no common protocol version"))?;
    send_body(writer, session_id, capabilities(version)).await?;
    match recv_body(
        reader,
        session_id,
        Some(xshare_transport::DEFAULT_IDLE_TIMEOUT),
    )
    .await?
    {
        MessageBody::Capabilities(c) if c.protocol == version => check_required(&c)?,
        MessageBody::Capabilities(_) => {
            return Err(local(
                ErrorCode::MalformedMessage,
                "peer selected a different version",
            ));
        }
        other => return Err(unexpected(other, "CAPABILITIES")),
    }
    Ok(peer_info(peer_hello))
}

/// Accepting side: ← HELLO (defines the session), HELLO →, ← CAPABILITIES,
/// CAPABILITIES →. Returns the session id even when the handshake fails
/// after it is known, so the caller can report the error to the peer.
pub(crate) async fn handshake_accept<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    reader: &mut FrameReader<R>,
    writer: &mut FrameWriter<W>,
    local_peer: &LocalPeer,
    proven_peer_id: Option<&str>,
    session_out: &mut Option<SessionId>,
) -> Result<(SessionId, PeerInfo), TransferError> {
    let first = reader.next().await.map_err(from_transport)?;
    let (session_id, peer_hello) = match first {
        Incoming::Message(Envelope {
            session_id,
            body: MessageBody::Hello(h),
            ..
        }) => (session_id, h),
        _ => return Err(local(ErrorCode::MalformedMessage, "expected HELLO")),
    };
    *session_out = Some(session_id);
    check_binding(&peer_hello.device_id, proven_peer_id)?;
    send_body(writer, session_id, hello(local_peer)).await?;
    let expected = negotiate(&[ProtocolVersion::CURRENT], &peer_hello.supported_versions)
        .ok_or_else(|| local(ErrorCode::UnsupportedVersion, "no common protocol version"))?;
    match recv_body(
        reader,
        session_id,
        Some(xshare_transport::DEFAULT_IDLE_TIMEOUT),
    )
    .await?
    {
        MessageBody::Capabilities(c) if c.protocol == expected => check_required(&c)?,
        MessageBody::Capabilities(_) => {
            return Err(local(
                ErrorCode::UnsupportedVersion,
                "peer selected an unexpected version",
            ));
        }
        other => return Err(unexpected(other, "CAPABILITIES")),
    }
    send_body(writer, session_id, capabilities(expected)).await?;
    Ok((session_id, peer_info(peer_hello)))
}
