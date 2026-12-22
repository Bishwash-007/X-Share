//! Transfer history survives restarts, groups by device, and can be cleared
//! without touching the files.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast;
use xshare_core::*;

struct Device {
    core: XShareCore,
    events: broadcast::Receiver<CoreEvent>,
    dir: tempfile::TempDir,
    store: Arc<MemorySecretStore>,
    name: &'static str,
}

fn config(name: &str) -> CoreConfig {
    let mut c = CoreConfig::new(name, Platform::Linux, "0.0.0-test");
    c.discovery_enabled = false;
    c
}

fn services(store: &Arc<MemorySecretStore>, dir: &Path) -> PlatformServices {
    PlatformServices {
        secret_store: store.clone(),
        data_dir: Some(dir.join("data")),
        app_storage_dir: Some(dir.to_path_buf()),
    }
}

async fn device(name: &'static str) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MemorySecretStore::default());
    let core = XShareCore::initialize(config(name), services(&store, dir.path()))
        .await
        .unwrap();
    Device {
        events: core.subscribe(),
        core,
        dir,
        store,
        name,
    }
}

impl Device {
    /// Shuts down and starts again with the same key and data.
    async fn restart(&mut self) {
        self.core.shutdown().await.unwrap();
        self.core =
            XShareCore::initialize(config(self.name), services(&self.store, self.dir.path()))
                .await
                .unwrap();
        self.events = self.core.subscribe();
    }

    async fn ended(&mut self, id: &TransferId) {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let listed = self
                    .core
                    .list_transfers(TransferFilter::Finished)
                    .await
                    .unwrap();
                if listed
                    .iter()
                    .any(|t| t.id == *id && t.ended_at_ms.is_some())
                {
                    return;
                }
                let _ = tokio::time::timeout(Duration::from_millis(50), self.events.recv()).await;
            }
        })
        .await
        .expect("transfer never showed up as finished");
    }
}

/// Alice sends `name` to Bob, who saves it in `dest`. Returns the source path.
async fn send(a: &mut Device, b: &mut Device, dest: &Path, name: &str) -> (TransferId, PathBuf) {
    let src = a.dir.path().join(name);
    std::fs::write(&src, name.as_bytes()).unwrap();
    let id = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: b.core.local_device().id,
            entries: vec![SourceEntry::File {
                source: SourceHandle::DesktopPath { path: src.clone() },
            }],
            allow_unpaired: true,
        })
        .await
        .unwrap();
    loop {
        if let Ok(CoreEvent::IncomingTransferRequested(s)) = b.events.recv().await
            && s.id == id
        {
            break;
        }
    }
    b.core
        .accept_transfer(
            id.clone(),
            ReceiveDestination::DesktopDirectory {
                path: dest.to_path_buf(),
            },
        )
        .await
        .unwrap();
    a.ended(&id).await;
    b.ended(&id).await;
    (id, src)
}

async fn connected() -> (Device, Device) {
    let (a, b) = (device("Alice").await, device("Bob").await);
    let info = b
        .core
        .start_receiving(ReceiveOptions {
            listen: Some("127.0.0.1:0".parse().unwrap()),
            announce: false,
        })
        .await
        .unwrap();
    a.core
        .connect_manual(ManualEndpoint {
            address: info.address,
        })
        .await
        .unwrap();
    (a, b)
}

#[tokio::test]
async fn finished_transfers_survive_a_restart_with_their_locations() {
    let (mut a, mut b) = connected().await;
    let dest = tempfile::tempdir().unwrap();
    let (id, src) = send(&mut a, &mut b, dest.path(), "notes.txt").await;

    a.restart().await;
    b.restart().await;

    let got = b.core.list_transfers(TransferFilter::All).await.unwrap();
    let t = got
        .iter()
        .find(|t| t.id == id)
        .expect("receiver remembers it");
    assert_eq!(t.state, TransferState::Completed);
    assert!(t.ended_at_ms.is_some());
    assert_eq!(t.peer.as_ref().unwrap().id, a.core.local_device().id);
    // The receiver reports the canonical path (/private/var on macOS).
    let saved = std::fs::canonicalize(dest.path().join("notes.txt")).unwrap();
    let got = std::fs::canonicalize(t.files[0].location.as_deref().unwrap()).unwrap();
    assert_eq!(got, saved);

    let sent = a
        .core
        .list_transfers(TransferFilter::Finished)
        .await
        .unwrap();
    let t = sent
        .iter()
        .find(|t| t.id == id)
        .expect("sender remembers it");
    assert_eq!(t.files[0].location.as_deref(), Some(src.to_str().unwrap()));
}

#[tokio::test]
async fn adapters_can_record_where_files_ended_up() {
    let (mut a, mut b) = connected().await;
    let dest = tempfile::tempdir().unwrap();
    let (id, _) = send(&mut a, &mut b, dest.path(), "photo.jpg").await;
    b.core
        .record_file_locations(
            id.clone(),
            vec![FileLocation {
                name: "photo.jpg".into(),
                location: "content://media/1".into(),
            }],
        )
        .await
        .unwrap();
    b.restart().await;
    let t = b
        .core
        .get_transfer(id)
        .await
        .unwrap()
        .expect("found after restart");
    assert_eq!(t.files[0].location.as_deref(), Some("content://media/1"));
}

#[tokio::test]
async fn clearing_history_keeps_the_files() {
    let (mut a, mut b) = connected().await;
    let dest = tempfile::tempdir().unwrap();
    let (first, _) = send(&mut a, &mut b, dest.path(), "one.txt").await;
    let (second, _) = send(&mut a, &mut b, dest.path(), "two.txt").await;

    b.core
        .forget_history(a.core.local_device().id)
        .await
        .unwrap();
    let left = b.core.list_transfers(TransferFilter::All).await.unwrap();
    assert!(
        left.iter().all(|t| t.id != first && t.id != second),
        "forgotten right away"
    );

    a.core.clear_history().await.unwrap();
    a.restart().await;
    assert!(
        a.core
            .list_transfers(TransferFilter::All)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(dest.path().join("one.txt").exists() && dest.path().join("two.txt").exists());
    assert!(a.dir.path().join("one.txt").exists(), "sources untouched");
}
