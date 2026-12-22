//! The XShare core for mobile apps, exposed through [UniFFI] (ADR-003).
//!
//! This crate is an adapter only: it owns no protocol, networking or transfer
//! logic. It forwards calls to [`XShareCore`] and its events to the app.
//!
//! - **One contract with desktop.** Results and events cross the bridge as the
//!   same camelCase JSON the Tauri bridge sends (`@xshare/types`), so the app
//!   reuses those TypeScript types instead of a second hand-kept model.
//! - **Own runtime.** The bridge owns a multi-threaded Tokio runtime. Async
//!   methods run their work there and the foreign side just awaits the result
//!   (a Kotlin `suspend` function), so no UniFFI async runtime feature is used.
//! - **Events.** The app passes an [`EventListener`]; every core event is
//!   delivered to it as JSON, on a bridge thread (never the UI thread).
//! - **Keys.** The identity key is kept by the app's [`SecretStorage`]
//!   (Android: encrypted with a non-exportable Android Keystore key).
//! - **Files.** Outgoing files arrive as file descriptors the app opened
//!   ([`XShareBridge::send_files`]). Incoming transfers are saved into a fresh
//!   app-private folder per transfer; when one completes,
//!   [`EventListener::on_files_received`] hands the folder to the app, which
//!   moves the files where the user can see them.
//! - **Discovery.** The platform's own service (Android NSD) browses and
//!   announces; it reports what it finds through
//!   [`XShareBridge::report_discovered`] for the core to validate (ADR-005).
//!
//! [UniFFI]: https://mozilla.github.io/uniffi-rs/

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tokio::runtime::Runtime;
use tokio::sync::broadcast::error::RecvError;
use xshare_core::{
    CoreConfig, CoreError, CoreErrorCode, CoreEvent, DeviceId, DeviceSummary,
    ExternalServiceRecord, FileLocation, LocalDevice, ManualEndpoint, OpenedSource,
    PairingChallenge, PairingConfirmation, Platform, PlatformServices, ReceiveDestination,
    ReceiveOptions, ReceivingInfo, TransferFilter, TransferId, TransferSnapshot, TransferState,
    XShareCore,
};
use xshare_identity::IdentityError;
use zeroize::Zeroizing;

uniffi::setup_scaffolding!();

/// Receives core events. Implemented by the app (Kotlin/Swift).
#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    /// One event as JSON (`CoreEvent` in `@xshare/types`). A `{"type":"resync"}`
    /// event means some were missed: re-read state with [`XShareBridge::snapshot`].
    fn on_event(&self, event_json: String);

    /// An accepted incoming transfer completed and was verified. Its files are
    /// in `directory` (app-private, created for this transfer only). The app
    /// moves them where the user can see them, then deletes the folder.
    fn on_files_received(&self, transfer_id: String, directory: String);
}

/// Where one received file ended up on this device.
#[derive(Debug, Clone, uniffi::Record)]
pub struct FileLocationRecord {
    /// The file's name in the transfer.
    pub name: String,
    /// Content URI or path.
    pub location: String,
}

/// Keeps the identity private key. Implemented by the app; must never store
/// the secret in plaintext (Android: AES-GCM with an Android Keystore key).
#[uniffi::export(with_foreign)]
pub trait SecretStorage: Send + Sync {
    /// The secret called `name`, or `None` if there is none.
    fn load(&self, name: String) -> Result<Option<Vec<u8>>, StorageError>;
    /// Stores (or replaces) a secret.
    fn store(&self, name: String, secret: Vec<u8>) -> Result<(), StorageError>;
    /// Deletes a secret; deleting an absent one succeeds.
    fn delete(&self, name: String) -> Result<(), StorageError>;
}

/// A [`SecretStorage`] failure.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum StorageError {
    /// The platform store failed.
    #[error("{reason}")]
    Failed {
        /// What went wrong (never contains the secret). Not `message`, which
        /// would clash with Kotlin's `Throwable.message`.
        reason: String,
    },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for StorageError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { reason: e.reason }
    }
}

/// An error from the core, carried as its JSON form (`CoreError` in
/// `@xshare/types`: `{ "code": ..., "message": ... }`).
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum BridgeError {
    /// See `json` for the code and message.
    #[error("{json}")]
    Core {
        /// `{"code": "...", "message": "..."}`
        json: String,
    },
}

impl From<CoreError> for BridgeError {
    fn from(e: CoreError) -> Self {
        Self::Core { json: to_json(&e) }
    }
}

fn invalid(message: &str) -> BridgeError {
    CoreError::new(CoreErrorCode::InvalidInput, message).into()
}

fn to_json<T: Serialize>(value: &T) -> String {
    // The core's types always serialize; a failure here is a bug in them.
    serde_json::to_string(value).expect("core types serialize to JSON")
}

/// Settings for [`XShareBridge::new`].
#[derive(Debug, Clone, uniffi::Record)]
pub struct BridgeConfig {
    /// Name shown to other devices.
    pub display_name: String,
    /// App version sent to peers.
    pub app_version: String,
    /// App-private folder for the trust store (public keys only).
    pub data_dir: String,
    /// App-private folder under which incoming transfers are saved.
    pub storage_dir: String,
}

/// A file the app opened for sending.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OpenedFileDescriptor {
    /// A readable descriptor whose ownership passes to the bridge (Android:
    /// `ParcelFileDescriptor.detachFd()`); the bridge closes it.
    pub fd: i32,
    /// The name the platform reports for the file.
    pub display_name: String,
}

/// One DNS-SD TXT entry as received.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TxtEntry {
    /// Key.
    pub key: String,
    /// Value; `None` for a key without `=`.
    pub value: Option<Vec<u8>>,
}

/// Everything the app shows, in one read (after start or a `resync`).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    local: LocalDevice,
    receiving: Option<ReceivingInfo>,
    devices: Vec<DeviceSummary>,
    transfers: Vec<TransferSnapshot>,
    pending_pairings: Vec<PairingChallenge>,
}

struct Shared {
    core: Mutex<Option<XShareCore>>,
    receiving: Mutex<Option<ReceivingInfo>>,
    /// Folder each accepted incoming transfer is saved into.
    accepted: Mutex<HashMap<String, PathBuf>>,
}

/// The core, running inside the app process.
#[derive(uniffi::Object)]
pub struct XShareBridge {
    runtime: Runtime,
    shared: Arc<Shared>,
    incoming_root: PathBuf,
}

impl std::fmt::Debug for XShareBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("XShareBridge").finish_non_exhaustive()
    }
}

#[uniffi::export]
impl XShareBridge {
    /// Starts the core and begins delivering its events to `listener`.
    /// Blocks while the core starts (call it off the UI thread).
    #[uniffi::constructor]
    pub fn new(
        config: BridgeConfig,
        secrets: Arc<dyn SecretStorage>,
        listener: Arc<dyn EventListener>,
    ) -> Result<Arc<Self>, BridgeError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("xshare-core")
            .enable_all()
            .build()
            .map_err(|e| invalid(&format!("could not start the runtime: {e}")))?;
        let incoming_root = PathBuf::from(&config.storage_dir).join("incoming");
        std::fs::create_dir_all(&incoming_root)
            .map_err(|e| invalid(&format!("could not create the receive folder: {e}")))?;
        let mut core_config =
            CoreConfig::new(config.display_name, mobile_platform(), config.app_version);
        // The core's mDNS stays off: the platform service discovers (ADR-005).
        core_config.discovery_enabled = false;
        let services = PlatformServices {
            secret_store: Arc::new(ForeignSecrets(secrets)),
            data_dir: Some(PathBuf::from(config.data_dir)),
            app_storage_dir: Some(incoming_root.clone()),
        };
        let core = runtime.block_on(XShareCore::initialize(core_config, services))?;
        let shared = Arc::new(Shared {
            core: Mutex::new(Some(core.clone())),
            receiving: Mutex::new(None),
            accepted: Mutex::new(HashMap::new()),
        });
        let mut events = core.subscribe();
        let state = Arc::clone(&shared);
        runtime.spawn(async move {
            loop {
                match events.recv().await {
                    Ok(event) => {
                        listener.on_event(to_json(&event));
                        state.observe(&event, listener.as_ref());
                    }
                    Err(RecvError::Lagged(_)) => {
                        listener.on_event(r#"{"type":"resync"}"#.to_owned());
                    }
                    Err(RecvError::Closed) => return,
                }
            }
        });
        Ok(Arc::new(Self {
            runtime,
            shared,
            incoming_root,
        }))
    }

    /// This device (`LocalDevice` JSON).
    pub fn local_device(&self) -> Result<String, BridgeError> {
        Ok(to_json(&self.core()?.local_device()))
    }

    /// Everything the app shows: `{ local, receiving, devices, transfers,
    /// pendingPairings }`.
    pub async fn snapshot(&self) -> Result<String, BridgeError> {
        let core = self.core()?;
        let receiving = lock(&self.shared.receiving).clone();
        let snapshot = self
            .run(async move {
                Ok(Snapshot {
                    local: core.local_device(),
                    receiving,
                    devices: core.list_devices().await?,
                    transfers: core.list_transfers(TransferFilter::All).await?,
                    pending_pairings: core.pending_pairings(),
                })
            })
            .await?;
        Ok(to_json(&snapshot))
    }

    /// Known devices (`DeviceSummary[]` JSON).
    pub async fn list_devices(&self) -> Result<String, BridgeError> {
        let core = self.core()?;
        let devices = self.run(async move { core.list_devices().await }).await?;
        Ok(to_json(&devices))
    }

    /// Starts listening for pairing and transfers (`ReceivingInfo` JSON).
    /// `listen` is `ip:port`; `None` uses the core default. Announcing is the
    /// platform's job: see [`Self::announcement`].
    pub async fn start_receiving(&self, listen: Option<String>) -> Result<String, BridgeError> {
        let listen = match listen {
            Some(a) => Some(
                a.parse::<SocketAddr>()
                    .map_err(|_| invalid("listen address must be ip:port"))?,
            ),
            None => None,
        };
        let core = self.core()?;
        let info = self
            .run(async move {
                core.start_receiving(ReceiveOptions {
                    listen,
                    announce: false,
                })
                .await
            })
            .await?;
        *lock(&self.shared.receiving) = Some(info.clone());
        Ok(to_json(&info))
    }

    /// Stops listening.
    pub async fn stop_receiving(&self) -> Result<(), BridgeError> {
        let core = self.core()?;
        self.run(async move { core.stop_receiving().await }).await?;
        *lock(&self.shared.receiving) = None;
        Ok(())
    }

    /// The DNS-SD record to publish while receiving on `port`
    /// (`ServiceAnnouncement` JSON: `{ serviceType, instanceName, port, txt }`).
    pub fn announcement(&self, port: u16) -> Result<String, BridgeError> {
        Ok(to_json(&self.core()?.announcement(port)))
    }

    /// A service found by the platform's discovery. Returns the claimed device
    /// ID, or `None` for this device's own announcement. Invalid records are
    /// `INVALID_INPUT` errors (ignore them).
    pub fn report_discovered(
        &self,
        instance_name: String,
        port: u16,
        addresses: Vec<String>,
        txt: Vec<TxtEntry>,
    ) -> Result<Option<String>, BridgeError> {
        let addresses = addresses
            .iter()
            .filter_map(|a| a.parse::<IpAddr>().ok())
            .collect();
        let record = ExternalServiceRecord {
            instance_name,
            port,
            addresses,
            txt: txt.into_iter().map(|e| (e.key, e.value)).collect(),
        };
        Ok(self.core()?.report_discovered(record)?.map(|id| id.0))
    }

    /// A device reported by [`Self::report_discovered`] went away.
    pub fn report_lost(&self, device_id: String) -> Result<(), BridgeError> {
        self.core()?.report_lost(&DeviceId(device_id));
        Ok(())
    }

    /// Connects to `ip:port`, verifies the device's key over TLS, and returns
    /// it (`DeviceSummary` JSON). Not trusted until paired.
    pub async fn connect_manual(&self, address: String) -> Result<String, BridgeError> {
        let core = self.core()?;
        let device = self
            .run(async move { core.connect_manual(ManualEndpoint { address }).await })
            .await?;
        Ok(to_json(&device))
    }

    /// Adds the device in a scanned QR code (`xshare://add?…`) and returns
    /// it (`DeviceSummary` JSON). Refuses a device whose key differs from
    /// the code. Never pairs.
    pub async fn connect_from_code(&self, code: String) -> Result<String, BridgeError> {
        let core = self.core()?;
        let device = self
            .run(async move { core.connect_from_code(&code).await })
            .await?;
        Ok(to_json(&device))
    }

    /// This device's add code, for showing as a QR code (receiving must be on).
    pub fn my_add_code(&self) -> Result<String, BridgeError> {
        Ok(self.core()?.my_add_code()?)
    }

    /// Addresses others can reach this device on (empty when not receiving).
    pub fn local_addresses(&self) -> Result<Vec<String>, BridgeError> {
        Ok(self.core()?.local_addresses())
    }

    /// Records where received files ended up (e.g. content URIs after the
    /// app moved them), so history can open them later.
    pub async fn record_file_locations(
        &self,
        transfer_id: String,
        locations: Vec<FileLocationRecord>,
    ) -> Result<(), BridgeError> {
        let core = self.core()?;
        let locations = locations
            .into_iter()
            .map(|l| FileLocation {
                name: l.name,
                location: l.location,
            })
            .collect();
        Ok(self
            .run(async move {
                core.record_file_locations(TransferId(transfer_id), locations)
                    .await
            })
            .await?)
    }

    /// Forgets all transfer history (files are kept).
    pub async fn clear_history(&self) -> Result<(), BridgeError> {
        let core = self.core()?;
        Ok(self.run(async move { core.clear_history().await }).await?)
    }

    /// Forgets the transfer history with one device (files are kept).
    pub async fn forget_history(&self, device_id: String) -> Result<(), BridgeError> {
        let core = self.core()?;
        Ok(self
            .run(async move { core.forget_history(DeviceId(device_id)).await })
            .await?)
    }

    /// Starts pairing with a device (`PairingChallenge` JSON): show its code.
    pub async fn begin_pairing(&self, device_id: String) -> Result<String, BridgeError> {
        let core = self.core()?;
        let challenge = self
            .run(async move { core.begin_pairing(DeviceId(device_id)).await })
            .await?;
        Ok(to_json(&challenge))
    }

    /// Answers a pairing in progress and waits for the other side
    /// (`PairingResult` JSON).
    pub async fn confirm_pairing(
        &self,
        device_id: String,
        codes_match: bool,
    ) -> Result<String, BridgeError> {
        let core = self.core()?;
        let answer = if codes_match {
            PairingConfirmation::Confirm
        } else {
            PairingConfirmation::Reject
        };
        let result = self
            .run(async move { core.confirm_pairing(DeviceId(device_id), answer).await })
            .await?;
        Ok(to_json(&result))
    }

    /// Removes all local trust for a device.
    pub async fn forget_device(&self, device_id: String) -> Result<(), BridgeError> {
        let core = self.core()?;
        Ok(self
            .run(async move { core.forget_device(DeviceId(device_id)).await })
            .await?)
    }

    /// Sends files the app opened. Takes ownership of every descriptor, even
    /// on error. Returns the transfer ID.
    pub async fn send_files(
        &self,
        receiver_id: String,
        files: Vec<OpenedFileDescriptor>,
        allow_unpaired: bool,
    ) -> Result<String, BridgeError> {
        let opened = adopt_descriptors(files)?;
        let core = self.core()?;
        let id = self
            .run(async move {
                core.create_transfer_from_opened(DeviceId(receiver_id), opened, allow_unpaired)
                    .await
            })
            .await?;
        Ok(id.0)
    }

    /// Accepts an incoming transfer. Its files are saved into a new
    /// app-private folder and handed over by
    /// [`EventListener::on_files_received`] once verified.
    pub async fn accept_transfer(&self, transfer_id: String) -> Result<(), BridgeError> {
        if transfer_id.is_empty()
            || !transfer_id
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == '-')
        {
            return Err(invalid("not a transfer ID"));
        }
        let dir = self.incoming_root.join(&transfer_id);
        std::fs::create_dir_all(&dir)
            .map_err(|e| invalid(&format!("could not create the receive folder: {e}")))?;
        lock(&self.shared.accepted).insert(transfer_id.clone(), dir.clone());
        let core = self.core()?;
        let id = TransferId(transfer_id.clone());
        let result = self
            .run(async move {
                core.accept_transfer(id, ReceiveDestination::DesktopDirectory { path: dir })
                    .await
            })
            .await;
        if result.is_err()
            && let Some(dir) = lock(&self.shared.accepted).remove(&transfer_id)
        {
            let _ = std::fs::remove_dir_all(dir);
        }
        Ok(result?)
    }

    /// Declines an incoming transfer.
    pub async fn reject_transfer(&self, transfer_id: String) -> Result<(), BridgeError> {
        let core = self.core()?;
        Ok(self
            .run(async move { core.reject_transfer(TransferId(transfer_id), None).await })
            .await?)
    }

    /// Cancels a transfer in either direction. Idempotent.
    pub async fn cancel_transfer(&self, transfer_id: String) -> Result<(), BridgeError> {
        let core = self.core()?;
        Ok(self
            .run(async move { core.cancel_transfer(TransferId(transfer_id)).await })
            .await?)
    }

    /// Stops the core: cancels transfers, closes listeners. Later calls
    /// fail with `INVALID_INPUT`. Safe to call twice.
    pub async fn shutdown(&self) -> Result<(), BridgeError> {
        let core = lock(&self.shared.core).take();
        if let Some(core) = core {
            self.run(async move { core.shutdown().await }).await?;
        }
        *lock(&self.shared.receiving) = None;
        Ok(())
    }
}

impl XShareBridge {
    fn core(&self) -> Result<XShareCore, BridgeError> {
        lock(&self.shared.core)
            .clone()
            .ok_or_else(|| invalid("XShare has been shut down"))
    }

    /// Runs `fut` on the bridge's runtime and waits for it from any executor.
    async fn run<T: Send + 'static>(
        &self,
        fut: impl Future<Output = Result<T, CoreError>> + Send + 'static,
    ) -> Result<T, CoreError> {
        self.runtime
            .spawn(fut)
            .await
            .unwrap_or_else(|e| Err(CoreError::new(CoreErrorCode::Internal, e.to_string())))
    }
}

impl Shared {
    /// Bookkeeping for accepted incoming transfers, after the app saw the event.
    fn observe(&self, event: &CoreEvent, listener: &dyn EventListener) {
        match event {
            CoreEvent::TransferStateChanged {
                transfer_id, to, ..
            } if to.is_terminal() => {
                let Some(dir) = lock(&self.accepted).remove(&transfer_id.0) else {
                    return;
                };
                if *to == TransferState::Completed {
                    listener.on_files_received(transfer_id.0.clone(), dir.display().to_string());
                } else {
                    // The core already removed partial files; drop the folder.
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
            CoreEvent::ReceivingStopped => *lock(&self.receiving) = None,
            _ => {}
        }
    }
}

/// The app's [`SecretStorage`] as the core's secret store.
struct ForeignSecrets(Arc<dyn SecretStorage>);

fn storage_error(e: StorageError) -> IdentityError {
    IdentityError::SecretStore(e.to_string())
}

impl xshare_core::SecretStore for ForeignSecrets {
    fn load(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, IdentityError> {
        Ok(self
            .0
            .load(name.to_owned())
            .map_err(storage_error)?
            .map(Zeroizing::new))
    }

    fn store(&self, name: &str, secret: &[u8]) -> Result<(), IdentityError> {
        self.0
            .store(name.to_owned(), secret.to_vec())
            .map_err(storage_error)
    }

    fn delete(&self, name: &str) -> Result<(), IdentityError> {
        self.0.delete(name.to_owned()).map_err(storage_error)
    }
}

/// Takes ownership of descriptors the app detached. All valid ones are
/// adopted (and so closed on drop) before anything can fail, so none leak.
fn adopt_descriptors(files: Vec<OpenedFileDescriptor>) -> Result<Vec<OpenedSource>, BridgeError> {
    let any_invalid = files.iter().any(|f| f.fd < 0);
    let opened: Vec<OpenedSource> = files
        .into_iter()
        .filter(|f| f.fd >= 0)
        .map(|f| OpenedSource {
            file: adopt_fd(f.fd),
            display_name: f.display_name,
        })
        .collect();
    if any_invalid {
        return Err(invalid("invalid file descriptor"));
    }
    Ok(opened)
}

/// The one `unsafe` in production code (documented in ADR-003 and
/// `docs/REPOSITORY.md`).
#[allow(unsafe_code)]
fn adopt_fd(fd: i32) -> std::fs::File {
    use std::os::fd::{FromRawFd, OwnedFd};
    debug_assert!(fd >= 0);
    // SAFETY: `fd` is non-negative and was detached by the app
    // (`ParcelFileDescriptor.detachFd()`) for this call, so it is open and
    // owned by nothing else. Ownership moves into the `File`, which closes it.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    std::fs::File::from(owned)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn mobile_platform() -> Platform {
    if cfg!(target_os = "android") {
        Platform::Android
    } else if cfg!(target_os = "ios") {
        Platform::Ios
    } else {
        // Host builds (tests on a desktop).
        Platform::Unknown
    }
}
