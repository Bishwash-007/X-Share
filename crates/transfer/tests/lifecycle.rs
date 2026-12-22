//! T-006 acceptance: the engine drives the typed state machine through the
//! registry. Covers event sequences, registry approval, request expiry,
//! idempotent cancellation, limits, and connection loss (v1: no Interrupted).

mod common;

use std::sync::LazyLock;
use std::time::Duration;

use common::{peer, tcp_pair, write_file};
use tokio::sync::broadcast;
use xshare_transfer::LocalPeer;
use xshare_transfer::TransferState::*;

static ALICE: LazyLock<LocalPeer> = LazyLock::new(|| peer("alice"));
static BOB: LazyLock<LocalPeer> = LazyLock::new(|| peer("bob"));
use xshare_transfer::{
    Decision, ErrorCode, RegistryLimits, TransferConfig, TransferEvent, TransferRegistry,
    TransferState, prepare_sources, receive, send,
};

/// All `to` states seen for `id` so far (non-blocking).
fn states_of(
    events: &mut broadcast::Receiver<TransferEvent>,
    seen: &mut Vec<(String, TransferState)>,
) {
    while let Ok(ev) = events.try_recv() {
        if let TransferEvent::StateChanged {
            transfer_id, to, ..
        } = ev
        {
            seen.push((transfer_id.to_string(), to));
        }
    }
}

fn only(seen: &[(String, TransferState)], id: &str) -> Vec<TransferState> {
    seen.iter()
        .filter(|(i, _)| i == id)
        .map(|(_, s)| *s)
        .collect()
}

struct Pair {
    sender: TransferRegistry,
    receiver: TransferRegistry,
}

impl Pair {
    fn new(receiver_limits: RegistryLimits) -> Self {
        Self {
            sender: TransferRegistry::default(),
            receiver: TransferRegistry::new(receiver_limits),
        }
    }
}

#[tokio::test]
async fn successful_transfer_walks_every_state_in_order() {
    let pair = Pair::new(RegistryLimits::default());
    let mut s_events = pair.sender.subscribe();
    let mut r_events = pair.receiver.subscribe();
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let f = write_file(src.path(), "a.bin", &common::pattern(600_000, 3));

    let st = pair.sender.outgoing().unwrap();
    st.mark_preparing().unwrap();
    let sources = prepare_sources(&[f]).await.unwrap();
    st.mark_connecting().unwrap();
    let ((sr, sw), (rr, rw)) = tcp_pair().await;
    let rt = pair.receiver.incoming();

    // The receiving app answers through the registry, as a UI would.
    let app = {
        let registry = pair.receiver.clone();
        let mut events = pair.receiver.subscribe();
        tokio::spawn(async move {
            loop {
                if let Ok(TransferEvent::IncomingRequest(offer)) = events.recv().await {
                    registry
                        .respond(offer.transfer_id, Decision::Accept)
                        .unwrap();
                    return offer;
                }
            }
        })
    };
    let rt2 = rt.clone();
    let (s, r) = tokio::join!(
        send(sr, sw, &ALICE, sources, TransferConfig::default(), &st),
        receive(
            rr,
            rw,
            &BOB,
            dst.path(),
            TransferConfig::default(),
            move |_| async move { rt2.user_decision().await },
            &rt
        )
    );
    s.unwrap();
    r.unwrap();
    let offer = app.await.unwrap();
    let id = offer.transfer_id.to_string();
    assert_eq!(offer.files[0].relative_path, "a.bin");

    let mut seen = Vec::new();
    states_of(&mut s_events, &mut seen);
    assert_eq!(
        only(&seen, &id),
        [
            Preparing,
            Connecting,
            Negotiating,
            AwaitingReceiver,
            Accepted,
            Transferring,
            Verifying,
            Completed
        ]
    );
    let mut seen = Vec::new();
    states_of(&mut r_events, &mut seen);
    assert_eq!(
        only(&seen, &id),
        [
            AwaitingUser,
            Accepted,
            PreparingStorage,
            Receiving,
            Verifying,
            Finalizing,
            Completed
        ]
    );

    // Snapshots agree, and progress is complete but never beyond totals.
    for snap in [
        pair.sender.snapshot(offer.transfer_id).unwrap(),
        pair.receiver.snapshot(offer.transfer_id).unwrap(),
    ] {
        assert_eq!(snap.state, Completed);
        assert_eq!(snap.progress.bytes_done, snap.progress.bytes_total);
        assert_eq!(snap.progress.bytes_total, 600_000);
        assert_eq!(snap.progress.files_done, 1);
        assert!(snap.error.is_none());
    }
    // Terminal: cancellation is a harmless no-op.
    assert_eq!(pair.sender.cancel(offer.transfer_id), Ok(false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unanswered_request_expires_on_both_sides() {
    let pair = Pair::new(RegistryLimits::default());
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let f = write_file(src.path(), "a.txt", b"a");
    let sources = prepare_sources(&[f]).await.unwrap();
    let ((sr, sw), (rr, rw)) = tcp_pair().await;
    let st = pair.sender.outgoing().unwrap();
    let rt = pair.receiver.incoming();
    let config = TransferConfig {
        decision_timeout: Duration::from_millis(200),
        ..TransferConfig::default()
    };
    let rt2 = rt.clone();
    let (s, r) = tokio::join!(
        send(sr, sw, &ALICE, sources, config.clone(), &st),
        receive(
            rr,
            rw,
            &BOB,
            dst.path(),
            config,
            move |_| async move { rt2.user_decision().await },
            &rt
        )
    );
    assert_eq!(r.unwrap_err().code, ErrorCode::RequestExpired);
    assert_eq!(s.unwrap_err().code, ErrorCode::RequestExpired);
    assert_eq!((st.state(), rt.state()), (Expired, Expired));
    let id = rt.id().unwrap();
    // A late answer is refused: the request is gone.
    assert!(pair.receiver.respond(id, Decision::Accept).is_err());
    assert_eq!(
        pair.receiver.snapshot(id).unwrap().error.unwrap().code,
        ErrorCode::RequestExpired
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_a_pending_request_twice_is_idempotent() {
    let pair = Pair::new(RegistryLimits::default());
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let f = write_file(src.path(), "a.txt", b"a");
    let sources = prepare_sources(&[f]).await.unwrap();
    let ((sr, sw), (rr, rw)) = tcp_pair().await;
    let st = pair.sender.outgoing().unwrap();
    let rt = pair.receiver.incoming();
    let canceller = {
        let registry = pair.receiver.clone();
        let mut events = pair.receiver.subscribe();
        tokio::spawn(async move {
            loop {
                if let Ok(TransferEvent::IncomingRequest(offer)) = events.recv().await {
                    let first = registry.cancel(offer.transfer_id).unwrap();
                    let second = registry.cancel(offer.transfer_id).unwrap();
                    return (first, second);
                }
            }
        })
    };
    let rt2 = rt.clone();
    let (s, r) = tokio::join!(
        send(sr, sw, &ALICE, sources, TransferConfig::default(), &st),
        receive(
            rr,
            rw,
            &BOB,
            dst.path(),
            TransferConfig::default(),
            move |_| async move { rt2.user_decision().await },
            &rt
        )
    );
    assert_eq!(canceller.await.unwrap(), (true, false));
    assert_eq!(r.unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!(s.unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!((st.state(), rt.state()), (Cancelled, Cancelled));
    assert!(!rt.cancel(), "still idempotent after the end");
}

#[tokio::test]
async fn pending_request_limit_rejects_with_busy() {
    let pair = Pair::new(RegistryLimits {
        max_active: 8,
        max_pending_incoming: 0,
        history: 10,
    });
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let f = write_file(src.path(), "a.txt", b"a");
    let sources = prepare_sources(&[f]).await.unwrap();
    let ((sr, sw), (rr, rw)) = tcp_pair().await;
    let st = pair.sender.outgoing().unwrap();
    let rt = pair.receiver.incoming();
    let (s, r) = tokio::join!(
        send(sr, sw, &ALICE, sources, TransferConfig::default(), &st),
        receive(
            rr,
            rw,
            &BOB,
            dst.path(),
            TransferConfig::default(),
            |_| async { panic!("never asked") },
            &rt
        )
    );
    let s = s.unwrap_err();
    assert_eq!(s.code, ErrorCode::RejectedByReceiver);
    assert!(s.detail.contains("Busy"), "{}", s.detail);
    assert_eq!(r.unwrap_err().code, ErrorCode::RejectedByReceiver);
    assert_eq!((st.state(), rt.state()), (Rejected, Rejected));
    assert!(
        pair.receiver.list().is_empty(),
        "a refused request is not registered"
    );
}

#[test]
fn active_transfer_limit_applies_to_outgoing() {
    let registry = TransferRegistry::new(RegistryLimits {
        max_active: 2,
        max_pending_incoming: 1,
        history: 10,
    });
    let a = registry.outgoing().unwrap();
    let _b = registry.outgoing().unwrap();
    assert!(registry.outgoing().is_err());
    // Finishing one frees a slot.
    a.cancel();
    a.fail(&xshare_transfer::TransferError {
        code: ErrorCode::Cancelled,
        origin: xshare_transfer::Origin::Local,
        detail: String::new(),
    });
    assert_eq!(a.state(), Cancelled);
    assert!(registry.outgoing().is_ok());
}

#[tokio::test]
async fn connection_loss_fails_without_interrupted() {
    let pair = Pair::new(RegistryLimits::default());
    let mut events = pair.sender.subscribe();
    let src = tempfile::tempdir().unwrap();
    let f = write_file(src.path(), "big.bin", &common::pattern(4_000_000, 9));
    let sources = prepare_sources(&[f]).await.unwrap();
    let ((sr, sw), (rr, rw)) = tcp_pair().await;
    let st = pair.sender.outgoing().unwrap();
    // A raw peer that completes the handshake, accepts, then drops the connection.
    let peer_task = tokio::spawn(async move {
        use xshare_protocol::message::{Capabilities, Hello, MessageBody, TransferRef};
        use xshare_protocol::{Envelope, MessageId, ProtocolVersion};
        let (mut r, mut w) = (rr, rw);
        let mut session = None;
        loop {
            let xshare_transport::Incoming::Message(env) = r.next().await.unwrap() else {
                continue;
            };
            session = session.or(Some(env.session_id));
            let reply = match env.body {
                MessageBody::Hello(_) => MessageBody::Hello(Hello {
                    device_id: "test-bob".into(),
                    display_name: "bob".into(),
                    platform: xshare_transfer::Platform::Unknown,
                    app_version: "0".into(),
                    supported_versions: vec![ProtocolVersion::CURRENT],
                }),
                MessageBody::Capabilities(_) => MessageBody::Capabilities(Capabilities {
                    protocol: ProtocolVersion::CURRENT,
                    features: vec![],
                    required: vec![],
                }),
                MessageBody::TransferRequest(req) => MessageBody::TransferAccept(TransferRef {
                    transfer_id: req.transfer_id,
                }),
                MessageBody::TransferStart(_) => break,
                _ => continue,
            };
            w.send_message(&Envelope {
                message_id: MessageId::parse("6f1c3c1e-8a4b-4c2d-9e7f-000000000099").unwrap(),
                session_id: session.unwrap(),
                body: reply,
            })
            .await
            .unwrap();
            w.flush().await.unwrap();
        }
        // Read a little data, then vanish mid-transfer.
        let _ = r.next().await;
        drop((r, w));
    });
    let s = send(sr, sw, &ALICE, sources, TransferConfig::default(), &st).await;
    peer_task.await.unwrap();
    let err = s.unwrap_err();
    assert_eq!(err.code, ErrorCode::ConnectionLost, "{err}");
    assert_eq!(st.state(), Failed);
    let mut seen = Vec::new();
    states_of(&mut events, &mut seen);
    let id = st.id().unwrap().to_string();
    let states = only(&seen, &id);
    assert!(states.contains(&Transferring));
    assert!(!states.contains(&Interrupted));
    assert_eq!(states.last(), Some(&Failed));
}
