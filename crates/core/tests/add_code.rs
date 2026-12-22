//! Adding a device from its QR code: the code finds and connects to the
//! device and checks its key; it never pairs.

use std::sync::Arc;

use xshare_core::*;
use xshare_protocol::AddCode;

struct Device {
    core: XShareCore,
    _dir: tempfile::TempDir,
}

async fn device(name: &str) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let mut c = CoreConfig::new(name, Platform::Linux, "0.0.0-test");
    c.discovery_enabled = false;
    let services = PlatformServices {
        secret_store: Arc::new(MemorySecretStore::default()),
        data_dir: Some(dir.path().join("data")),
        app_storage_dir: Some(dir.path().to_path_buf()),
    };
    Device {
        core: XShareCore::initialize(c, services).await.unwrap(),
        _dir: dir,
    }
}

async fn listen(d: &Device) {
    d.core
        .start_receiving(ReceiveOptions {
            listen: Some("127.0.0.1:0".parse().unwrap()),
            announce: false,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn no_code_until_receiving() {
    let bob = device("Bob").await;
    let err = bob.core.my_add_code().unwrap_err();
    assert_eq!(err.code, CoreErrorCode::InvalidInput);
    assert!(bob.core.local_addresses().is_empty());
}

#[tokio::test]
async fn a_scanned_code_adds_that_device() {
    let (alice, bob) = (device("Alice").await, device("Bob").await);
    listen(&bob).await;
    let code = bob.core.my_add_code().unwrap();
    let parsed = AddCode::parse(&code).unwrap();
    assert_eq!(parsed.device_id, bob.core.local_device().id.0);
    assert_eq!(parsed.name.as_deref(), Some("Bob"));
    assert_eq!(
        bob.core.local_addresses(),
        vec![parsed.addresses[0].to_string()]
    );

    let added = alice.core.connect_from_code(&code).await.unwrap();
    assert_eq!(added.id, bob.core.local_device().id);
    // Found, not trusted: pairing still needs the code comparison.
    assert_ne!(added.trust, TrustState::Trusted);
}

#[tokio::test]
async fn a_code_for_another_key_is_refused_and_adds_nothing() {
    let (alice, bob, carol) = (
        device("Alice").await,
        device("Bob").await,
        device("Carol").await,
    );
    listen(&bob).await;
    let mut forged = AddCode::parse(&bob.core.my_add_code().unwrap()).unwrap();
    forged.device_id = carol.core.local_device().id.0;
    let err = alice
        .core
        .connect_from_code(&forged.to_uri())
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::AuthenticationFailed);
    assert_eq!(
        err.message,
        "This isn't the device in the code. Nothing was added."
    );
    assert!(alice.core.list_devices().await.unwrap().is_empty());
}

#[tokio::test]
async fn garbage_is_not_a_code() {
    let alice = device("Alice").await;
    let err = alice
        .core
        .connect_from_code("https://example.com")
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::InvalidInput);
    assert_eq!(err.message, "This isn't an XShare code.");
}

#[tokio::test]
async fn tries_the_next_address_when_one_is_unreachable() {
    let (alice, bob) = (device("Alice").await, device("Bob").await);
    listen(&bob).await;
    let mut code = AddCode::parse(&bob.core.my_add_code().unwrap()).unwrap();
    // A closed local port first: refused quickly.
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    code.addresses.insert(0, closed);
    let added = alice.core.connect_from_code(&code.to_uri()).await.unwrap();
    assert_eq!(added.id, bob.core.local_device().id);
}

/// A code can only point at this network (private, link-local or loopback
/// addresses). Connecting elsewhere would show this device's certificate,
/// and so its ID, to whoever runs that host.
#[tokio::test]
async fn a_code_pointing_off_the_local_network_is_refused_without_connecting() {
    let (alice, bob) = (device("Alice").await, device("Bob").await);
    listen(&bob).await;
    let mut code = AddCode::parse(&bob.core.my_add_code().unwrap()).unwrap();
    for public in ["203.0.113.7:47800", "8.8.8.8:47800", "[2001:db8::1]:47800"] {
        code.addresses = vec![public.parse().unwrap()];
        let started = std::time::Instant::now();
        let err = alice
            .core
            .connect_from_code(&code.to_uri())
            .await
            .unwrap_err();
        assert_eq!(err.code, CoreErrorCode::InvalidInput, "{public}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "{public} was tried"
        );
    }
    // A code mixing both keeps only the local addresses, and works.
    code.addresses = vec!["8.8.8.8:47800".parse().unwrap()];
    code.addresses.extend(
        AddCode::parse(&bob.core.my_add_code().unwrap())
            .unwrap()
            .addresses,
    );
    let added = alice.core.connect_from_code(&code.to_uri()).await.unwrap();
    assert_eq!(added.id, bob.core.local_device().id);
}
