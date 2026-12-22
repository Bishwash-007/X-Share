//! Receiving side of one transfer.

use std::future::Future;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::CancellationToken;
use xshare_protocol::message::{
    ManifestEntry, MessageBody, RejectReason, Sha256Digest, TransferRef, TransferReject,
    TransferRequest,
};
use xshare_protocol::{ErrorCode, SessionId, TransferId};
use xshare_storage::{PartialFile, ReceiveRoot};
use xshare_transport::{DEFAULT_IDLE_TIMEOUT, FrameReader, FrameWriter, Incoming};

use crate::session::{
    abort, abort_before_session, cancellable, from_storage, from_transport, handshake_accept,
    local, recv_body, send_body, unexpected,
};
use crate::state::{Direction, TransferState};
use crate::{LocalPeer, PeerInfo, Tracker, TransferConfig, TransferError};

/// One file in an incoming offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedFile {
    /// Validated relative path proposed by the sender.
    pub relative_path: String,
    /// Declared size in bytes.
    pub size: u64,
}

/// What the receiving user is asked to approve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingOffer {
    /// The proposed transfer.
    pub transfer_id: TransferId,
    /// What the sender claims about itself (untrusted, unauthenticated).
    pub peer: PeerInfo,
    /// Offered files.
    pub files: Vec<OfferedFile>,
    /// Declared total size.
    pub total_bytes: u64,
}

/// The receiving user's decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Accept and receive the files into the `destination` given to
    /// [`receive`].
    Accept,
    /// Accept and receive into this existing directory instead (the
    /// destination is chosen when accepting, `docs/RUST_CORE_API.md` §4).
    AcceptInto(PathBuf),
    /// Reject with a reason.
    Reject(RejectReason),
    /// Refuse because the sender is not paired: replies `PAIRING_REQUIRED`.
    RequirePairing,
}

/// A received, verified, finalized file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    /// Path offered by the sender.
    pub relative_path: String,
    /// Where it was saved (may differ by an auto-rename suffix).
    pub path: PathBuf,
    /// Size in bytes.
    pub size: u64,
}

/// Result of a successful receive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiveOutcome {
    /// The transfer's identifier.
    pub transfer_id: TransferId,
    /// What the sender claimed about itself (untrusted).
    pub peer: PeerInfo,
    /// Saved files, in manifest order.
    pub files: Vec<SavedFile>,
    /// Total bytes received.
    pub bytes: u64,
}

/// Receives one transfer into `destination` (an existing directory).
///
/// `decide` is always called before any file data is accepted; there is no
/// implicit auto-accept. Succeeds only after every file is verified and
/// finalized. Rejection returns `REJECTED_BY_RECEIVER` (origin `Local`).
///
/// The `tracker` (incoming) records every state change, progress, and the
/// final outcome; with a registry tracker, `decide` can be
/// `|_| tracker.user_decision()` to take the answer from
/// [`crate::TransferRegistry::respond`].
pub async fn receive<R, W, F, Fut>(
    reader: FrameReader<R>,
    writer: FrameWriter<W>,
    local_peer: &LocalPeer,
    destination: &Path,
    config: TransferConfig,
    decide: F,
    tracker: &Tracker,
) -> Result<ReceiveOutcome, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(IncomingOffer) -> Fut,
    Fut: Future<Output = Decision>,
{
    receive_tracked(
        reader,
        writer,
        local_peer,
        destination,
        config,
        decide,
        tracker,
        None,
    )
    .await
}

/// A handshake and `TRANSFER_REQUEST` that were already read by
/// [`crate::accept_inbound`].
pub(crate) struct PreRead {
    pub(crate) session_id: SessionId,
    pub(crate) peer: PeerInfo,
    pub(crate) request: TransferRequest,
}

/// [`receive`], optionally continuing after `pre`; settles the tracker's
/// terminal state.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn receive_tracked<R, W, F, Fut>(
    reader: FrameReader<R>,
    writer: FrameWriter<W>,
    local_peer: &LocalPeer,
    destination: &Path,
    config: TransferConfig,
    decide: F,
    tracker: &Tracker,
    pre: Option<PreRead>,
) -> Result<ReceiveOutcome, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(IncomingOffer) -> Fut,
    Fut: Future<Output = Decision>,
{
    let result = receive_outer(
        reader,
        writer,
        local_peer,
        destination,
        config,
        decide,
        tracker,
        pre,
    )
    .await;
    match &result {
        Ok(_) => {
            let done = tracker.transition(TransferState::Completed);
            debug_assert!(done.is_ok(), "{done:?}");
        }
        Err(e) => tracker.settle_error(e),
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn receive_outer<R, W, F, Fut>(
    mut reader: FrameReader<R>,
    mut writer: FrameWriter<W>,
    local_peer: &LocalPeer,
    destination: &Path,
    config: TransferConfig,
    decide: F,
    tracker: &Tracker,
    pre: Option<PreRead>,
) -> Result<ReceiveOutcome, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(IncomingOffer) -> Fut,
    Fut: Future<Output = Decision>,
{
    if tracker.direction() != Direction::Receive {
        return Err(local(
            ErrorCode::InternalError,
            "receive needs an incoming tracker",
        ));
    }
    let cancel = tracker.cancel_token();
    let mut session = pre.as_ref().map(|p| p.session_id);
    let mut transfer = None;
    let result = run(
        &mut reader,
        &mut writer,
        local_peer,
        destination,
        config,
        decide,
        tracker,
        &cancel,
        &mut session,
        &mut transfer,
        pre,
    )
    .await;
    match (result, session) {
        (Ok(outcome), _) => Ok(outcome),
        (Err(e), Some(session_id)) => {
            let e = abort(&mut writer, session_id, transfer, e).await;
            drain(&mut reader).await;
            Err(e)
        }
        (Err(e), None) => {
            let e = abort_before_session(&mut writer, e).await;
            drain(&mut reader).await;
            Err(e)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run<R, W, F, Fut>(
    reader: &mut FrameReader<R>,
    writer: &mut FrameWriter<W>,
    local_peer: &LocalPeer,
    destination: &Path,
    config: TransferConfig,
    decide: F,
    tracker: &Tracker,
    cancel: &CancellationToken,
    session_out: &mut Option<SessionId>,
    transfer_out: &mut Option<TransferId>,
    pre: Option<PreRead>,
) -> Result<ReceiveOutcome, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(IncomingOffer) -> Fut,
    Fut: Future<Output = Decision>,
{
    let (session_id, peer, request) = match pre {
        Some(p) => (p.session_id, p.peer, p.request),
        None => {
            let (session_id, peer) = cancellable(
                cancel,
                handshake_accept(
                    reader,
                    writer,
                    local_peer,
                    config.peer_device_id.as_deref(),
                    session_out,
                ),
            )
            .await?;
            let request = match cancellable(
                cancel,
                recv_body(reader, session_id, Some(DEFAULT_IDLE_TIMEOUT)),
            )
            .await?
            {
                MessageBody::TransferRequest(r) => r,
                other => return Err(unexpected(other, "TRANSFER_REQUEST")),
            };
            (session_id, peer, request)
        }
    };
    let transfer_id = request.transfer_id;
    *transfer_out = Some(transfer_id);
    let files: Vec<OfferedFile> = request
        .entries
        .iter()
        .map(|e| OfferedFile {
            relative_path: e.relative_path.clone(),
            size: e.size,
        })
        .collect();
    if tracker
        .bind_incoming(transfer_id, &peer, files.clone(), request.total_size)
        .is_err()
    {
        send_body(
            writer,
            session_id,
            MessageBody::TransferReject(TransferReject {
                transfer_id,
                reason: RejectReason::Busy,
            }),
        )
        .await?;
        let _ = writer.shutdown().await;
        return Err(local(
            ErrorCode::RejectedByReceiver,
            "too many pending or active transfers",
        ));
    }
    tracker.transition(TransferState::AwaitingUser)?;

    let offer = IncomingOffer {
        transfer_id,
        peer: peer.clone(),
        files,
        total_bytes: request.total_size,
    };
    // Wait for the user, while still noticing a sender cancellation.
    let decision = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(local(ErrorCode::Cancelled, "cancelled locally")),
        d = tokio::time::timeout(config.decision_timeout, decide(offer)) => match d {
            Ok(d) => d,
            Err(_) => return Err(local(ErrorCode::RequestExpired, "no decision in time")),
        },
        m = recv_body(reader, session_id, None) => {
            return Err(match m {
                Ok(body) => unexpected(body, "no message while awaiting the user's decision"),
                Err(e) => e,
            });
        }
    };
    let destination = match decision {
        Decision::Accept => destination.to_path_buf(),
        Decision::AcceptInto(path) => path,
        Decision::RequirePairing => {
            send_body(
                writer,
                session_id,
                MessageBody::PairingRequired(TransferRef { transfer_id }),
            )
            .await?;
            let _ = writer.shutdown().await;
            return Err(local(
                ErrorCode::PairingRequired,
                "sender is not a paired device",
            ));
        }
        Decision::Reject(reason) => {
            send_body(
                writer,
                session_id,
                MessageBody::TransferReject(TransferReject {
                    transfer_id,
                    reason,
                }),
            )
            .await?;
            let _ = writer.shutdown().await;
            return Err(local(ErrorCode::RejectedByReceiver, "rejected by the user"));
        }
    };
    tracker.transition(TransferState::Accepted)?;
    send_body(
        writer,
        session_id,
        MessageBody::TransferAccept(TransferRef { transfer_id }),
    )
    .await?;
    tracker.transition(TransferState::PreparingStorage)?;
    // Spec: `PreparingStorage --> Failed` on permission / space errors. The
    // sender learns why through the abort's ERROR message.
    let mut root = ReceiveRoot::open(&destination)
        .await
        .map_err(from_storage)?;
    // PROTOCOL.md §6: confirm available space where possible, before any byte
    // arrives. A disk that fills up later is still caught by the write.
    root.ensure_space(request.total_size)
        .map_err(from_storage)?;
    match cancellable(
        cancel,
        recv_body(reader, session_id, Some(DEFAULT_IDLE_TIMEOUT)),
    )
    .await?
    {
        MessageBody::TransferStart(r) if r.transfer_id == transfer_id => {}
        other => return Err(unexpected(other, "TRANSFER_START")),
    }
    tracker.transition(TransferState::Receiving)?;
    let result = receive_files(reader, &mut root, session_id, &request, tracker, cancel).await;
    let files = match result {
        Ok(files) => files,
        Err(e) => {
            root.remove_empty_created_dirs().await;
            return Err(e);
        }
    };
    // Files are verified and finalized: the transfer is complete for this side
    // even if the confirmation cannot be delivered.
    let _ = send_body(
        writer,
        session_id,
        MessageBody::TransferComplete(TransferRef { transfer_id }),
    )
    .await;
    let _ = writer.shutdown().await;
    Ok(ReceiveOutcome {
        transfer_id,
        peer,
        files,
        bytes: request.total_size,
    })
}

async fn receive_files<R: AsyncRead + Unpin>(
    reader: &mut FrameReader<R>,
    root: &mut ReceiveRoot,
    session_id: SessionId,
    request: &TransferRequest,
    tracker: &Tracker,
    cancel: &CancellationToken,
) -> Result<Vec<SavedFile>, TransferError> {
    let transfer_id = request.transfer_id;
    let mut verified: Vec<(PartialFile, &ManifestEntry)> =
        Vec::with_capacity(request.entries.len());
    let mut done = 0u64;
    for entry in &request.entries {
        match cancellable(
            cancel,
            recv_body(reader, session_id, Some(DEFAULT_IDLE_TIMEOUT)),
        )
        .await?
        {
            MessageBody::FileBegin(b)
                if b.transfer_id == transfer_id && b.file_id == entry.file_id => {}
            other => return Err(unexpected(other, "FILE_BEGIN for the next manifest entry")),
        }
        let mut part = root
            .create_partial(&entry.relative_path, &entry.file_id.to_string())
            .await
            .map_err(from_storage)?;
        let mut hasher = Sha256::new();
        loop {
            let incoming = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(local(ErrorCode::Cancelled, "cancelled locally")),
                r = reader.next() => r.map_err(from_transport)?,
            };
            match incoming {
                Incoming::Data(chunk) => {
                    let len = chunk.len() as u64;
                    if part.written() + len > entry.size {
                        return Err(local(
                            ErrorCode::IntegrityMismatch,
                            "more data than declared",
                        ));
                    }
                    hasher.update(&chunk);
                    part.write_chunk(&chunk).await.map_err(from_storage)?;
                    done += len;
                    tracker.update_progress(|p| p.bytes_done = done);
                }
                Incoming::Message(env) if env.session_id != session_id => {
                    return Err(local(ErrorCode::MalformedMessage, "sessionId mismatch"));
                }
                Incoming::Message(env) => match env.body {
                    MessageBody::FileEnd(end)
                        if end.transfer_id == transfer_id && end.file_id == entry.file_id =>
                    {
                        if verified.len() + 1 == request.entries.len() {
                            // All data received; checking the last file.
                            tracker.transition(TransferState::Verifying)?;
                        }
                        let digest = Sha256Digest(hasher.finalize().into());
                        let sizes_match = end.size == entry.size && part.written() == entry.size;
                        let digest_ok =
                            end.sha256 == digest && entry.sha256.is_none_or(|d| d == digest);
                        if !sizes_match || !digest_ok {
                            return Err(local(
                                ErrorCode::IntegrityMismatch,
                                "file failed verification",
                            ));
                        }
                        part.complete().await.map_err(from_storage)?;
                        verified.push((part, entry));
                        let files_done = u32::try_from(verified.len()).unwrap_or(u32::MAX);
                        tracker.update_progress(|p| p.files_done = files_done);
                        break;
                    }
                    other => return Err(unexpected(other, "file data or FILE_END")),
                },
            }
        }
    }
    if request.entries.is_empty() {
        tracker.transition(TransferState::Verifying)?;
    }
    tracker.transition(TransferState::Finalizing)?;
    // Finalize only after every file verified. A finalization failure leaves
    // already-finalized (complete, verified) files in place and deletes the rest.
    let mut saved = Vec::with_capacity(verified.len());
    for (part, entry) in verified {
        let path = part.finalize().await.map_err(from_storage)?;
        saved.push(SavedFile {
            relative_path: entry.relative_path.clone(),
            path,
            size: entry.size,
        });
    }
    Ok(saved)
}

/// Upper bound on [`drain`].
const DRAIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// After aborting, discard what the sender still has in flight until it
/// closes (bounded by [`DRAIN_TIMEOUT`]). Closing a socket with unread data
/// makes the OS reset the connection, which can destroy our
/// `TRANSFER_CANCEL`/`TRANSFER_ERROR` before the sender reads it.
async fn drain<R: AsyncRead + Unpin>(reader: &mut FrameReader<R>) {
    let deadline = tokio::time::Instant::now() + DRAIN_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() || reader.next_within(Some(left)).await.is_err() {
            break;
        }
    }
}
