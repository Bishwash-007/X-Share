//! T-004 acceptance: TLS-authenticated identity, pairing, and trust.
//!
//! "Trusted peer authenticates; unknown or changed identity is not silently
//! trusted." These tests run real TLS 1.3 over loopback with real device keys.

mod common;

use std::time::Duration;

use xshare_identity::{DeviceId, DeviceIdentity, TrustState, TrustStore, pairing, spki_from_cert};
use xshare_transfer::{
    CancellationToken, Decision, Direction, ErrorCode, LocalPeer, Origin, PairingOutcome, Platform,
    Tracker, TransferConfig, pair_initiate, pair_respond, prepare_sources, receive, send,
};
use xshare_transport::tls::{SecureConnection, connect};
use xshare_transport::{TlsContext, TlsListener};

struct Device {
    identity: DeviceIdentity,
    tls: TlsContext,
    peer: LocalPeer,
}

impl Device {
    fn new(name: &'static str) -> Self {
        let identity = DeviceIdentity::generate().unwrap();
        let tls = TlsContext::new(identity.cert_der(), identity.private_key_pkcs8()).unwrap();
        let peer = LocalPeer {
            device_id: identity.device_id().to_string(),
            display_name: name.into(),
            platform: Platform::Unknown,
            app_version: "0.0.0-test".into(),
        };
        Self {
            identity,
            tls,
            peer,
        }
    }
}

/// What the application layer does right after TLS: derive the peer's
/// device ID from its certificate key and bind the session to it.
fn authenticate(conn: &SecureConnection) -> (DeviceId, Vec<u8>, TransferConfig) {
    let spki = spki_from_cert(&conn.peer_certificate).unwrap();
    let id = DeviceId::from_spki(&spki);
    let config = TransferConfig {
        peer_device_id: Some(id.to_string()),
        decision_timeout: Duration::from_secs(5),
        ..TransferConfig::default()
    };
    (id, spki, config)
}

/// (initiator's connection, responder's connection)
async fn tls_pair(initiator: &Device, responder: &Device) -> (SecureConnection, SecureConnection) {
    let listener = TlsListener::bind("127.0.0.1:0".parse().unwrap(), &responder.tls)
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let (c, s) = tokio::join!(
        connect(&initiator.tls, addr, Duration::from_secs(5)),
        listener.accept()
    );
    (c.unwrap(), s.unwrap())
}

/// Runs a pairing session; each side's user answers `*_confirms`. Returns
/// both outcomes and the codes each side displayed.
async fn run_pairing(
    a: &Device,
    b: &Device,
    a_confirms: bool,
    b_confirms: bool,
) -> ((PairingOutcome, String), (PairingOutcome, String)) {
    let (ca, cb) = tls_pair(a, b).await;
    let (_, _, a_cfg) = authenticate(&ca);
    let (_, _, b_cfg) = authenticate(&cb);
    let a_code = pairing::code_from_secret(&ca.pairing_secret);
    let b_code = pairing::code_from_secret(&cb.pairing_secret);
    let (ra, rb) = tokio::join!(
        pair_initiate(
            ca.reader,
            ca.writer,
            &a.peer,
            &a_cfg,
            &a_code,
            |_| async move { a_confirms },
            CancellationToken::new(),
        ),
        pair_respond(
            cb.reader,
            cb.writer,
            &b.peer,
            &b_cfg,
            &b_code,
            |_| async move { b_confirms },
            CancellationToken::new(),
        )
    );
    ((ra.unwrap(), a_code), (rb.unwrap(), b_code))
}

#[tokio::test]
async fn pairing_then_trusted_reconnect_and_transfer() {
    let alice = Device::new("Alice");
    let bob = Device::new("Bob");
    let mut alice_trust = TrustStore::in_memory();
    let mut bob_trust = TrustStore::in_memory();

    // First contact: unknown on both sides.
    let ((ra, a_code), (rb, b_code)) = run_pairing(&alice, &bob, true, true).await;
    assert_eq!(a_code, b_code, "both screens show the same code");
    assert_eq!(a_code.len(), 6);
    let (PairingOutcome::Paired(seen_by_alice), PairingOutcome::Paired(seen_by_bob)) = (ra, rb)
    else {
        panic!("both users confirmed");
    };
    assert_eq!(seen_by_alice.device_id, bob.identity.device_id().as_str());
    assert_eq!(seen_by_bob.device_id, alice.identity.device_id().as_str());
    // Only now do the applications pin the keys.
    alice_trust.trust(bob.identity.spki_der(), "Bob").unwrap();
    bob_trust.trust(alice.identity.spki_der(), "Alice").unwrap();

    // Reconnect: the TLS key alone identifies the trusted peer.
    let (ca, cb) = tls_pair(&alice, &bob).await;
    let (bob_id, _, a_cfg) = authenticate(&ca);
    let (alice_id, _, b_cfg) = authenticate(&cb);
    assert_eq!(alice_trust.trust_of(&bob_id), TrustState::Trusted);
    assert_eq!(bob_trust.trust_of(&alice_id), TrustState::Trusted);

    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let content = common::pattern(300_000, 7);
    let f = common::write_file(src.path(), "secret.bin", &content);
    let sources = prepare_sources(&[f]).await.unwrap();
    let st = Tracker::detached(Direction::Send);
    let rt = Tracker::detached(Direction::Receive);
    let (s, r) = tokio::join!(
        send(ca.reader, ca.writer, &alice.peer, sources, a_cfg, &st),
        receive(
            cb.reader,
            cb.writer,
            &bob.peer,
            dst.path(),
            b_cfg,
            |_| async { Decision::Accept },
            &rt
        )
    );
    s.unwrap();
    r.unwrap();
    assert_eq!(
        std::fs::read(dst.path().join("secret.bin")).unwrap(),
        content
    );
}

#[tokio::test]
async fn declined_pairing_pins_nothing_on_either_side() {
    let alice = Device::new("Alice");
    let bob = Device::new("Bob");
    // Bob says the codes do not match.
    let ((ra, _), (rb, _)) = run_pairing(&alice, &bob, true, false).await;
    assert_eq!(ra, PairingOutcome::Declined { by: Origin::Peer });
    assert_eq!(rb, PairingOutcome::Declined { by: Origin::Local });
    // Alice declines.
    let ((ra, _), (rb, _)) = run_pairing(&alice, &bob, false, true).await;
    assert_eq!(ra, PairingOutcome::Declined { by: Origin::Local });
    assert_eq!(rb, PairingOutcome::Declined { by: Origin::Peer });
}

#[tokio::test]
async fn changed_key_is_a_different_unknown_device() {
    let alice = Device::new("Alice");
    let bob = Device::new("Bob");
    let mut alice_trust = TrustStore::in_memory();
    alice_trust.trust(bob.identity.spki_der(), "Bob").unwrap();

    // "Bob" reinstalls (or an impostor uses Bob's name) with a new key.
    let impostor = Device::new("Bob");
    let (ca, _cb) = tls_pair(&alice, &impostor).await;
    let (id, _, _) = authenticate(&ca);
    assert_ne!(&id, bob.identity.device_id());
    assert_eq!(alice_trust.trust_of(&id), TrustState::Unknown);
}

#[tokio::test]
async fn hello_claiming_another_identity_is_rejected() {
    let alice = Device::new("Alice");
    let bob = Device::new("Bob");
    let victim = Device::new("Carol");
    let (ca, cb) = tls_pair(&alice, &bob).await;
    let (_, _, a_cfg) = authenticate(&ca);
    let (_, _, b_cfg) = authenticate(&cb);

    // Alice's TLS key is her own, but her HELLO claims to be Carol (trusted by Bob).
    let mut lying = alice.peer.clone();
    lying.device_id = victim.identity.device_id().to_string();

    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let f = common::write_file(src.path(), "x.txt", b"hello");
    let sources = prepare_sources(&[f]).await.unwrap();
    let st = Tracker::detached(Direction::Send);
    let rt = Tracker::detached(Direction::Receive);
    let (s, r) = tokio::join!(
        send(ca.reader, ca.writer, &lying, sources, a_cfg, &st),
        receive(
            cb.reader,
            cb.writer,
            &bob.peer,
            dst.path(),
            b_cfg,
            |_| async { panic!("must not reach the user") },
            &rt
        )
    );
    assert_eq!(r.unwrap_err().code, ErrorCode::AuthenticationFailed);
    assert_eq!(s.unwrap_err().code, ErrorCode::AuthenticationFailed);
    assert!(common::tree(dst.path()).is_empty());
}

#[tokio::test]
async fn receiver_can_require_pairing() {
    let alice = Device::new("Alice");
    let bob = Device::new("Bob");
    let (ca, cb) = tls_pair(&alice, &bob).await;
    let (_, _, a_cfg) = authenticate(&ca);
    let (_, _, b_cfg) = authenticate(&cb);
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let f = common::write_file(src.path(), "x.txt", b"hello");
    let sources = prepare_sources(&[f]).await.unwrap();
    let st = Tracker::detached(Direction::Send);
    let rt = Tracker::detached(Direction::Receive);
    let (s, r) = tokio::join!(
        send(ca.reader, ca.writer, &alice.peer, sources, a_cfg, &st),
        receive(
            cb.reader,
            cb.writer,
            &bob.peer,
            dst.path(),
            b_cfg,
            |_| async { Decision::RequirePairing },
            &rt
        )
    );
    let s = s.unwrap_err();
    assert_eq!(
        (s.code, s.origin),
        (ErrorCode::PairingRequired, Origin::Peer)
    );
    assert_eq!(r.unwrap_err().code, ErrorCode::PairingRequired);
    assert!(common::tree(dst.path()).is_empty());
}
