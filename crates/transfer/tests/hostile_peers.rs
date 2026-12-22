//! A real receiver facing hand-built misbehaving senders, and a real sender
//! facing a receiver that disappears. Failure must never look like success
//! and must leave no files behind.

mod common;

use std::path::Path;

use common::{peer, tcp_pair, tree};
use xshare_protocol::message::{
    Capabilities, FileBegin, FileEnd, Hello, ManifestEntry, MessageBody, Platform, Sha256Digest,
    TransferRef, TransferRequest,
};
use xshare_protocol::{Envelope, FileId, MessageId, ProtocolVersion, SessionId, TransferId};
use xshare_transfer::{
    Decision, Direction, ErrorCode, Origin, Tracker, TransferConfig, prepare_sources, receive, send,
};
use xshare_transport::tcp::TcpFramed;
use xshare_transport::{FrameReader, FrameWriter, Incoming};

const SESSION: &str = "0b7e2f4a-1c3d-4e5f-8a9b-0c1d2e3f4a5b";
const TRANSFER: &str = "3d5e7f9a-2b4c-4d6e-8f0a-1b2c3d4e5f60";
const FILE: &str = "a1000000-0000-4000-8000-000000000001";

type R = tokio::io::ReadHalf<tokio::net::TcpStream>;
type W = tokio::io::WriteHalf<tokio::net::TcpStream>;

struct Raw {
    reader: FrameReader<R>,
    writer: FrameWriter<W>,
    n: u32,
}

impl Raw {
    fn new((reader, writer): TcpFramed) -> Self {
        Self {
            reader,
            writer,
            n: 0,
        }
    }
    async fn send(&mut self, body: MessageBody) {
        self.n += 1;
        let env = Envelope {
            message_id: MessageId::parse(&format!("6f1c3c1e-8a4b-4c2d-9e7f-{:012x}", self.n))
                .unwrap(),
            session_id: SessionId::parse(SESSION).unwrap(),
            body,
        };
        self.writer.send_message(&env).await.unwrap();
    }
    async fn recv(&mut self) -> MessageBody {
        match self.reader.next().await.unwrap() {
            Incoming::Message(env) => env.body,
            Incoming::Data(_) => panic!("unexpected data"),
        }
    }
    /// Handshake + manifest + start for one file of `size` bytes.
    async fn offer(&mut self, size: u64) {
        self.offer_until_accepted(size).await;
        self.send(MessageBody::TransferStart(TransferRef {
            transfer_id: tid(),
        }))
        .await;
    }
    /// Handshake + manifest for one file of `size` bytes; returns once accepted.
    async fn offer_until_accepted(&mut self, size: u64) {
        self.send(MessageBody::Hello(Hello {
            device_id: "evil".into(),
            display_name: "Evil".into(),
            platform: Platform::Linux,
            app_version: "6.6.6".into(),
            supported_versions: vec![ProtocolVersion::CURRENT],
        }))
        .await;
        assert!(matches!(self.recv().await, MessageBody::Hello(_)));
        self.send(MessageBody::Capabilities(Capabilities {
            protocol: ProtocolVersion::CURRENT,
            features: vec![],
            required: vec![],
        }))
        .await;
        assert!(matches!(self.recv().await, MessageBody::Capabilities(_)));
        self.send(MessageBody::TransferRequest(TransferRequest {
            transfer_id: tid(),
            total_size: size,
            entries: vec![ManifestEntry {
                file_id: fid(),
                relative_path: "victim.bin".into(),
                size,
                media_type: None,
                sha256: None,
            }],
        }))
        .await;
        assert!(matches!(self.recv().await, MessageBody::TransferAccept(_)));
    }
    async fn expect_error(&mut self, code: ErrorCode) {
        match self.recv().await {
            MessageBody::TransferError(e) => assert_eq!(e.code, code),
            other => panic!("expected TRANSFER_ERROR {code:?}, got {other:?}"),
        }
    }
}

fn tid() -> TransferId {
    TransferId::parse(TRANSFER).unwrap()
}
fn fid() -> FileId {
    FileId::parse(FILE).unwrap()
}

async fn run_receiver(
    side: TcpFramed,
    dest: &Path,
) -> Result<xshare_transfer::ReceiveOutcome, xshare_transfer::TransferError> {
    let tracker = Tracker::detached(Direction::Receive);
    let result = receive(
        side.0,
        side.1,
        &peer("bob"),
        dest,
        TransferConfig::default(),
        |_| async { Decision::Accept },
        &tracker,
    )
    .await;
    // Every failure ends in a terminal state; never Completed.
    assert!(tracker.state().is_terminal());
    assert_eq!(
        result.is_ok(),
        tracker.state() == xshare_transfer::TransferState::Completed
    );
    result
}

#[tokio::test]
async fn wrong_digest_is_rejected_and_removed() {
    let dest = tempfile::tempdir().unwrap();
    let (evil_side, victim_side) = tcp_pair().await;
    let mut evil = Raw::new(evil_side);
    let (received, ()) = tokio::join!(run_receiver(victim_side, dest.path()), async {
        evil.offer(4).await;
        evil.send(MessageBody::FileBegin(FileBegin {
            transfer_id: tid(),
            file_id: fid(),
        }))
        .await;
        evil.writer.send_data(b"evil").await.unwrap();
        evil.send(MessageBody::FileEnd(FileEnd {
            transfer_id: tid(),
            file_id: fid(),
            size: 4,
            sha256: Sha256Digest([0; 32]),
        }))
        .await;
        evil.expect_error(ErrorCode::IntegrityMismatch).await;
    });
    let err = received.unwrap_err();
    assert_eq!(
        (err.code, err.origin),
        (ErrorCode::IntegrityMismatch, Origin::Local)
    );
    assert!(tree(dest.path()).is_empty());
}

#[tokio::test]
async fn more_data_than_declared_is_rejected() {
    let dest = tempfile::tempdir().unwrap();
    let (evil_side, victim_side) = tcp_pair().await;
    let mut evil = Raw::new(evil_side);
    let (received, ()) = tokio::join!(run_receiver(victim_side, dest.path()), async {
        evil.offer(2).await;
        evil.send(MessageBody::FileBegin(FileBegin {
            transfer_id: tid(),
            file_id: fid(),
        }))
        .await;
        evil.writer.send_data(b"too long").await.unwrap();
        evil.expect_error(ErrorCode::IntegrityMismatch).await;
    });
    assert_eq!(received.unwrap_err().code, ErrorCode::IntegrityMismatch);
    assert!(tree(dest.path()).is_empty());
}

#[tokio::test]
async fn data_before_file_begin_is_a_protocol_violation() {
    let dest = tempfile::tempdir().unwrap();
    let (evil_side, victim_side) = tcp_pair().await;
    let mut evil = Raw::new(evil_side);
    let (received, ()) = tokio::join!(run_receiver(victim_side, dest.path()), async {
        evil.offer(4).await;
        evil.writer.send_data(b"data").await.unwrap();
        evil.expect_error(ErrorCode::MalformedMessage).await;
    });
    assert_eq!(received.unwrap_err().code, ErrorCode::MalformedMessage);
    assert!(tree(dest.path()).is_empty());
}

#[tokio::test]
async fn sender_vanishing_mid_file_leaves_nothing() {
    let dest = tempfile::tempdir().unwrap();
    let (evil_side, victim_side) = tcp_pair().await;
    let mut evil = Raw::new(evil_side);
    let (received, ()) = tokio::join!(run_receiver(victim_side, dest.path()), async {
        evil.offer(1000).await;
        evil.send(MessageBody::FileBegin(FileBegin {
            transfer_id: tid(),
            file_id: fid(),
        }))
        .await;
        evil.writer.send_data(&[1; 10]).await.unwrap();
        drop(evil);
    });
    assert_eq!(received.unwrap_err().code, ErrorCode::ConnectionLost);
    assert!(tree(dest.path()).is_empty());
}

#[tokio::test]
async fn sender_never_reports_success_without_confirmation() {
    let src = tempfile::tempdir().unwrap();
    let file = common::write_file(src.path(), "x.bin", &[7; 50_000]);
    let ((sr, sw), receiver_side) = tcp_pair().await;
    let mut fake = Raw::new(receiver_side);
    let tracker = Tracker::detached(Direction::Send);
    let sources = prepare_sources(&[file]).await.unwrap();
    let alice = peer("alice");
    let (sent, ()) = tokio::join!(
        send(sr, sw, &alice, sources, TransferConfig::default(), &tracker),
        async {
            // Fake receiver: accept, swallow all data, then vanish without TRANSFER_COMPLETE.
            let session = match fake.reader.next().await.unwrap() {
                Incoming::Message(env) => env.session_id,
                Incoming::Data(_) => panic!(),
            };
            let reply = |body| Envelope {
                message_id: MessageId::parse("6f1c3c1e-8a4b-4c2d-9e7f-0000000000aa").unwrap(),
                session_id: session,
                body,
            };
            let hello = MessageBody::Hello(Hello {
                device_id: "fake".into(),
                display_name: "Fake".into(),
                platform: Platform::Linux,
                app_version: "1".into(),
                supported_versions: vec![ProtocolVersion::CURRENT],
            });
            fake.writer.send_message(&reply(hello)).await.unwrap();
            fake.reader.next().await.unwrap(); // CAPABILITIES
            let caps = MessageBody::Capabilities(Capabilities {
                protocol: ProtocolVersion::CURRENT,
                features: vec![],
                required: vec![],
            });
            fake.writer.send_message(&reply(caps)).await.unwrap();
            let transfer_id = match fake.reader.next().await.unwrap() {
                Incoming::Message(Envelope {
                    body: MessageBody::TransferRequest(r),
                    ..
                }) => r.transfer_id,
                other => panic!("{other:?}"),
            };
            let accept = MessageBody::TransferAccept(TransferRef { transfer_id });
            fake.writer.send_message(&reply(accept)).await.unwrap();
            loop {
                if let Incoming::Message(Envelope {
                    body: MessageBody::FileEnd(_),
                    ..
                }) = fake.reader.next().await.unwrap()
                {
                    break;
                }
            }
            drop(fake);
        }
    );
    let err = sent.unwrap_err();
    assert_eq!(err.code, ErrorCode::ConnectionLost, "{err}");
}

#[tokio::test]
async fn offer_larger_than_free_space_fails_before_any_byte() {
    let dest = tempfile::tempdir().unwrap();
    let (evil_side, victim_side) = tcp_pair().await;
    let mut evil = Raw::new(evil_side);
    // 4 PiB: more than any disk, but under the protocol's 2^53 size limit.
    let huge = 1u64 << 52;
    let (received, ()) = tokio::join!(run_receiver(victim_side, dest.path()), async {
        // The receiver refuses before waiting for TRANSFER_START.
        evil.offer_until_accepted(huge).await;
        evil.expect_error(ErrorCode::InsufficientSpace).await;
    });
    let err = received.unwrap_err();
    assert_eq!(
        (err.code, err.origin),
        (ErrorCode::InsufficientSpace, Origin::Local)
    );
    assert!(tree(dest.path()).is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn unwritable_destination_is_permission_denied() {
    use std::os::unix::fs::PermissionsExt;
    let dest = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dest.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(dest.path().join("probe"), b"").is_ok() {
        // Running as root (e.g. some containers): permissions are not enforced.
        eprintln!("skipped: this user can write to a read-only directory");
        return;
    }
    let (evil_side, victim_side) = tcp_pair().await;
    let mut evil = Raw::new(evil_side);
    let (received, ()) = tokio::join!(run_receiver(victim_side, dest.path()), async {
        evil.offer(4).await;
        evil.send(MessageBody::FileBegin(FileBegin {
            transfer_id: tid(),
            file_id: fid(),
        }))
        .await;
        evil.expect_error(ErrorCode::PermissionDenied).await;
    });
    std::fs::set_permissions(dest.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(received.unwrap_err().code, ErrorCode::PermissionDenied);
    assert!(tree(dest.path()).is_empty());
}

/// Plays a peer that speaks envelope version 2 against `victim` (which gets
/// the accepting side of a loopback connection) and returns what the victim
/// replied. A v2 message cannot be built with this crate's typed API, so it is
/// written as raw bytes.
async fn v2_peer_reply<F, Fut>(victim: F) -> Option<MessageBody>
where
    F: FnOnce(TcpFramed) -> Fut,
    Fut: std::future::Future<Output = ErrorCode>,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (accepted, mut evil) = tokio::join!(listener.accept(), async {
        tokio::net::TcpStream::connect(addr).await.unwrap()
    });
    let hello = format!(
        r#"{{"version":2,"messageId":"6f1c3c1e-8a4b-4c2d-9e7f-000000000001","type":"HELLO","sessionId":"{SESSION}","payload":{{"deviceId":"future","displayName":"Future","platform":"linux","appVersion":"99.0.0","supportedVersions":[{{"major":2,"minor":0}}]}}}}"#
    );
    let (code, reply) = tokio::join!(
        victim(xshare_transport::framed(accepted.unwrap().0)),
        async {
            let frame = xshare_protocol::frame::encode_control_frame(hello.as_bytes()).unwrap();
            evil.write_all(&frame).await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                if let Some((env, _)) = xshare_protocol::frame::decode_message_frame(&buf).unwrap()
                {
                    break Some(env.body);
                }
                match evil.read(&mut chunk).await {
                    Ok(0) | Err(_) => break None,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
        }
    );
    assert_eq!(code, ErrorCode::UnsupportedVersion);
    reply
}

fn assert_told_unsupported(reply: Option<MessageBody>) {
    match reply {
        Some(MessageBody::TransferError(e)) => assert_eq!(e.code, ErrorCode::UnsupportedVersion),
        other => panic!("a v2 peer must be told UNSUPPORTED_VERSION, got {other:?}"),
    }
}

#[tokio::test]
async fn unsupported_protocol_version_is_reported() {
    let dest = tempfile::tempdir().unwrap();
    let reply =
        v2_peer_reply(|side| async { run_receiver(side, dest.path()).await.unwrap_err().code })
            .await;
    assert_told_unsupported(reply);
    assert!(tree(dest.path()).is_empty());
}

/// The apps' receivers go through `accept_inbound`, not `receive`.
#[tokio::test]
async fn unsupported_protocol_version_is_reported_by_accept_inbound() {
    let reply = v2_peer_reply(|(r, w)| async move {
        let token = xshare_transfer::CancellationToken::new();
        match xshare_transfer::accept_inbound(
            r,
            w,
            &peer("bob"),
            &TransferConfig::default(),
            &token,
        )
        .await
        {
            Ok(_) => panic!("a v2 HELLO must not be accepted"),
            Err(e) => e.code,
        }
    })
    .await;
    assert_told_unsupported(reply);
}

#[tokio::test]
async fn manifest_over_the_entry_limit_is_refused() {
    let dest = tempfile::tempdir().unwrap();
    let (evil_side, victim_side) = tcp_pair().await;
    let mut evil = Raw::new(evil_side);
    let (received, ()) = tokio::join!(run_receiver(victim_side, dest.path()), async {
        evil.send(MessageBody::Hello(Hello {
            device_id: "evil".into(),
            display_name: "Evil".into(),
            platform: Platform::Linux,
            app_version: "6.6.6".into(),
            supported_versions: vec![ProtocolVersion::CURRENT],
        }))
        .await;
        assert!(matches!(evil.recv().await, MessageBody::Hello(_)));
        evil.send(MessageBody::Capabilities(Capabilities {
            protocol: ProtocolVersion::CURRENT,
            features: vec![],
            required: vec![],
        }))
        .await;
        assert!(matches!(evil.recv().await, MessageBody::Capabilities(_)));
        let entries = (0..=xshare_protocol::limits::MAX_MANIFEST_ENTRIES as u32)
            .map(|i| ManifestEntry {
                file_id: FileId::parse(&format!("a1000000-0000-4000-8000-{i:012x}")).unwrap(),
                relative_path: format!("{i}"),
                size: 0,
                media_type: None,
                sha256: None,
            })
            .collect();
        // Over the entry limit; it may also exceed the manifest byte limit,
        // which the sender's own writer refuses to send. Either way the
        // receiver must not accept it.
        let env = Envelope {
            message_id: MessageId::parse("6f1c3c1e-8a4b-4c2d-9e7f-0000000000ff").unwrap(),
            session_id: SessionId::parse(SESSION).unwrap(),
            body: MessageBody::TransferRequest(TransferRequest {
                transfer_id: tid(),
                total_size: 0,
                entries,
            }),
        };
        if evil.writer.send_message(&env).await.is_ok() {
            match evil.recv().await {
                MessageBody::TransferError(_) | MessageBody::TransferReject(_) => {}
                other => panic!("oversized manifest was answered with {other:?}"),
            }
        }
        drop(evil);
    });
    let err = received.unwrap_err();
    assert_ne!(err.code, ErrorCode::InternalError, "{err:?}");
    assert!(tree(dest.path()).is_empty());
}
