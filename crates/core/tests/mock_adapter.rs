//! T-007 acceptance: a mock adapter drives two cores only through commands,
//! events and snapshots (no sockets): manual connect, pairing, transfers
//! (accept / reject / cancel / expire), policy, identity checks, and errors.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast;
use xshare_core::*;

const WAIT: Duration = Duration::from_secs(10);

struct Device {
    core: XShareCore,
    events: broadcast::Receiver<CoreEvent>,
    _dir: tempfile::TempDir,
    store: Arc<MemorySecretStore>,
}

fn config(name: &str) -> CoreConfig {
    let mut c = CoreConfig::new(name, Platform::Linux, "0.0.0-test");
    c.discovery_enabled = false;
    c
}

async fn device_with(name: &str, config: CoreConfig) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MemorySecretStore::default());
    let core = XShareCore::initialize(config, services(&store, dir.path()))
        .await
        .unwrap();
    let _ = name;
    Device {
        events: core.subscribe(),
        core,
        _dir: dir,
        store,
    }
}

fn services(store: &Arc<MemorySecretStore>, dir: &Path) -> PlatformServices {
    PlatformServices {
        secret_store: store.clone(),
        data_dir: Some(dir.join("data")),
        app_storage_dir: Some(dir.to_path_buf()),
    }
}

async fn device(name: &str) -> Device {
    device_with(name, config(name)).await
}

impl Device {
    fn id(&self) -> DeviceId {
        self.core.local_device().id
    }

    /// Starts receiving on loopback and returns the address.
    async fn listen(&self) -> String {
        self.core
            .start_receiving(ReceiveOptions {
                listen: Some("127.0.0.1:0".parse().unwrap()),
                announce: false,
            })
            .await
            .unwrap()
            .address
    }

    /// Waits for the first event matching `f`.
    async fn wait_for<T>(&mut self, mut f: impl FnMut(&CoreEvent) -> Option<T>) -> T {
        tokio::time::timeout(WAIT, async {
            loop {
                match self.events.recv().await {
                    Ok(e) => {
                        if let Some(t) = f(&e) {
                            return t;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(e) => panic!("event stream closed: {e}"),
                }
            }
        })
        .await
        .expect("timed out waiting for an event")
    }

    async fn incoming_request(&mut self) -> TransferSnapshot {
        self.wait_for(|e| match e {
            CoreEvent::IncomingTransferRequested(s) => Some(s.clone()),
            _ => None,
        })
        .await
    }

    async fn final_state(&mut self, id: &TransferId) -> TransferSnapshot {
        loop {
            let s = self.core.get_transfer(id.clone()).await.unwrap().unwrap();
            if s.state.is_terminal() {
                return s;
            }
            let id = id.clone();
            self.wait_for(move |e| match e {
                CoreEvent::TransferStateChanged {
                    transfer_id, to, ..
                } if *transfer_id == id && to.is_terminal() => Some(()),
                _ => None,
            })
            .await;
        }
    }
}

fn file(dir: &Path, name: &str, bytes: &[u8]) -> SourceEntry {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    SourceEntry::File {
        source: SourceHandle::DesktopPath { path },
    }
}

async fn pair(a: &mut Device, b: &mut Device) {
    let challenge = a.core.begin_pairing(b.id()).await.unwrap();
    let incoming = b
        .wait_for(|e| match e {
            CoreEvent::PairingRequested(c) => Some(c.clone()),
            _ => None,
        })
        .await;
    assert_eq!(
        challenge.code, incoming.code,
        "both screens show the same code"
    );
    assert!(incoming.incoming && !challenge.incoming);
    assert_eq!(incoming.device_id, a.id());
    let (ra, rb) = tokio::join!(
        a.core.confirm_pairing(b.id(), PairingConfirmation::Confirm),
        b.core.confirm_pairing(a.id(), PairingConfirmation::Confirm),
    );
    assert!(matches!(ra.unwrap(), PairingResult::Paired(d) if d.id == b.id()));
    assert!(matches!(rb.unwrap(), PairingResult::Paired(d) if d.id == a.id()));
}

#[tokio::test]
async fn pairing_then_trusted_transfer_end_to_end() {
    let mut a = device("Alice").await;
    let mut b = device("Bob").await;
    let addr = b.listen().await;
    let found = a
        .core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    assert_eq!(found.id, b.id(), "the ID comes from the TLS key");
    assert_eq!(found.trust, TrustState::Unknown);

    pair(&mut a, &mut b).await;
    let listed = a.core.list_devices().await.unwrap();
    let bob = listed.iter().find(|d| d.id == b.id()).unwrap();
    assert_eq!(
        (bob.trust, bob.display_name.as_str()),
        (TrustState::Trusted, "Bob")
    );

    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let content = vec![42u8; 700_000];
    let id = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: b.id(),
            entries: vec![file(src.path(), "photo.jpg", &content)],
            allow_unpaired: false,
        })
        .await
        .unwrap();
    let offer = b.incoming_request().await;
    assert_eq!(offer.id, id, "both sides share the transfer ID");
    assert_eq!(offer.state, TransferState::AwaitingUser);
    assert_eq!(offer.files[0].name, "photo.jpg");
    assert_eq!(offer.total_bytes, 700_000);
    let peer = offer.peer.as_ref().unwrap();
    assert_eq!((peer.trust, peer.id.clone()), (TrustState::Trusted, a.id()));

    b.core
        .accept_transfer(
            id.clone(),
            ReceiveDestination::DesktopDirectory {
                path: dest.path().to_path_buf(),
            },
        )
        .await
        .unwrap();
    let sent = a.final_state(&id).await;
    let received = b.final_state(&id).await;
    assert_eq!(sent.state, TransferState::Completed);
    assert_eq!(received.state, TransferState::Completed);
    assert_eq!(received.completed_bytes, received.total_bytes);
    assert_eq!(
        std::fs::read(dest.path().join("photo.jpg")).unwrap(),
        content
    );

    let finished = a
        .core
        .list_transfers(TransferFilter::Finished)
        .await
        .unwrap();
    assert_eq!(finished.len(), 1);
    assert!(
        a.core
            .list_transfers(TransferFilter::Active)
            .await
            .unwrap()
            .is_empty()
    );
    // Cancelling a finished transfer is a no-op, not an error.
    a.core.cancel_transfer(id.clone()).await.unwrap();
    assert_eq!(
        a.core.get_transfer(id).await.unwrap().unwrap().state,
        TransferState::Completed
    );
}

#[tokio::test]
async fn unpaired_sending_needs_explicit_permission_and_receiver_can_reject() {
    let mut a = device("Alice").await;
    let mut b = device("Bob").await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    let src = tempfile::tempdir().unwrap();
    let request = |allow_unpaired| OutgoingTransferRequest {
        receiver_id: b.id(),
        entries: vec![file(src.path(), "a.txt", b"hello")],
        allow_unpaired,
    };
    let err = a.core.create_transfer(request(false)).await.unwrap_err();
    assert_eq!(err.code, CoreErrorCode::PairingRequired);

    let id = a.core.create_transfer(request(true)).await.unwrap();
    let offer = b.incoming_request().await;
    assert_eq!(
        offer.peer.unwrap().trust,
        TrustState::Unknown,
        "shown as unverified"
    );
    b.core
        .reject_transfer(id.clone(), Some(RejectReason::Declined))
        .await
        .unwrap();
    let sent = a.final_state(&id).await;
    assert_eq!(sent.state, TransferState::Rejected);
    assert_eq!(sent.error.as_ref().unwrap().code, "REJECTED_BY_RECEIVER");
    assert!(sent.error.unwrap().from_peer);
    assert_eq!(b.final_state(&id).await.state, TransferState::Rejected);
    // A second answer is refused: the request is no longer pending.
    let err = b
        .core
        .accept_transfer(id, ReceiveDestination::AppManagedStorage)
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::InvalidInput);
}

#[tokio::test]
async fn bad_destination_keeps_request_pending() {
    let mut a = device("Alice").await;
    let mut b = device("Bob").await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    let src = tempfile::tempdir().unwrap();
    let id = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: b.id(),
            entries: vec![file(src.path(), "a.txt", b"hello")],
            allow_unpaired: true,
        })
        .await
        .unwrap();
    b.incoming_request().await;
    let err = b
        .core
        .accept_transfer(
            id.clone(),
            ReceiveDestination::DesktopDirectory {
                path: src.path().join("does-not-exist"),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::StorageUnavailable);
    let err = b
        .core
        .accept_transfer(
            id.clone(),
            ReceiveDestination::MobileDocumentTree {
                opaque_token: "x".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::UnsupportedPlatformFeature);
    assert_eq!(
        b.core
            .get_transfer(id.clone())
            .await
            .unwrap()
            .unwrap()
            .state,
        TransferState::AwaitingUser
    );
    b.core
        .accept_transfer(id.clone(), ReceiveDestination::AppManagedStorage)
        .await
        .unwrap();
    assert_eq!(a.final_state(&id).await.state, TransferState::Completed);
    assert_eq!(b.final_state(&id).await.state, TransferState::Completed);
}

#[tokio::test]
async fn cancel_is_idempotent_on_both_sides() {
    let mut a = device("Alice").await;
    let mut b = device("Bob").await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    let src = tempfile::tempdir().unwrap();
    let id = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: b.id(),
            entries: vec![file(src.path(), "a.txt", b"hello")],
            allow_unpaired: true,
        })
        .await
        .unwrap();
    b.incoming_request().await;
    a.core.cancel_transfer(id.clone()).await.unwrap();
    a.core.cancel_transfer(id.clone()).await.unwrap();
    assert_eq!(a.final_state(&id).await.state, TransferState::Cancelled);
    let received = b.final_state(&id).await;
    assert_eq!(received.state, TransferState::Cancelled);
    assert!(received.error.unwrap().from_peer);
    b.core.cancel_transfer(id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unanswered_request_expires() {
    let mut a = device("Alice").await;
    let mut cfg = config("Bob");
    cfg.request_timeout_ms = 300;
    let mut b = device_with("Bob", cfg).await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    let src = tempfile::tempdir().unwrap();
    let id = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: b.id(),
            entries: vec![file(src.path(), "a.txt", b"hello")],
            allow_unpaired: true,
        })
        .await
        .unwrap();
    b.incoming_request().await;
    assert_eq!(b.final_state(&id).await.state, TransferState::Expired);
    assert_eq!(a.final_state(&id).await.state, TransferState::Expired);
}

#[tokio::test]
async fn paired_only_policy_asks_unpaired_senders_to_pair() {
    let mut a = device("Alice").await;
    let mut cfg = config("Bob");
    cfg.incoming_policy = IncomingPolicy::PairedOnly;
    let b = device_with("Bob", cfg).await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    let src = tempfile::tempdir().unwrap();
    let id = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: b.id(),
            entries: vec![file(src.path(), "a.txt", b"hello")],
            allow_unpaired: true,
        })
        .await
        .unwrap();
    let sent = a.final_state(&id).await;
    assert_eq!(sent.state, TransferState::Rejected);
    assert_eq!(sent.error.unwrap().code, "PAIRING_REQUIRED");
}

#[tokio::test]
async fn declined_pairing_pins_nothing() {
    let a = device("Alice").await;
    let mut b = device("Bob").await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    a.core.begin_pairing(b.id()).await.unwrap();
    b.wait_for(|e| matches!(e, CoreEvent::PairingRequested(_)).then_some(()))
        .await;
    assert_eq!(b.core.pending_pairings().len(), 1);
    let (ra, rb) = tokio::join!(
        a.core.confirm_pairing(b.id(), PairingConfirmation::Confirm),
        b.core.confirm_pairing(a.id(), PairingConfirmation::Reject),
    );
    assert_eq!(ra.unwrap(), PairingResult::Declined { by_peer: true });
    assert_eq!(rb.unwrap(), PairingResult::Declined { by_peer: false });
    for (core, other) in [(&a.core, b.id()), (&b.core, a.id())] {
        let d = core.list_devices().await.unwrap();
        assert!(
            d.iter()
                .all(|d| d.id != other || d.trust == TrustState::Unknown)
        );
    }
    assert!(b.core.pending_pairings().is_empty());
}

#[tokio::test]
async fn a_different_key_at_a_known_address_is_refused() {
    let a = device("Alice").await;
    let b = device("Bob").await;
    let mallory = device("Bob").await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint {
            address: addr.clone(),
        })
        .await
        .unwrap();
    // Bob goes away and an impostor takes over his address.
    b.core.stop_receiving().await.unwrap();
    mallory
        .core
        .start_receiving(ReceiveOptions {
            listen: Some(addr.parse().unwrap()),
            announce: false,
        })
        .await
        .unwrap();
    let err = a.core.begin_pairing(b.id()).await.unwrap_err();
    assert_eq!(err.code, CoreErrorCode::AuthenticationFailed);
    let src = tempfile::tempdir().unwrap();
    let id = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: b.id(),
            entries: vec![file(src.path(), "secret.txt", b"secret")],
            allow_unpaired: true,
        })
        .await
        .unwrap();
    let mut a = a;
    let sent = a.final_state(&id).await;
    assert_eq!(sent.state, TransferState::Failed);
    assert_eq!(sent.error.unwrap().code, "AUTHENTICATION_FAILED");
    // Failing before any byte still says what was sent, and to whom (T-012).
    assert_eq!(sent.peer.as_ref().map(|p| &p.id), Some(&b.id()));
    assert_eq!(
        sent.files
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["secret.txt"]
    );
    assert_eq!(sent.total_bytes, 6);
    assert!(
        mallory
            .core
            .list_transfers(TransferFilter::All)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn identity_and_trust_survive_restart() {
    let mut a = device("Alice").await;
    let mut b = device("Bob").await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    pair(&mut a, &mut b).await;
    let id_before = a.id();
    a.core.shutdown().await.unwrap();
    let restarted = XShareCore::initialize(config("Alice"), services(&a.store, a._dir.path()))
        .await
        .unwrap();
    assert_eq!(restarted.local_device().id, id_before, "same key, same ID");
    let devices = restarted.list_devices().await.unwrap();
    let bob = devices.iter().find(|d| d.id == b.id()).unwrap();
    assert_eq!(bob.trust, TrustState::Trusted);
    restarted.forget_device(b.id()).await.unwrap();
    assert!(restarted.list_devices().await.unwrap().is_empty());
}

#[tokio::test]
async fn commands_return_typed_errors() {
    let a = device("Alice").await;
    let bogus = DeviceId("0".repeat(64));
    assert_eq!(
        a.core.begin_pairing(bogus.clone()).await.unwrap_err().code,
        CoreErrorCode::DeviceUnavailable
    );
    assert_eq!(
        a.core
            .confirm_pairing(bogus.clone(), PairingConfirmation::Confirm)
            .await
            .unwrap_err()
            .code,
        CoreErrorCode::InvalidInput
    );
    let src = tempfile::tempdir().unwrap();
    let err = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: bogus.clone(),
            entries: vec![SourceEntry::Directory {
                source: SourceHandle::Mobile {
                    token: "content://tree".into(),
                },
            }],
            allow_unpaired: true,
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::UnsupportedPlatformFeature);
    let err = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: bogus,
            entries: vec![file(src.path(), "a.txt", b"a")],
            allow_unpaired: true,
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::DeviceUnavailable);
    for bad in ["nope", "1.2.3.4", "host:80"] {
        let err = a
            .core
            .connect_manual(ManualEndpoint {
                address: bad.into(),
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::InvalidInput, "{bad}");
    }
    assert_eq!(
        a.core
            .cancel_transfer(TransferId("not-a-uuid".into()))
            .await
            .unwrap_err()
            .code,
        CoreErrorCode::InvalidInput
    );
    assert_eq!(
        a.core.start_discovery().await.unwrap_err().code,
        CoreErrorCode::UnsupportedPlatformFeature,
        "discovery disabled in config"
    );
    let mut cfg = config("Alice");
    cfg.protocol_versions = vec![2];
    let store = Arc::new(MemorySecretStore::default());
    let err = XShareCore::initialize(
        cfg,
        PlatformServices {
            secret_store: store,
            data_dir: None,
            app_storage_dir: None,
        },
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::ProtocolMismatch);
}

#[test]
fn api_types_serialize_for_bridges() {
    let event = CoreEvent::TransferStateChanged {
        transfer_id: TransferId("t".into()),
        from: TransferState::AwaitingUser,
        to: TransferState::Rejected,
        error: None,
    };
    let json = serde_json::to_value(&event).unwrap();
    assert_eq!(json["type"], "transferStateChanged");
    assert_eq!(json["transferId"], "t");
    assert_eq!(json["to"], "rejected");
    let err = CoreError::new(CoreErrorCode::PairingRequired, "x");
    assert_eq!(
        serde_json::to_value(&err).unwrap()["code"],
        "PAIRING_REQUIRED"
    );
    let dest: ReceiveDestination =
        serde_json::from_str(r#"{"kind":"desktopDirectory","path":"/tmp"}"#).unwrap();
    assert!(matches!(dest, ReceiveDestination::DesktopDirectory { .. }));
}

/// Both people press "Pair" at the same moment. Two TLS sessions exist, each
/// with its own code; the screens must still agree on one code and pairing
/// must still complete.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn simultaneous_pairing_shows_one_shared_code() {
    for round in 0..10 {
        let mut a = device("Alice").await;
        let mut b = device("Bob").await;
        let addr_a = a.listen().await;
        let addr_b = b.listen().await;
        a.core
            .connect_manual(ManualEndpoint { address: addr_b })
            .await
            .unwrap();
        b.core
            .connect_manual(ManualEndpoint { address: addr_a })
            .await
            .unwrap();

        let (ra, rb) = tokio::join!(a.core.begin_pairing(b.id()), b.core.begin_pairing(a.id()));
        // What each screen shows: the returned challenge, or (if this side
        // yielded) the incoming request.
        let code_a = match ra {
            Ok(c) => c.code,
            Err(_) => {
                a.wait_for(|e| match e {
                    CoreEvent::PairingRequested(c) => Some(c.code.clone()),
                    _ => None,
                })
                .await
            }
        };
        let code_b = match rb {
            Ok(c) => c.code,
            Err(_) => {
                b.wait_for(|e| match e {
                    CoreEvent::PairingRequested(c) => Some(c.code.clone()),
                    _ => None,
                })
                .await
            }
        };
        assert_eq!(
            code_a, code_b,
            "round {round}: both screens must show the same code"
        );

        let (pa, pb) = tokio::join!(
            a.core.confirm_pairing(b.id(), PairingConfirmation::Confirm),
            b.core.confirm_pairing(a.id(), PairingConfirmation::Confirm),
        );
        assert!(
            matches!(pa, Ok(PairingResult::Paired(_))),
            "round {round}: {pa:?}"
        );
        assert!(
            matches!(pb, Ok(PairingResult::Paired(_))),
            "round {round}: {pb:?}"
        );
    }
}

/// A double-click on "Pair" calls `begin_pairing` twice at once. Only one
/// session may survive, and both screens must show its code.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn double_pair_click_opens_one_session() {
    for round in 0..10 {
        let a = device("Alice").await;
        let mut b = device("Bob").await;
        let addr = b.listen().await;
        a.core
            .connect_manual(ManualEndpoint { address: addr })
            .await
            .unwrap();
        let (r1, r2) = tokio::join!(a.core.begin_pairing(b.id()), a.core.begin_pairing(b.id()));
        let shown: Vec<_> = [r1, r2].into_iter().filter_map(Result::ok).collect();
        assert_eq!(shown.len(), 1, "round {round}: exactly one pairing starts");
        let incoming = b
            .wait_for(|e| match e {
                CoreEvent::PairingRequested(c) => Some(c.code.clone()),
                _ => None,
            })
            .await;
        assert_eq!(
            shown[0].code, incoming,
            "round {round}: both screens show the same code"
        );
        let (pa, pb) = tokio::join!(
            a.core.confirm_pairing(b.id(), PairingConfirmation::Confirm),
            b.core.confirm_pairing(a.id(), PairingConfirmation::Confirm),
        );
        assert!(
            matches!(pa, Ok(PairingResult::Paired(_))),
            "round {round}: {pa:?}"
        );
        assert!(
            matches!(pb, Ok(PairingResult::Paired(_))),
            "round {round}: {pb:?}"
        );
    }
}

/// T-011: files opened by the platform adapter (Android content URIs) are
/// sent under the name the platform reported, not the descriptor's path.
#[tokio::test]
async fn opened_files_send_under_their_platform_name() {
    let mut a = device("Phone").await;
    let mut b = device("Laptop").await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let content = vec![7u8; 300_000];
    let path = src.path().join("content-provider-blob-123");
    std::fs::write(&path, &content).unwrap();
    let id = a
        .core
        .create_transfer_from_opened(
            b.id(),
            vec![OpenedSource {
                file: std::fs::File::open(&path).unwrap(),
                display_name: "Holiday photo.jpg".into(),
            }],
            true,
        )
        .await
        .unwrap();
    let offer = b.incoming_request().await;
    assert_eq!(offer.files[0].name, "Holiday photo.jpg");
    assert_eq!(offer.total_bytes, 300_000);
    b.core
        .accept_transfer(
            id.clone(),
            ReceiveDestination::DesktopDirectory {
                path: dest.path().to_path_buf(),
            },
        )
        .await
        .unwrap();
    assert_eq!(a.final_state(&id).await.state, TransferState::Completed);
    assert_eq!(b.final_state(&id).await.state, TransferState::Completed);
    assert_eq!(
        std::fs::read(dest.path().join("Holiday photo.jpg")).unwrap(),
        content
    );
}

/// A platform name with a folder or traversal in it never reaches the wire.
#[tokio::test]
async fn opened_files_with_unsafe_names_fail_locally() {
    let mut a = device("Phone").await;
    let b = device("Laptop").await;
    let addr = b.listen().await;
    a.core
        .connect_manual(ManualEndpoint { address: addr })
        .await
        .unwrap();
    let src = tempfile::tempdir().unwrap();
    let path = src.path().join("blob");
    std::fs::write(&path, b"x").unwrap();
    // A folder path ("dir/file.txt") is fine; these are not.
    for name in [
        "../evil.txt",
        "dir/../../evil.txt",
        "/abs.txt",
        "dir//file.txt",
        "",
    ] {
        let id = a
            .core
            .create_transfer_from_opened(
                b.id(),
                vec![OpenedSource {
                    file: std::fs::File::open(&path).unwrap(),
                    display_name: name.into(),
                }],
                true,
            )
            .await
            .unwrap();
        let end = a.final_state(&id).await;
        assert_eq!(end.state, TransferState::Failed, "{name:?}");
        assert_eq!(end.error.unwrap().code, "PATH_UNSAFE", "{name:?}");
    }
}

/// T-011: records from a platform discovery service (Android NSD) go
/// through the core's validator; the announcement round-trips.
#[tokio::test]
async fn platform_discovery_records_are_validated() {
    let mut a = device("Phone").await;
    let b = device("Laptop").await;
    let ann = b.core.announcement(47800);
    assert_eq!(ann.service_type, "_xshare._tcp");
    let record = |txt: Vec<(String, String)>| ExternalServiceRecord {
        instance_name: ann.instance_name.clone(),
        port: ann.port,
        addresses: vec!["192.168.1.20".parse().unwrap()],
        txt: txt
            .into_iter()
            .map(|(k, v)| (k, Some(v.into_bytes())))
            .collect(),
    };
    let found = a.core.report_discovered(record(ann.txt.clone())).unwrap();
    assert_eq!(found, Some(b.id()));
    let event = a
        .wait_for(|e| match e {
            CoreEvent::DeviceDiscovered(d) => Some(d.clone()),
            _ => None,
        })
        .await;
    assert_eq!(
        (event.id.clone(), event.display_name.as_str()),
        (b.id(), "Laptop")
    );
    assert_eq!(event.trust, TrustState::Unknown, "discovery is never trust");

    // Our own announcement is skipped; a malformed one is an error.
    let own = a.core.announcement(47800);
    assert_eq!(
        a.core
            .report_discovered(ExternalServiceRecord {
                instance_name: own.instance_name,
                port: 47800,
                addresses: vec!["192.168.1.21".parse().unwrap()],
                txt: own
                    .txt
                    .into_iter()
                    .map(|(k, v)| (k, Some(v.into_bytes())))
                    .collect(),
            })
            .unwrap(),
        None
    );
    let mut bad = ann.txt.clone();
    bad.retain(|(k, _)| k != "id");
    assert!(a.core.report_discovered(record(bad)).is_err());

    a.core.report_lost(&b.id());
    let lost = a
        .wait_for(|e| match e {
            CoreEvent::DeviceLost { device_id } => Some(device_id.clone()),
            _ => None,
        })
        .await;
    assert_eq!(lost, b.id());
}
