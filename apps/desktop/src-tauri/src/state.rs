//! The desktop adapter: owns the core instance, settings, and the
//! desktop-only bookkeeping (retry requests, event forwarding). It contains
//! no protocol, networking or transfer logic: every operation is a call into
//! `xshare-core` (guardrail 1, IMPLEMENTATION_TASKS T-008).
//!
//! Independent of Tauri so it can be tested directly; `commands.rs` exposes
//! it to the webview.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;
use xshare_core::*;

use crate::settings::Settings;

/// Sends a named event with a JSON payload to the UI.
pub(crate) type Emitter = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

/// Event carrying a [`CoreEvent`].
pub const EVENT_CORE: &str = "xshare://event";
/// Event telling the UI to re-read [`AppSnapshot`] (after a lag or restart).
pub const EVENT_RESYNC: &str = "xshare://resync";

/// Where a profile keeps its data, and how the core is wired.
#[derive(Clone)]
pub struct Environment {
    /// Profile name (two profiles can run side by side).
    pub profile: String,
    /// Profile directory (settings + trusted devices).
    pub data_dir: PathBuf,
    /// Identity key storage.
    pub secret_store: Arc<dyn SecretStore + Send + Sync>,
    /// Listen addresses to try in order.
    pub listen: Vec<SocketAddr>,
    /// Use mDNS.
    pub discovery: bool,
    /// Defaults for a first launch.
    pub default_settings: Settings,
}

/// Everything the UI needs to render from scratch.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    /// Profile name.
    pub profile: String,
    /// This device.
    pub local: LocalDevice,
    /// Preferences.
    pub settings: Settings,
    /// Where this device listens, if visible.
    pub receiving: Option<ReceivingInfo>,
    /// Whether LAN discovery is running.
    pub discovering: bool,
    /// Known devices.
    pub devices: Vec<DeviceSummary>,
    /// Known transfers, newest first is up to the UI.
    pub transfers: Vec<TransferSnapshot>,
    /// Pairings waiting for this user.
    pub pending_pairings: Vec<PairingChallenge>,
}

/// A file chosen for sending, as shown before sending.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    /// Absolute path (kept for sending).
    pub path: PathBuf,
    /// File name.
    pub name: String,
    /// Size in bytes (0 for folders).
    pub size: u64,
    /// A folder: sent with its subfolders.
    pub is_dir: bool,
}

struct Running {
    core: XShareCore,
    forwarder: JoinHandle<()>,
    receiving: Option<ReceivingInfo>,
    discovering: bool,
}

/// The adapter state shared by all commands.
pub struct DesktopState {
    env: Environment,
    emit: Emitter,
    settings: Mutex<Settings>,
    running: Mutex<Option<Running>>,
    sent: Mutex<HashMap<String, OutgoingTransferRequest>>,
    /// Serializes start/restart/shutdown.
    lifecycle: tokio::sync::Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn settings_path(env: &Environment) -> PathBuf {
    env.data_dir.join("settings.json")
}

fn not_running() -> CoreError {
    CoreError::new(CoreErrorCode::Internal, "XShare is not running")
}

fn platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::MacOs
    } else if cfg!(target_os = "windows") {
        Platform::Windows
    } else if cfg!(target_os = "linux") {
        Platform::Linux
    } else {
        Platform::Unknown
    }
}

impl DesktopState {
    /// Loads settings and starts the core.
    pub async fn start(env: Environment, emit: Emitter) -> Result<Arc<Self>, CoreError> {
        let settings = Settings::load_or(&settings_path(&env), env.default_settings.clone());
        let state = Arc::new(Self {
            env,
            emit,
            settings: Mutex::new(settings),
            running: Mutex::new(None),
            sent: Mutex::new(HashMap::new()),
            lifecycle: tokio::sync::Mutex::new(()),
        });
        let guard = state.lifecycle.lock().await;
        state.boot().await?;
        drop(guard);
        Ok(state)
    }

    fn core(&self) -> Result<XShareCore, CoreError> {
        lock(&self.running)
            .as_ref()
            .map(|r| r.core.clone())
            .ok_or_else(not_running)
    }

    /// Starts the core per the current settings (caller holds `lifecycle`).
    async fn boot(&self) -> Result<(), CoreError> {
        let settings = lock(&self.settings).clone();
        let mut config = CoreConfig::new(
            &settings.display_name,
            platform(),
            env!("CARGO_PKG_VERSION"),
        );
        config.discovery_enabled = self.env.discovery;
        config.incoming_policy = settings.incoming_policy;
        let core = XShareCore::initialize(
            config,
            PlatformServices {
                secret_store: Arc::clone(&self.env.secret_store),
                data_dir: Some(self.env.data_dir.clone()),
                app_storage_dir: Some(settings.receive_dir.clone()),
            },
        )
        .await?;
        let forwarder = tokio::spawn(forward(core.subscribe(), Arc::clone(&self.emit)));
        let discovering = self.env.discovery && core.start_discovery().await.is_ok();
        let receiving = if settings.visible {
            Some(self.listen(&core).await?)
        } else {
            None
        };
        *lock(&self.running) = Some(Running {
            core,
            forwarder,
            receiving,
            discovering,
        });
        (self.emit)(EVENT_RESYNC, serde_json::Value::Null);
        Ok(())
    }

    async fn listen(&self, core: &XShareCore) -> Result<ReceivingInfo, CoreError> {
        let mut last = CoreError::new(CoreErrorCode::ConnectionFailed, "no listen address");
        for addr in &self.env.listen {
            match core
                .start_receiving(ReceiveOptions {
                    listen: Some(*addr),
                    announce: self.env.discovery,
                })
                .await
            {
                Ok(info) => return Ok(info),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Stops everything (app exit). Idempotent.
    pub async fn shutdown(&self) {
        let _guard = self.lifecycle.lock().await;
        let running = lock(&self.running).take();
        if let Some(r) = running {
            let _ = r.core.shutdown().await;
            r.forwarder.abort();
        }
    }

    /// Full state for the UI.
    pub async fn snapshot(&self) -> Result<AppSnapshot, CoreError> {
        let core = self.core()?;
        let (receiving, discovering) = {
            let r = lock(&self.running);
            let r = r.as_ref().ok_or_else(not_running)?;
            (r.receiving.clone(), r.discovering)
        };
        let settings = lock(&self.settings).clone();
        Ok(AppSnapshot {
            profile: self.env.profile.clone(),
            local: core.local_device(),
            settings,
            receiving,
            discovering,
            devices: core.list_devices().await?,
            transfers: core.list_transfers(TransferFilter::All).await?,
            pending_pairings: core.pending_pairings(),
        })
    }

    /// Shows or hides this device on the network.
    pub async fn set_visible(&self, visible: bool) -> Result<Option<ReceivingInfo>, CoreError> {
        let _guard = self.lifecycle.lock().await;
        let core = self.core()?;
        let info = if visible {
            let current = lock(&self.running)
                .as_ref()
                .and_then(|r| r.receiving.clone());
            match current {
                Some(info) => Some(info),
                None => Some(self.listen(&core).await?),
            }
        } else {
            core.stop_receiving().await?;
            None
        };
        if let Some(r) = lock(&self.running).as_mut() {
            r.receiving.clone_from(&info);
        }
        self.update_settings_field(|s| s.visible = visible)?;
        Ok(info)
    }

    /// Restarts LAN browsing (the "Refresh" button).
    pub async fn refresh_discovery(&self) -> Result<(), CoreError> {
        let core = self.core()?;
        core.stop_discovery().await?;
        core.start_discovery().await?;
        if let Some(r) = lock(&self.running).as_mut() {
            r.discovering = true;
        }
        Ok(())
    }

    /// Applies new preferences; restarts the core when the name or policy
    /// changed (running transfers are cancelled — the UI warns first).
    pub async fn update_settings(&self, new: Settings) -> Result<AppSnapshot, CoreError> {
        // The name itself is validated by the core when it restarts.
        if !new.receive_dir.is_dir() {
            return Err(CoreError::new(
                CoreErrorCode::StorageUnavailable,
                "the receive folder does not exist",
            ));
        }
        let old = lock(&self.settings).clone();
        let restart = old.display_name != new.display_name
            || old.incoming_policy != new.incoming_policy
            || old.receive_dir != new.receive_dir;
        let visible_changed = old.visible != new.visible;
        if restart {
            let _guard = self.lifecycle.lock().await;
            let previous = lock(&self.running).take();
            if let Some(r) = previous {
                let _ = r.core.shutdown().await;
                r.forwarder.abort();
            }
            *lock(&self.settings) = new.clone();
            if let Err(e) = self.boot().await {
                // Keep the app usable with the old settings.
                *lock(&self.settings) = old;
                self.boot().await?;
                return Err(e);
            }
        } else if visible_changed {
            self.set_visible(new.visible).await?;
        }
        *lock(&self.settings) = new.clone();
        new.save(&settings_path(&self.env))?;
        self.snapshot().await
    }

    fn update_settings_field(&self, f: impl FnOnce(&mut Settings)) -> Result<(), CoreError> {
        let mut s = lock(&self.settings);
        f(&mut s);
        s.save(&settings_path(&self.env))
    }

    /// Name and size of files the user picked or dropped, for the preview.
    pub fn describe_files(paths: &[PathBuf]) -> Vec<FileInfo> {
        paths
            .iter()
            .map(|p| {
                let meta = std::fs::metadata(p).ok();
                FileInfo {
                    path: p.clone(),
                    name: p.file_name().map_or_else(
                        || p.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    ),
                    size: meta
                        .as_ref()
                        .filter(|m| m.is_file())
                        .map_or(0, std::fs::Metadata::len),
                    is_dir: meta.is_some_and(|m| m.is_dir()),
                }
            })
            .collect()
    }

    /// Sends files; remembers the request so it can be retried.
    pub async fn send_files(
        &self,
        device_id: DeviceId,
        paths: Vec<PathBuf>,
        allow_unpaired: bool,
    ) -> Result<TransferId, CoreError> {
        let request = OutgoingTransferRequest {
            receiver_id: device_id,
            entries: paths
                .into_iter()
                .map(|path| {
                    let source = SourceHandle::DesktopPath { path: path.clone() };
                    if path.is_dir() {
                        SourceEntry::Directory { source }
                    } else {
                        SourceEntry::File { source }
                    }
                })
                .collect(),
            allow_unpaired,
        };
        let id = self.core()?.create_transfer(request.clone()).await?;
        lock(&self.sent).insert(id.0.clone(), request);
        Ok(id)
    }

    /// Starts a new transfer with the same files and receiver (v1 has no resume).
    pub async fn retry_transfer(&self, transfer_id: TransferId) -> Result<TransferId, CoreError> {
        let request = lock(&self.sent)
            .get(&transfer_id.0)
            .cloned()
            .ok_or_else(|| {
                CoreError::new(
                    CoreErrorCode::InvalidInput,
                    "only transfers sent since the app started can be retried",
                )
            })?;
        let id = self.core()?.create_transfer(request.clone()).await?;
        lock(&self.sent).insert(id.0.clone(), request);
        Ok(id)
    }

    /// Accepts into `folder`, or the default receive folder.
    pub async fn accept_transfer(
        &self,
        transfer_id: TransferId,
        folder: Option<PathBuf>,
    ) -> Result<(), CoreError> {
        let path = folder.unwrap_or_else(|| lock(&self.settings).receive_dir.clone());
        self.core()?
            .accept_transfer(transfer_id, ReceiveDestination::DesktopDirectory { path })
            .await
    }

    /// Declines an incoming transfer.
    pub async fn reject_transfer(&self, transfer_id: TransferId) -> Result<(), CoreError> {
        self.core()?.reject_transfer(transfer_id, None).await
    }

    /// Cancels (idempotent).
    pub async fn cancel_transfer(&self, transfer_id: TransferId) -> Result<(), CoreError> {
        self.core()?.cancel_transfer(transfer_id).await
    }

    /// Adds a device by address.
    pub async fn connect_manual(&self, address: String) -> Result<DeviceSummary, CoreError> {
        self.core()?
            .connect_manual(ManualEndpoint { address })
            .await
    }

    /// Starts pairing.
    pub async fn begin_pairing(&self, device_id: DeviceId) -> Result<PairingChallenge, CoreError> {
        self.core()?.begin_pairing(device_id).await
    }

    /// Answers a pairing code.
    pub async fn confirm_pairing(
        &self,
        device_id: DeviceId,
        confirm: bool,
    ) -> Result<PairingResult, CoreError> {
        let answer = if confirm {
            PairingConfirmation::Confirm
        } else {
            PairingConfirmation::Reject
        };
        self.core()?.confirm_pairing(device_id, answer).await
    }

    /// Removes trust.
    pub async fn forget_device(&self, device_id: DeviceId) -> Result<(), CoreError> {
        self.core()?.forget_device(device_id).await
    }

    /// Blocks a paired device.
    pub async fn block_device(&self, device_id: DeviceId) -> Result<(), CoreError> {
        self.core()?.block_device(device_id).await
    }

    /// This device's QR add code (visible must be on).
    pub fn my_add_code(&self) -> Result<String, CoreError> {
        self.core()?.my_add_code()
    }

    /// Adds the device in a pasted or scanned add code.
    pub async fn connect_from_code(&self, code: String) -> Result<DeviceSummary, CoreError> {
        self.core()?.connect_from_code(&code).await
    }

    /// Forgets all transfer history (files are kept).
    pub async fn clear_history(&self) -> Result<(), CoreError> {
        self.core()?.clear_history().await
    }

    /// Forgets the transfer history with one device (files are kept).
    pub async fn forget_history(&self, device_id: DeviceId) -> Result<(), CoreError> {
        self.core()?.forget_history(device_id).await
    }

    /// Where a file of a recorded transfer is, if it still exists. The UI can
    /// only open or reveal files history knows about, never arbitrary paths.
    pub async fn transfer_file_path(
        &self,
        transfer_id: TransferId,
        name: &str,
    ) -> Result<PathBuf, CoreError> {
        let transfer = self.core()?.get_transfer(transfer_id).await?;
        let path = transfer
            .and_then(|t| t.files.into_iter().find(|f| f.name == name))
            .and_then(|f| f.location)
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .ok_or_else(|| CoreError::new(CoreErrorCode::InvalidInput, "Moved or deleted"))?;
        Ok(path)
    }
}

async fn forward(mut events: broadcast::Receiver<CoreEvent>, emit: Emitter) {
    loop {
        match events.recv().await {
            Ok(event) => {
                if let Ok(value) = serde_json::to_value(&event) {
                    emit(EVENT_CORE, value);
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                emit(EVENT_RESYNC, serde_json::Value::Null)
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}
