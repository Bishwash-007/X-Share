//! Bilateral numeric-comparison pairing (`docs/PROTOCOL.md` §10.8, ADR-006).
//!
//! ```text
//! initiator                                  responder
//!   HELLO / CAPABILITIES handshake (identity-bound to the TLS keys)
//!   PAIRING_CHALLENGE {method}  ─────────▶
//!        both users compare the 6-digit code derived from the TLS exporter
//!   PAIRING_RESULT {accepted}   ◀────────▶   PAIRING_RESULT {accepted}
//! ```
//!
//! Each side sends exactly one `PAIRING_RESULT`, as soon as its user decides.
//! A side's outcome is [`PairingOutcome::Paired`] only if **both** results are
//! `accepted: true`; only then may the caller pin the peer key. An early
//! refusal from the peer ends the session immediately.
//!
//! This module never sees keys or secrets: the caller derives the code from
//! the TLS session (`xshare-identity::pairing`) and passes it in.

use std::future::Future;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::CancellationToken;
use xshare_protocol::message::{MessageBody, PairingChallenge, PairingMethod, PairingResult};
use xshare_protocol::{ErrorCode, SessionId};
use xshare_transport::{DEFAULT_IDLE_TIMEOUT, FrameReader, FrameWriter};

use crate::session::{
    abort, cancellable, handshake_accept, handshake_connect, local, new_session_id, recv_body,
    send_body, unexpected,
};
use crate::{LocalPeer, Origin, PeerInfo, TransferConfig, TransferError};

/// Extra time we wait for the peer's result after our user decided.
const RESULT_GRACE: Duration = Duration::from_secs(15);

/// What the user is asked to confirm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingPrompt {
    /// The peer (device ID bound to its TLS key when the config sets it).
    pub peer: PeerInfo,
    /// The 6-digit code both screens must show.
    pub code: String,
}

/// How a pairing session ended without a protocol error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingOutcome {
    /// Both users confirmed. The caller may now pin the peer key.
    Paired(PeerInfo),
    /// A user declined (or the codes did not match). Nothing may be pinned.
    Declined {
        /// Which side declined.
        by: Origin,
    },
}

/// Starts pairing over an established connection (the connecting side).
pub async fn pair_initiate<R, W, F, Fut>(
    mut reader: FrameReader<R>,
    mut writer: FrameWriter<W>,
    local_peer: &LocalPeer,
    config: &TransferConfig,
    code: &str,
    confirm: F,
    cancel: CancellationToken,
) -> Result<PairingOutcome, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(PairingPrompt) -> Fut,
    Fut: Future<Output = bool>,
{
    let session_id = new_session_id();
    let run = async {
        let peer = cancellable(
            &cancel,
            handshake_connect(
                &mut reader,
                &mut writer,
                local_peer,
                config.peer_device_id.as_deref(),
                session_id,
            ),
        )
        .await?;
        let challenge = MessageBody::PairingChallenge(PairingChallenge {
            method: PairingMethod::NumericComparisonV1,
        });
        send_body(&mut writer, session_id, challenge).await?;
        exchange(
            &mut reader,
            &mut writer,
            session_id,
            peer,
            config,
            code,
            confirm,
            &cancel,
        )
        .await
    };
    finish(run.await, &mut writer, session_id).await
}

/// Answers a pairing request on an accepted connection (the listening side).
pub async fn pair_respond<R, W, F, Fut>(
    reader: FrameReader<R>,
    writer: FrameWriter<W>,
    local_peer: &LocalPeer,
    config: &TransferConfig,
    code: &str,
    confirm: F,
    cancel: CancellationToken,
) -> Result<PairingOutcome, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(PairingPrompt) -> Fut,
    Fut: Future<Output = bool>,
{
    respond_inner(
        reader, writer, local_peer, config, code, confirm, cancel, None,
    )
    .await
}

/// [`pair_respond`], optionally continuing after a handshake and
/// `PAIRING_CHALLENGE` that [`crate::accept_inbound`] already read.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn respond_inner<R, W, F, Fut>(
    mut reader: FrameReader<R>,
    mut writer: FrameWriter<W>,
    local_peer: &LocalPeer,
    config: &TransferConfig,
    code: &str,
    confirm: F,
    cancel: CancellationToken,
    pre: Option<(SessionId, PeerInfo)>,
) -> Result<PairingOutcome, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(PairingPrompt) -> Fut,
    Fut: Future<Output = bool>,
{
    let mut session = pre.as_ref().map(|(s, _)| *s);
    let run = async {
        if let Some((session_id, peer)) = pre {
            return exchange(
                &mut reader,
                &mut writer,
                session_id,
                peer,
                config,
                code,
                confirm,
                &cancel,
            )
            .await;
        }
        let (session_id, peer) = cancellable(
            &cancel,
            handshake_accept(
                &mut reader,
                &mut writer,
                local_peer,
                config.peer_device_id.as_deref(),
                &mut session,
            ),
        )
        .await?;
        match cancellable(
            &cancel,
            recv_body(&mut reader, session_id, Some(DEFAULT_IDLE_TIMEOUT)),
        )
        .await?
        {
            MessageBody::PairingChallenge(c) if c.method == PairingMethod::NumericComparisonV1 => {}
            MessageBody::PairingChallenge(_) => {
                return Err(local(
                    ErrorCode::UnsupportedFeature,
                    "unsupported pairing method",
                ));
            }
            other => return Err(unexpected(other, "PAIRING_CHALLENGE")),
        }
        exchange(
            &mut reader,
            &mut writer,
            session_id,
            peer,
            config,
            code,
            confirm,
            &cancel,
        )
        .await
    };
    let result = run.await;
    match session {
        Some(session_id) => finish(result, &mut writer, session_id).await,
        None => result,
    }
}

async fn finish<W: AsyncWrite + Unpin>(
    result: Result<PairingOutcome, TransferError>,
    writer: &mut FrameWriter<W>,
    session_id: SessionId,
) -> Result<PairingOutcome, TransferError> {
    match result {
        Ok(outcome) => {
            let _ = writer.shutdown().await;
            Ok(outcome)
        }
        Err(e) => Err(abort(writer, session_id, None, e).await),
    }
}

/// Prompts the local user while watching for the peer's result, then sends
/// ours and settles the outcome.
#[allow(clippy::too_many_arguments)]
async fn exchange<R, W, F, Fut>(
    reader: &mut FrameReader<R>,
    writer: &mut FrameWriter<W>,
    session_id: SessionId,
    peer: PeerInfo,
    config: &TransferConfig,
    code: &str,
    confirm: F,
    cancel: &CancellationToken,
) -> Result<PairingOutcome, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(PairingPrompt) -> Fut,
    Fut: Future<Output = bool>,
{
    let prompt = PairingPrompt {
        peer: peer.clone(),
        code: code.to_owned(),
    };
    let decision = tokio::time::timeout(config.decision_timeout, confirm(prompt));
    tokio::pin!(decision);
    let mut peer_accepted = false;
    let mine = loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => {
                return Err(local(ErrorCode::Cancelled, "cancelled locally"));
            }
            d = &mut decision => match d {
                Ok(accepted) => break accepted,
                Err(_) => return Err(local(ErrorCode::RequestExpired, "no pairing decision in time")),
            },
            m = recv_body(reader, session_id, None), if !peer_accepted => match m? {
                MessageBody::PairingResult(PairingResult { accepted: true }) => peer_accepted = true,
                MessageBody::PairingResult(PairingResult { accepted: false }) => {
                    return Ok(PairingOutcome::Declined { by: Origin::Peer });
                }
                other => return Err(unexpected(other, "PAIRING_RESULT")),
            },
        }
    };
    send_body(
        writer,
        session_id,
        MessageBody::PairingResult(PairingResult { accepted: mine }),
    )
    .await?;
    if !mine {
        return Ok(PairingOutcome::Declined { by: Origin::Local });
    }
    if !peer_accepted {
        let wait = Some(config.decision_timeout + RESULT_GRACE);
        match cancellable(cancel, recv_body(reader, session_id, wait)).await? {
            MessageBody::PairingResult(PairingResult { accepted: true }) => {}
            MessageBody::PairingResult(PairingResult { accepted: false }) => {
                return Ok(PairingOutcome::Declined { by: Origin::Peer });
            }
            other => return Err(unexpected(other, "PAIRING_RESULT")),
        }
    }
    Ok(PairingOutcome::Paired(peer))
}
