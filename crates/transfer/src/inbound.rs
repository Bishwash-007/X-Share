//! One listener for both pairing and transfers (T-007).
//!
//! After the identity-bound handshake, the connecting side's first message
//! says what the session is for: `PAIRING_CHALLENGE` (pairing, §10.8) or
//! `TRANSFER_REQUEST` (a transfer, §10.7). [`accept_inbound`] reads it and
//! returns an [`Inbound`] that continues the right flow, so a device needs a
//! single listening socket.

use std::future::Future;
use std::path::Path;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::CancellationToken;
use xshare_protocol::message::{MessageBody, PairingMethod, TransferRequest};
use xshare_protocol::{ErrorCode, SessionId};
use xshare_transport::{DEFAULT_IDLE_TIMEOUT, FrameReader, FrameWriter};

use crate::pairing::respond_inner;
use crate::receive::{PreRead, receive_tracked};
use crate::session::{
    abort, abort_before_session, cancellable, handshake_accept, local, recv_body, unexpected,
};
use crate::{
    Decision, IncomingOffer, LocalPeer, PairingOutcome, PairingPrompt, PeerInfo, ReceiveOutcome,
    Tracker, TransferConfig, TransferError,
};

/// What an accepted session asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboundKind {
    /// The peer wants to pair.
    Pairing,
    /// The peer offers a transfer.
    Transfer,
}

enum First {
    Pairing,
    Transfer(Box<TransferRequest>),
}

/// An accepted session whose purpose is known.
pub struct Inbound<R, W> {
    reader: FrameReader<R>,
    writer: FrameWriter<W>,
    session_id: SessionId,
    peer: PeerInfo,
    first: First,
}

impl<R, W> std::fmt::Debug for Inbound<R, W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inbound")
            .field("kind", &self.kind())
            .field("peer", &self.peer)
            .finish_non_exhaustive()
    }
}

/// Performs the handshake and reads the first request.
pub async fn accept_inbound<R, W>(
    mut reader: FrameReader<R>,
    mut writer: FrameWriter<W>,
    local_peer: &LocalPeer,
    config: &TransferConfig,
    cancel: &CancellationToken,
) -> Result<Inbound<R, W>, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut session = None;
    let run = async {
        let (session_id, peer) = cancellable(
            cancel,
            handshake_accept(
                &mut reader,
                &mut writer,
                local_peer,
                config.peer_device_id.as_deref(),
                &mut session,
            ),
        )
        .await?;
        let first = match cancellable(
            cancel,
            recv_body(&mut reader, session_id, Some(DEFAULT_IDLE_TIMEOUT)),
        )
        .await?
        {
            MessageBody::TransferRequest(r) => First::Transfer(Box::new(r)),
            MessageBody::PairingChallenge(c) if c.method == PairingMethod::NumericComparisonV1 => {
                First::Pairing
            }
            MessageBody::PairingChallenge(_) => {
                return Err(local(
                    ErrorCode::UnsupportedFeature,
                    "unsupported pairing method",
                ));
            }
            other => {
                return Err(unexpected(other, "TRANSFER_REQUEST or PAIRING_CHALLENGE"));
            }
        };
        Ok((session_id, peer, first))
    };
    match run.await {
        Ok((session_id, peer, first)) => Ok(Inbound {
            reader,
            writer,
            session_id,
            peer,
            first,
        }),
        Err(e) => Err(match session {
            Some(session_id) => abort(&mut writer, session_id, None, e).await,
            None => abort_before_session(&mut writer, e).await,
        }),
    }
}

impl<R, W> Inbound<R, W> {
    /// What the peer asked for.
    pub fn kind(&self) -> InboundKind {
        match self.first {
            First::Pairing => InboundKind::Pairing,
            First::Transfer(_) => InboundKind::Transfer,
        }
    }

    /// The peer (its `device_id` is bound to the TLS key when the config's
    /// `peer_device_id` was set; other fields are its unverified claims).
    pub fn peer(&self) -> &PeerInfo {
        &self.peer
    }
}

impl<R, W> Inbound<R, W>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    /// Continues as the pairing responder ([`crate::pair_respond`]).
    pub async fn pair<F, Fut>(
        self,
        local_peer: &LocalPeer,
        config: &TransferConfig,
        code: &str,
        confirm: F,
        cancel: CancellationToken,
    ) -> Result<PairingOutcome, TransferError>
    where
        F: FnOnce(PairingPrompt) -> Fut,
        Fut: Future<Output = bool>,
    {
        if self.kind() != InboundKind::Pairing {
            return Err(local(ErrorCode::InternalError, "session is not a pairing"));
        }
        respond_inner(
            self.reader,
            self.writer,
            local_peer,
            config,
            code,
            confirm,
            cancel,
            Some((self.session_id, self.peer)),
        )
        .await
    }

    /// Continues as the receiver ([`crate::receive`]).
    pub async fn receive<F, Fut>(
        self,
        local_peer: &LocalPeer,
        destination: &Path,
        config: TransferConfig,
        decide: F,
        tracker: &Tracker,
    ) -> Result<ReceiveOutcome, TransferError>
    where
        F: FnOnce(IncomingOffer) -> Fut,
        Fut: Future<Output = Decision>,
    {
        let First::Transfer(request) = self.first else {
            return Err(local(ErrorCode::InternalError, "session is not a transfer"));
        };
        receive_tracked(
            self.reader,
            self.writer,
            local_peer,
            destination,
            config,
            decide,
            tracker,
            Some(PreRead {
                session_id: self.session_id,
                peer: self.peer,
                request: *request,
            }),
        )
        .await
    }
}
