//! T-008: the desktop adapter end to end without a window. Two adapters with
//! in-memory keys talk over loopback; events arrive through the same emitter
//! the webview uses.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc;
use xshare_core::{CoreErrorCode, MemorySecretStore, TransferState};
use xshare_desktop_lib::{DesktopState, EVENT_CORE, Environment, Settings};

struct App {
    state: Arc<DesktopState>,
    events: mpsc::UnboundedReceiver<(String, Value)>,
    dir: tempfile::TempDir,
}

async fn app(name: &str) -> App {
    app_with(name, "127.0.0.1:0", false).await
}

async fn app_with(name: &str, listen: &str, discovery: bool) -> App {
    let dir = tempfile::tempdir().unwrap();
    let downloads = dir.path().join("Downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    let mut settings = Settings::defaults(Some(downloads), None);
    settings.display_name = name.into();
    let (tx, events) = mpsc::unbounded_channel();
    let env = Environment {
        profile: name.to_lowercase(),
        data_dir: dir.path().join("data"),
        secret_store: Arc::new(MemorySecretStore::default()),
        listen: vec![listen.parse().unwrap()],
        discovery,
        default_settings: settings,
    };
    let state = DesktopState::start(
        env,
        Arc::new(move |name: &str, payload: Value| {
            let _ = tx.send((name.to_owned(), payload));
        }),
    )
    .await
    .unwrap();
    App { state, events, dir }
}

impl App {
    async fn event(&mut self, ty: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let (name, v) = self.events.recv().await.expect("emitter closed");
                if name == EVENT_CORE && v["type"] == ty {
                    return v;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no {ty} event"))
    }

    async fn wait_terminal(&self, id: &str) -> TransferState {
        for _ in 0..200 {
            let snap = self.state.snapshot().await.unwrap();
            if let Some(t) = snap.transfers.iter().find(|t| t.id.0 == id)
                && t.state.is_terminal()
            {
                return t.state;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("transfer {id} did not finish");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_accept_into_default_folder_and_retry() {
    let a = app("Alice").await;
    let mut b = app("Bob").await;
    let b_snap = b.state.snapshot().await.unwrap();
    let address = b_snap.receiving.expect("visible by default").address;
    let bob = a.state.connect_manual(address).await.unwrap();
    assert_eq!(bob.id, b_snap.local.id);

    let file = a.dir.path().join("notes.txt");
    std::fs::write(&file, b"from the desktop adapter").unwrap();
    let info = DesktopState::describe_files(std::slice::from_ref(&file));
    assert_eq!(
        (info[0].name.as_str(), info[0].size, info[0].is_dir),
        ("notes.txt", 24, false)
    );

    let err = a
        .state
        .send_files(bob.id.clone(), vec![file.clone()], false)
        .await
        .unwrap_err();
    assert_eq!(err.code, CoreErrorCode::PairingRequired);

    let id = a
        .state
        .send_files(bob.id.clone(), vec![file.clone()], true)
        .await
        .unwrap();
    let ev = b.event("incomingTransferRequested").await;
    assert_eq!(ev["id"], id.0.as_str());
    assert_eq!(ev["files"][0]["name"], "notes.txt");
    b.state.accept_transfer(id.clone(), None).await.unwrap();
    assert_eq!(a.wait_terminal(&id.0).await, TransferState::Completed);
    assert_eq!(b.wait_terminal(&id.0).await, TransferState::Completed);
    let saved: PathBuf = b.dir.path().join("Downloads/notes.txt");
    assert_eq!(std::fs::read(saved).unwrap(), b"from the desktop adapter");

    // Retry starts a new transfer with the same files.
    let again = a.state.retry_transfer(id.clone()).await.unwrap();
    assert_ne!(again, id);
    b.event("incomingTransferRequested").await;
    b.state.reject_transfer(again.clone()).await.unwrap();
    assert_eq!(a.wait_terminal(&again.0).await, TransferState::Rejected);

    // A folder goes as a folder, subfolders included.
    let trip = tempfile::tempdir().unwrap();
    let src = trip.path().join("Trip");
    std::fs::create_dir_all(src.join("day 1")).unwrap();
    std::fs::write(src.join("day 1/a.txt"), b"inside a folder").unwrap();
    let folder = a.state.send_files(bob.id, vec![src], true).await.unwrap();
    b.event("incomingTransferRequested").await;
    b.state.accept_transfer(folder.clone(), None).await.unwrap();
    assert_eq!(a.wait_terminal(&folder.0).await, TransferState::Completed);
    let got = b.dir.path().join("Downloads/Trip/day 1/a.txt");
    assert_eq!(std::fs::read(got).unwrap(), b"inside a folder");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_restart_keeps_identity_and_visibility_toggles() {
    let a = app("Alice").await;
    let before = a.state.snapshot().await.unwrap();
    assert!(before.receiving.is_some());

    assert!(a.state.set_visible(false).await.unwrap().is_none());
    assert!(a.state.snapshot().await.unwrap().receiving.is_none());
    assert!(a.state.set_visible(true).await.unwrap().is_some());

    let mut s = before.settings.clone();
    s.display_name = "Alice Studio".into();
    let after = a.state.update_settings(s.clone()).await.unwrap();
    assert_eq!(after.local.display_name, "Alice Studio");
    assert_eq!(after.local.id, before.local.id, "same key after restart");
    assert!(after.receiving.is_some(), "still visible after restart");

    let mut bad = s.clone();
    bad.receive_dir = a.dir.path().join("missing");
    let err = a.state.update_settings(bad).await.unwrap_err();
    assert_eq!(err.code, CoreErrorCode::StorageUnavailable);
    let mut bad = s;
    bad.display_name = "   ".into();
    assert!(a.state.update_settings(bad).await.is_err());
    let snap = a.state.snapshot().await.unwrap();
    assert_eq!(
        snap.settings.display_name, "Alice Studio",
        "rejected settings change nothing"
    );
    assert_eq!(snap.local.display_name, "Alice Studio");
    a.state.shutdown().await;
    a.state.shutdown().await;
}

/// As the real app runs: discovery on, listening on every interface, pairing
/// with the device as discovered. Uses the host network, so ignored by
/// default: `cargo test -p xshare-desktop --test adapter -- --ignored`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "uses the host network (mDNS)"]
async fn live_pairing_codes_match_on_both_screens() {
    let mut a = app_with("Alice", "0.0.0.0:0", true).await;
    let mut b = app_with("Bob", "0.0.0.0:0", true).await;
    let b_id = b.state.snapshot().await.unwrap().local.id;
    let a_id = a.state.snapshot().await.unwrap().local.id;
    for _ in 0..100 {
        let devices = a.state.snapshot().await.unwrap().devices;
        if devices.iter().any(|d| d.id == b_id && d.endpoint.is_some()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let seen = a.state.snapshot().await.unwrap().devices;
    let bob = seen
        .iter()
        .find(|d| d.id == b_id)
        .expect("Alice discovers Bob");
    eprintln!("Bob as discovered: {:?}", bob.endpoint);
    let shown_a = a.state.begin_pairing(b_id.clone()).await.unwrap();
    let shown_b = b.event("pairingRequested").await;
    eprintln!(
        "Alice shows {} / Bob shows {}",
        shown_a.code, shown_b["code"]
    );
    assert_eq!(
        shown_b["code"],
        shown_a.code.as_str(),
        "both screens show one code"
    );
    assert_eq!(shown_b["deviceId"], a_id.0.as_str());
    let (ra, rb) = tokio::join!(
        a.state.confirm_pairing(b_id.clone(), true),
        b.state.confirm_pairing(a_id.clone(), true),
    );
    assert!(ra.is_ok() && rb.is_ok(), "{ra:?} {rb:?}");
    let _ = a.event("pairingCompleted").await;
}
