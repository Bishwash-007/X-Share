//! Folders: everything inside arrives under the folder's name with its
//! subfolders; links are skipped; an empty folder is refused.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::broadcast;
use xshare_core::*;

struct Device {
    core: XShareCore,
    events: broadcast::Receiver<CoreEvent>,
    _dir: tempfile::TempDir,
}

async fn device(name: &str) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let mut c = CoreConfig::new(name, Platform::Linux, "0.0.0-test");
    c.discovery_enabled = false;
    let core = XShareCore::initialize(
        c,
        PlatformServices {
            secret_store: Arc::new(MemorySecretStore::default()),
            data_dir: Some(dir.path().join("data")),
            app_storage_dir: Some(dir.path().to_path_buf()),
        },
    )
    .await
    .unwrap();
    Device {
        events: core.subscribe(),
        core,
        _dir: dir,
    }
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

/// Sends `entries` from Alice; Bob accepts into `dest`. Returns the final state.
async fn send(
    a: &mut Device,
    b: &mut Device,
    entries: Vec<SourceEntry>,
    dest: &Path,
) -> TransferState {
    let id = a
        .core
        .create_transfer(OutgoingTransferRequest {
            receiver_id: b.core.local_device().id,
            entries,
            allow_unpaired: true,
        })
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match a.events.try_recv() {
                Ok(CoreEvent::TransferStateChanged {
                    transfer_id, to, ..
                }) if transfer_id == id && to.is_terminal() => {
                    return to;
                }
                Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => {}
            }
            if let Ok(CoreEvent::IncomingTransferRequested(s)) = b.events.try_recv()
                && s.id == id
            {
                b.core
                    .accept_transfer(
                        id.clone(),
                        ReceiveDestination::DesktopDirectory {
                            path: dest.to_path_buf(),
                        },
                    )
                    .await
                    .unwrap();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("transfer did not end")
}

fn folder(path: &Path) -> SourceEntry {
    SourceEntry::Directory {
        source: SourceHandle::DesktopPath {
            path: path.to_path_buf(),
        },
    }
}

#[tokio::test]
async fn a_folder_arrives_with_its_subfolders() {
    let (mut a, mut b) = connected().await;
    let src = tempfile::tempdir().unwrap();
    let trip = src.path().join("Trip");
    std::fs::create_dir_all(trip.join("day 1/raw")).unwrap();
    std::fs::write(trip.join("notes.txt"), b"notes").unwrap();
    std::fs::write(trip.join("day 1/a.jpg"), b"photo a").unwrap();
    std::fs::write(trip.join("day 1/raw/b.dng"), b"raw b").unwrap();
    let dest = tempfile::tempdir().unwrap();

    let state = send(&mut a, &mut b, vec![folder(&trip)], dest.path()).await;

    assert_eq!(state, TransferState::Completed);
    let got = dest.path().join("Trip");
    assert_eq!(std::fs::read(got.join("notes.txt")).unwrap(), b"notes");
    assert_eq!(std::fs::read(got.join("day 1/a.jpg")).unwrap(), b"photo a");
    assert_eq!(
        std::fs::read(got.join("day 1/raw/b.dng")).unwrap(),
        b"raw b"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn links_inside_a_folder_are_skipped() {
    let (mut a, mut b) = connected().await;
    let src = tempfile::tempdir().unwrap();
    let secret = src.path().join("secret.txt");
    std::fs::write(&secret, b"not for sending").unwrap();
    let box_dir = src.path().join("Box");
    std::fs::create_dir(&box_dir).unwrap();
    std::fs::write(box_dir.join("real.txt"), b"real").unwrap();
    std::os::unix::fs::symlink(&secret, box_dir.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(src.path(), box_dir.join("loop")).unwrap();
    let dest = tempfile::tempdir().unwrap();

    let state = send(&mut a, &mut b, vec![folder(&box_dir)], dest.path()).await;

    assert_eq!(state, TransferState::Completed);
    assert!(dest.path().join("Box/real.txt").exists());
    assert!(!dest.path().join("Box/link.txt").exists());
    assert!(!dest.path().join("Box/loop").exists());
}

#[tokio::test]
async fn an_empty_folder_is_refused() {
    let (mut a, mut b) = connected().await;
    let src = tempfile::tempdir().unwrap();
    let empty = src.path().join("Empty");
    std::fs::create_dir_all(empty.join("also empty")).unwrap();
    let dest = tempfile::tempdir().unwrap();

    let state = send(&mut a, &mut b, vec![folder(&empty)], dest.path()).await;

    assert_eq!(state, TransferState::Failed);
}

#[tokio::test]
async fn opened_files_may_carry_folder_names() {
    // How the phone sends a folder: each file opened, named with its path.
    let (mut a, mut b) = connected().await;
    let src = tempfile::tempdir().unwrap();
    let p = src.path().join("x");
    std::fs::write(&p, b"inside").unwrap();
    let id = a
        .core
        .create_transfer_from_opened(
            b.core.local_device().id,
            vec![OpenedSource {
                file: std::fs::File::open(&p).unwrap(),
                display_name: "Album/sub/x.jpg".into(),
            }],
            true,
        )
        .await
        .unwrap();
    let dest = tempfile::tempdir().unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(CoreEvent::IncomingTransferRequested(s)) = b.events.recv().await
                && s.id == id
            {
                break;
            }
        }
    })
    .await
    .expect("Bob was never asked");
    b.core
        .accept_transfer(
            id.clone(),
            ReceiveDestination::DesktopDirectory {
                path: dest.path().to_path_buf(),
            },
        )
        .await
        .unwrap();
    let end = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(CoreEvent::TransferStateChanged {
                transfer_id, to, ..
            }) = a.events.recv().await
                && transfer_id == id
                && to.is_terminal()
            {
                return to;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(end, TransferState::Completed);
    assert_eq!(
        std::fs::read(dest.path().join("Album/sub/x.jpg")).unwrap(),
        b"inside"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn names_that_cannot_be_sent_are_skipped_not_fatal() {
    // macOS puts "Icon\r" in folders with a custom icon; "?" is not allowed on Windows.
    let (mut a, mut b) = connected().await;
    let src = tempfile::tempdir().unwrap();
    let dir = src.path().join("Mixed");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("ok.txt"), b"ok").unwrap();
    std::fs::write(dir.join("Icon\r"), b"").unwrap();
    std::fs::write(dir.join("what?.txt"), b"q").unwrap();
    let dest = tempfile::tempdir().unwrap();
    let mut warnings = a.core.subscribe();

    let state = send(&mut a, &mut b, vec![folder(&dir)], dest.path()).await;

    assert_eq!(state, TransferState::Completed);
    assert!(dest.path().join("Mixed/ok.txt").exists());
    assert_eq!(
        std::fs::read_dir(dest.path().join("Mixed"))
            .unwrap()
            .count(),
        1
    );
    let mut skipped = None;
    while let Ok(e) = warnings.try_recv() {
        if let CoreEvent::CoreWarning { code, message } = e
            && code == "FOLDER_ITEMS_SKIPPED"
        {
            skipped = Some(message);
        }
    }
    assert!(skipped.expect("no skip warning").contains('2'));
}

#[tokio::test]
async fn opened_folder_items_with_bad_names_are_skipped() {
    let (mut a, mut b) = connected().await;
    let src = tempfile::tempdir().unwrap();
    let p = src.path().join("x");
    std::fs::write(&p, b"fine").unwrap();
    let open = |name: &str| OpenedSource {
        file: std::fs::File::open(&p).unwrap(),
        display_name: name.into(),
    };
    let id = a
        .core
        .create_transfer_from_opened(
            b.core.local_device().id,
            vec![open("Album/ok.jpg"), open("Album/b?d.jpg")],
            true,
        )
        .await
        .unwrap();
    let dest = tempfile::tempdir().unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(CoreEvent::IncomingTransferRequested(s)) = b.events.recv().await
                && s.id == id
            {
                break;
            }
        }
    })
    .await
    .expect("Bob was never asked");
    b.core
        .accept_transfer(
            id.clone(),
            ReceiveDestination::DesktopDirectory {
                path: dest.path().to_path_buf(),
            },
        )
        .await
        .unwrap();
    let end = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(CoreEvent::TransferStateChanged {
                transfer_id, to, ..
            }) = a.events.recv().await
                && transfer_id == id
                && to.is_terminal()
            {
                return to;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(end, TransferState::Completed);
    assert!(dest.path().join("Album/ok.jpg").exists());
    assert!(!dest.path().join("Album/b?d.jpg").exists());
}
