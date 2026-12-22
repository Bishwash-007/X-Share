//! The bridge through the API the app sees (T-010, T-011): start, events,
//! commands, pairing and transfers between two bridges, platform discovery
//! reports, shutdown and restart. Runs on the host; the same code runs inside
//! the Android app.

use std::collections::HashMap;
use std::os::fd::IntoRawFd;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use xshare_ffi::{
    BridgeConfig, BridgeError, EventListener, OpenedFileDescriptor, SecretStorage, StorageError,
    TxtEntry, XShareBridge,
};

#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<Value>>,
    received: Mutex<Vec<(String, String)>>,
}

impl EventListener for Recorder {
    fn on_event(&self, event_json: String) {
        let v = serde_json::from_str(&event_json).expect("events are JSON");
        self.events.lock().unwrap().push(v);
    }

    fn on_files_received(&self, transfer_id: String, directory: String) {
        self.received.lock().unwrap().push((transfer_id, directory));
    }
}

impl Recorder {
    async fn wait_until<T>(&self, what: &str, mut f: impl FnMut(&[Value]) -> Option<T>) -> T {
        for _ in 0..400 {
            if let Some(t) = f(&self.events.lock().unwrap()) {
                return t;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("no {what}; got {:?}", self.events.lock().unwrap());
    }

    async fn wait_for(&self, ty: &str) -> Value {
        self.wait_until(ty, |events| {
            events.iter().find(|e| e["type"] == ty).cloned()
        })
        .await
    }

    async fn wait_for_state(&self, transfer_id: &str, state: &str) {
        self.wait_until(&format!("{transfer_id} -> {state}"), |events| {
            events
                .iter()
                .any(|e| {
                    e["type"] == "transferStateChanged"
                        && e["transferId"] == transfer_id
                        && e["to"] == state
                })
                .then_some(())
        })
        .await;
    }
}

/// Stands in for the app's Keystore-backed storage; shared across restarts.
#[derive(Default)]
struct TestSecrets(Mutex<HashMap<String, Vec<u8>>>);

impl SecretStorage for TestSecrets {
    fn load(&self, name: String) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.0.lock().unwrap().get(&name).cloned())
    }

    fn store(&self, name: String, secret: Vec<u8>) -> Result<(), StorageError> {
        self.0.lock().unwrap().insert(name, secret);
        Ok(())
    }

    fn delete(&self, name: String) -> Result<(), StorageError> {
        self.0.lock().unwrap().remove(&name);
        Ok(())
    }
}

struct Phone {
    bridge: Arc<XShareBridge>,
    events: Arc<Recorder>,
}

fn config(name: &str, dir: &tempfile::TempDir) -> BridgeConfig {
    BridgeConfig {
        display_name: name.into(),
        app_version: "0.0.0-test".into(),
        data_dir: dir.path().join("data").display().to_string(),
        storage_dir: dir.path().join("files").display().to_string(),
    }
}

fn code(e: BridgeError) -> String {
    let BridgeError::Core { json } = e;
    let v: Value = serde_json::from_str(&json).expect("errors are JSON");
    v["code"].as_str().unwrap().to_owned()
}

fn json(s: String) -> Value {
    serde_json::from_str(&s).expect("results are JSON")
}

fn start(name: &str, dir: &tempfile::TempDir, secrets: &Arc<TestSecrets>) -> Phone {
    let events = Arc::new(Recorder::default());
    // Constructed off any async runtime, as the app does from a worker thread.
    let bridge =
        XShareBridge::new(config(name, dir), secrets.clone(), events.clone()).expect("core starts");
    Phone { bridge, events }
}

/// The app's calls are awaited on the app's executor, not the bridge's.
fn app_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn id_of(p: &Phone) -> String {
    json(p.bridge.local_device().unwrap())["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn starts_emits_events_connects_and_shuts_down() {
    let (dir_a, dir_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let secrets_a = Arc::new(TestSecrets::default());
    let a = start("Phone", &dir_a, &secrets_a);
    let b = start("Laptop", &dir_b, &Arc::default());
    let first_id = id_of(&a);
    assert_eq!(first_id.len(), 64);
    assert_eq!(
        secrets_a.0.lock().unwrap().len(),
        1,
        "the identity key went to the app's storage"
    );

    let app = app_runtime();
    app.block_on(async {
        // A command and the event it emits.
        let info = json(
            b.bridge
                .start_receiving(Some("127.0.0.1:0".into()))
                .await
                .unwrap(),
        );
        let started = b.events.wait_for("receivingStarted").await;
        assert_eq!(started["port"], info["port"]);
        let snap = json(b.bridge.snapshot().await.unwrap());
        assert_eq!(snap["receiving"]["port"], info["port"]);
        assert_eq!(snap["local"]["displayName"], "Laptop");

        // A real TLS connection between two bridges; the ID comes from the key.
        let found = json(
            a.bridge
                .connect_manual(info["address"].as_str().unwrap().into())
                .await
                .unwrap(),
        );
        assert_eq!(found["id"], id_of(&b));
        assert_eq!(found["trust"], "unknown");
        let _ = a.events.wait_for("deviceDiscovered").await;

        // Typed errors cross the bridge as JSON.
        let err = a
            .bridge
            .start_receiving(Some("not an address".into()))
            .await
            .unwrap_err();
        assert_eq!(code(err), "INVALID_INPUT");

        // Shutdown: idempotent, and later calls fail cleanly instead of crashing.
        b.bridge.shutdown().await.unwrap();
        let _ = b.events.wait_for("receivingStopped").await;
        b.bridge.shutdown().await.unwrap();
        assert_eq!(
            code(b.bridge.list_devices().await.unwrap_err()),
            "INVALID_INPUT"
        );
        assert_eq!(code(b.bridge.local_device().unwrap_err()), "INVALID_INPUT");
        a.bridge.shutdown().await.unwrap();
    });

    // Restart in the same process (app reload) with the same storage: the
    // identity is loaded, not recreated.
    drop((a, b));
    let again = start("Phone", &dir_a, &secrets_a);
    assert_eq!(id_of(&again), first_id, "same identity after restart");
    app.block_on(async {
        again
            .bridge
            .start_receiving(Some("127.0.0.1:0".into()))
            .await
            .unwrap();
        let _ = again.events.wait_for("receivingStarted").await;
        again.bridge.shutdown().await.unwrap();
    });
}

fn opened(path: &std::path::Path, name: &str) -> OpenedFileDescriptor {
    OpenedFileDescriptor {
        fd: std::fs::File::open(path).unwrap().into_raw_fd(),
        display_name: name.into(),
    }
}

#[test]
fn pairs_sends_descriptors_and_hands_over_received_files() {
    let (dir_a, dir_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = start("Phone", &dir_a, &Arc::default());
    let b = start("Laptop", &dir_b, &Arc::default());
    let (a_id, b_id) = (id_of(&a), id_of(&b));
    let src = tempfile::tempdir().unwrap();
    let content = (0..500_000u32).map(|i| (i % 251) as u8).collect::<Vec<_>>();
    let blob = src.path().join("provider-blob-1");
    std::fs::write(&blob, &content).unwrap();

    app_runtime().block_on(async {
        let info = json(
            b.bridge
                .start_receiving(Some("127.0.0.1:0".into()))
                .await
                .unwrap(),
        );
        a.bridge
            .connect_manual(info["address"].as_str().unwrap().into())
            .await
            .unwrap();

        // Pairing: both sides see the same code and confirm.
        let challenge = json(a.bridge.begin_pairing(b_id.clone()).await.unwrap());
        let requested = b.events.wait_for("pairingRequested").await;
        assert_eq!(requested["code"], challenge["code"]);
        let pending = json(b.bridge.snapshot().await.unwrap());
        assert_eq!(pending["pendingPairings"][0]["code"], challenge["code"]);
        let (ra, rb) = tokio::join!(
            a.bridge.confirm_pairing(b_id.clone(), true),
            b.bridge.confirm_pairing(a_id.clone(), true),
        );
        assert_eq!(json(ra.unwrap())["type"], "paired");
        assert_eq!(json(rb.unwrap())["type"], "paired");

        // Send through descriptors; the receiver accepts into its own folder.
        let id = a
            .bridge
            .send_files(b_id.clone(), vec![opened(&blob, "Holiday.jpg")], false)
            .await
            .unwrap();
        let offer = b.events.wait_for("incomingTransferRequested").await;
        assert_eq!(offer["id"], id.as_str());
        assert_eq!(offer["files"][0]["name"], "Holiday.jpg");
        b.bridge.accept_transfer(id.clone()).await.unwrap();
        a.events.wait_for_state(&id, "completed").await;
        b.events.wait_for_state(&id, "completed").await;
        let received = b
            .events
            .wait_until("files handed over", |_| {
                b.events.received.lock().unwrap().first().cloned()
            })
            .await;
        assert_eq!(received.0, id);
        let dir = std::path::Path::new(&received.1);
        assert!(dir.starts_with(dir_b.path()), "app-private folder");
        assert_eq!(std::fs::read(dir.join("Holiday.jpg")).unwrap(), content);

        // A declined transfer hands nothing over and leaves no folder behind.
        let declined = a
            .bridge
            .send_files(b_id.clone(), vec![opened(&blob, "Second.jpg")], false)
            .await
            .unwrap();
        b.events
            .wait_until("second request", |events| {
                events
                    .iter()
                    .any(|e| {
                        e["type"] == "incomingTransferRequested" && e["id"] == declined.as_str()
                    })
                    .then_some(())
            })
            .await;
        b.bridge.reject_transfer(declined.clone()).await.unwrap();
        a.events.wait_for_state(&declined, "rejected").await;
        assert_eq!(b.events.received.lock().unwrap().len(), 1);
        assert!(!dir_b.path().join("files/incoming").join(&declined).exists());

        // Bad input is refused without touching the filesystem or leaking fds.
        let bad = a
            .bridge
            .send_files(
                b_id.clone(),
                vec![
                    opened(&blob, "ok.jpg"),
                    OpenedFileDescriptor {
                        fd: -1,
                        display_name: "x".into(),
                    },
                ],
                false,
            )
            .await
            .unwrap_err();
        assert_eq!(code(bad), "INVALID_INPUT");
        assert_eq!(
            code(
                b.bridge
                    .accept_transfer("../escape".into())
                    .await
                    .unwrap_err()
            ),
            "INVALID_INPUT"
        );

        let snap = json(a.bridge.snapshot().await.unwrap());
        let states: Vec<_> = snap["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["state"].as_str().unwrap().to_owned())
            .collect();
        assert!(states.contains(&"completed".to_owned()));
        a.bridge.shutdown().await.unwrap();
        b.bridge.shutdown().await.unwrap();
    });
}

#[test]
fn platform_discovery_reports_reach_the_core() {
    let (dir_a, dir_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = start("Phone", &dir_a, &Arc::default());
    let b = start("Laptop", &dir_b, &Arc::default());
    let ann = json(b.bridge.announcement(47800).unwrap());
    assert_eq!(ann["serviceType"], "_xshare._tcp");
    let txt: Vec<TxtEntry> = ann["txt"]
        .as_array()
        .unwrap()
        .iter()
        .map(|kv| TxtEntry {
            key: kv[0].as_str().unwrap().into(),
            value: Some(kv[1].as_str().unwrap().as_bytes().to_vec()),
        })
        .collect();
    let found = a
        .bridge
        .report_discovered(
            ann["instanceName"].as_str().unwrap().into(),
            47800,
            vec!["192.168.1.20".into(), "not-an-ip".into()],
            txt,
        )
        .unwrap();
    assert_eq!(found, Some(id_of(&b)));
    app_runtime().block_on(async {
        let d = a.events.wait_for("deviceDiscovered").await;
        assert_eq!(d["displayName"], "Laptop");
        a.bridge.report_lost(id_of(&b)).unwrap();
        let _ = a.events.wait_for("deviceLost").await;
    });
    let err = a
        .bridge
        .report_discovered("xshare-0000".into(), 1, vec![], vec![])
        .unwrap_err();
    assert_eq!(code(err), "INVALID_INPUT");
}
