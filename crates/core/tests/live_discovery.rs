//! Discovery through the core API on the real network. Ignored by default
//! (needs multicast on the host): `cargo test -p xshare-core -- --ignored`.

use std::sync::Arc;
use std::time::Duration;

use xshare_core::*;

async fn core(name: &str, dir: &std::path::Path) -> XShareCore {
    XShareCore::initialize(
        CoreConfig::new(name, Platform::MacOs, "0.0.0-test"),
        PlatformServices {
            secret_store: Arc::new(MemorySecretStore::default()),
            data_dir: None,
            app_storage_dir: Some(dir.to_path_buf()),
        },
    )
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "uses the host network (mDNS)"]
async fn discover_then_send_through_the_api() {
    let dir = tempfile::tempdir().unwrap();
    let a = core("Live Alice", dir.path()).await;
    let b = core("Live Bob", dir.path()).await;
    let mut a_events = a.subscribe();
    let mut b_events = b.subscribe();
    let info = b
        .start_receiving(ReceiveOptions {
            listen: Some("0.0.0.0:0".parse().unwrap()),
            announce: true,
        })
        .await
        .unwrap();
    assert!(info.announced);
    a.start_discovery().await.unwrap();
    let bob_id = b.local_device().id;
    let found = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Ok(CoreEvent::DeviceDiscovered(d) | CoreEvent::DeviceUpdated(d)) =
                a_events.recv().await
                && d.id == bob_id
            {
                return d;
            }
        }
    })
    .await
    .expect("Bob was not discovered");
    assert_eq!(found.display_name, "Live Bob");
    assert_eq!(found.endpoint.unwrap().source, EndpointSource::Discovered);

    let src = dir.path().join("hello.txt");
    std::fs::write(&src, b"hello over mDNS").unwrap();
    let id = a
        .create_transfer(OutgoingTransferRequest {
            receiver_id: bob_id,
            entries: vec![SourceEntry::File {
                source: SourceHandle::DesktopPath { path: src },
            }],
            allow_unpaired: true,
        })
        .await
        .unwrap();
    let arrived = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Ok(CoreEvent::IncomingTransferRequested(s)) = b_events.recv().await {
                assert_eq!(s.id, id);
                return;
            }
        }
    })
    .await;
    if arrived.is_err() {
        let sender = a.get_transfer(id.clone()).await.unwrap();
        panic!(
            "request never arrived. discovered endpoint: {:?}; sender: {sender:#?}",
            a.list_devices().await.unwrap()
        );
    }
    let dest = tempfile::tempdir().unwrap();
    b.accept_transfer(
        id.clone(),
        ReceiveDestination::DesktopDirectory {
            path: dest.path().to_path_buf(),
        },
    )
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let s = a.get_transfer(id.clone()).await.unwrap().unwrap();
            if s.state.is_terminal() {
                assert_eq!(s.state, TransferState::Completed, "{:?}", s.error);
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(dest.path().join("hello.txt")).unwrap(),
        b"hello over mDNS"
    );
    b.stop_receiving().await.unwrap();
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}
