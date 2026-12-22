//! [`XShareCore`]: commands, background services, and event publication.
//!
//! Concurrency rules: `std::sync::Mutex` guards are never held across
//! `.await`; long-running work (listener, browsing, pairing, transfers) runs
//! in spawned tasks that hold an `Arc<Inner>`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{Semaphore, broadcast, oneshot};
use tokio::task::JoinHandle;
use xshare_discovery::{
    Advertisement, Announcement, DiscoveredDevice, Discovery, DiscoveryEvent, NetworkHealth,
};
use xshare_identity::{
    DeviceId as KeyId, SecretStore, TrustState, TrustStore, load_or_create_identity, pairing,
    spki_from_cert,
};
use xshare_transfer::{
    CancellationToken, Decision, Direction, ErrorCode, InboundKind, LocalPeer, Origin,
    PairingOutcome, PeerInfo, RegistryError, RegistryLimits, SourceFile, SourceLocation,
    TransferConfig, TransferError, TransferEvent, TransferRegistry, TransferState, accept_inbound,
    pair_initiate, prepare_folder, prepare_opened, prepare_sources, send,
};
use xshare_transport::TlsContext;
use xshare_transport::tls::{SecureConnection, TlsListener, connect_any};

use crate::error::{CoreError, CoreErrorCode, category, wire_code};
use crate::history::{HISTORY_FILE, HistoryStore};
use crate::rate::RateMeter;
use crate::types::*;

/// Name of the identity key in the [`SecretStore`].
pub const IDENTITY_KEY_NAME: &str = "identity-key-v1";
/// File name of the trusted-device store inside `data_dir`.
pub const TRUST_STORE_FILE: &str = "trusted-devices.json";
/// Default listening address.
pub const DEFAULT_LISTEN: &str = "0.0.0.0:47800";
/// Per-address connect timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Concurrent inbound connections still in their handshake.
const MAX_INBOUND_HANDSHAKES: usize = 16;
/// Event-stream capacity.
const EVENT_CAPACITY: usize = 1024;

/// Platform capabilities supplied by the adapter (`docs/RUST_CORE_API.md` §1).
#[derive(Clone)]
pub struct PlatformServices {
    /// Where the identity private key lives (OS keychain, Keystore, …).
    pub secret_store: Arc<dyn SecretStore + Send + Sync>,
    /// App-private directory for the trusted-device list (public keys only).
    /// `None` keeps trust in memory (tests, ephemeral sessions).
    pub data_dir: Option<PathBuf>,
    /// Directory for [`ReceiveDestination::AppManagedStorage`], if the
    /// platform has one.
    pub app_storage_dir: Option<PathBuf>,
}

impl std::fmt::Debug for PlatformServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformServices")
            .field("data_dir", &self.data_dir)
            .field("app_storage_dir", &self.app_storage_dir)
            .finish_non_exhaustive()
    }
}

/// The platform-neutral XShare core. Cheap to clone; all clones share state.
#[derive(Clone)]
pub struct XShareCore {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for XShareCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("XShareCore")
            .field("device", &self.inner.local.device_id)
            .finish_non_exhaustive()
    }
}

struct KnownDevice {
    display_name: String,
    platform: Platform,
    protocol_versions: Vec<u16>,
    addresses: Vec<SocketAddr>,
    source: EndpointSource,
    last_seen_ms: u64,
}

struct PendingPairing {
    challenge: Option<PairingChallenge>,
    decide: Option<oneshot::Sender<bool>>,
    outcome: Option<oneshot::Receiver<Result<PairingResult, CoreError>>>,
    cancel: CancellationToken,
}

struct Receiving {
    /// Where the listener is bound (port 0 resolved).
    bound: SocketAddr,
    cancel: CancellationToken,
    task: JoinHandle<()>,
    advertisement: Option<Advertisement>,
}

struct Inner {
    config: CoreConfig,
    local: LocalPeer,
    fingerprint: String,
    tls: TlsContext,
    services: PlatformServices,
    trust: Mutex<TrustStore>,
    /// Finished transfers, kept across restarts.
    history: Mutex<HistoryStore>,
    /// Speed of each running transfer, from its progress events.
    rates: Mutex<HashMap<String, RateMeter>>,
    registry: TransferRegistry,
    events: broadcast::Sender<CoreEvent>,
    devices: Mutex<HashMap<String, KnownDevice>>,
    mdns: Mutex<Option<Arc<Discovery>>>,
    browsing: Mutex<Option<JoinHandle<()>>>,
    receiving: Mutex<Option<Receiving>>,
    pairings: Mutex<HashMap<String, PendingPairing>>,
    shutdown: CancellationToken,
    forwarder: Mutex<Option<JoinHandle<()>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn fingerprint_of(id: &str) -> String {
    KeyId::parse(id).map_or_else(|| id.to_owned(), |k| k.short_fingerprint())
}

fn transfer_error_info(e: &TransferError) -> TransferErrorInfo {
    TransferErrorInfo {
        code: wire_code(e.code),
        from_peer: e.origin == Origin::Peer,
        retryable: e.code.is_retryable(),
        message: e.detail.clone(),
    }
}

impl XShareCore {
    /// Loads or creates the device identity, opens the trust store, and
    /// validates the configuration (`docs/RUST_CORE_API.md` §3). Must run
    /// inside a Tokio runtime.
    pub async fn initialize(
        config: CoreConfig,
        services: PlatformServices,
    ) -> Result<Self, CoreError> {
        if !config.protocol_versions.contains(&1) {
            return Err(CoreError::new(
                CoreErrorCode::ProtocolMismatch,
                "this build supports protocol major 1 only",
            ));
        }
        xshare_protocol::message::validate_display_name(&config.display_name)
            .map_err(|e| CoreError::invalid(format!("display name: {e}")))?;
        if config.max_active_transfers == 0 || config.request_timeout_ms == 0 {
            return Err(CoreError::invalid("limits and timeouts must be positive"));
        }
        let (identity, _) =
            load_or_create_identity(services.secret_store.as_ref(), IDENTITY_KEY_NAME)?;
        let trust = match &services.data_dir {
            Some(dir) => {
                std::fs::create_dir_all(dir).map_err(|e| {
                    CoreError::new(CoreErrorCode::StorageUnavailable, format!("data dir: {e}"))
                })?;
                TrustStore::open(&dir.join(TRUST_STORE_FILE))?
            }
            None => TrustStore::in_memory(),
        };
        let (history, history_warning) = match &services.data_dir {
            Some(dir) => HistoryStore::open(&dir.join(HISTORY_FILE)),
            None => (HistoryStore::in_memory(), None),
        };
        let tls = TlsContext::new(identity.cert_der(), identity.private_key_pkcs8())
            .map_err(CoreError::internal)?;
        let inner = Arc::new(Inner {
            local: LocalPeer {
                device_id: identity.device_id().as_str().to_owned(),
                display_name: config.display_name.clone(),
                platform: config.platform,
                app_version: config.app_version.clone(),
            },
            fingerprint: identity.device_id().short_fingerprint(),
            tls,
            registry: TransferRegistry::new(RegistryLimits {
                max_active: config.max_active_transfers,
                max_pending_incoming: config.max_pending_requests,
                history: 100,
            }),
            events: broadcast::channel(EVENT_CAPACITY).0,
            config,
            services,
            trust: Mutex::new(trust),
            history: Mutex::new(history),
            rates: Mutex::new(HashMap::new()),
            devices: Mutex::new(HashMap::new()),
            mdns: Mutex::new(None),
            browsing: Mutex::new(None),
            receiving: Mutex::new(None),
            pairings: Mutex::new(HashMap::new()),
            shutdown: CancellationToken::new(),
            forwarder: Mutex::new(None),
        });
        drop(identity);
        if let Some(message) = history_warning {
            inner.warn("HISTORY_RESET", &message);
        }
        let forwarder = tokio::spawn(forward_transfer_events(Arc::downgrade(&inner)));
        *lock(&inner.forwarder) = Some(forwarder);
        Ok(Self { inner })
    }

    /// Stops discovery and listening, cancels active transfers and pending
    /// pairings. Idempotent.
    pub async fn shutdown(&self) -> Result<(), CoreError> {
        self.stop_discovery().await?;
        self.stop_receiving().await?;
        for snap in self.inner.registry.list() {
            if !snap.state.is_terminal() {
                let _ = self.inner.registry.cancel(snap.transfer_id);
            }
        }
        for (_, p) in lock(&self.inner.pairings).drain() {
            p.cancel.cancel();
        }
        self.inner.shutdown.cancel();
        if let Some(task) = lock(&self.inner.forwarder).take() {
            task.abort();
        }
        *lock(&self.inner.mdns) = None;
        Ok(())
    }

    /// Subscribes to events.
    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.inner.events.subscribe()
    }

    /// This device's identity.
    pub fn local_device(&self) -> LocalDevice {
        LocalDevice {
            id: DeviceId(self.inner.local.device_id.clone()),
            fingerprint: self.inner.fingerprint.clone(),
            display_name: self.inner.local.display_name.clone(),
            platform: self.inner.local.platform,
        }
    }

    // ------------------------------------------------------------------
    // Discovery
    // ------------------------------------------------------------------

    /// Starts browsing the LAN. Network problems are reported as
    /// `CoreWarning` events; manual connection always remains available.
    pub async fn start_discovery(&self) -> Result<(), CoreError> {
        let inner = &self.inner;
        if !inner.config.discovery_enabled {
            return Err(CoreError::new(
                CoreErrorCode::UnsupportedPlatformFeature,
                "discovery is disabled in the core configuration",
            ));
        }
        if lock(&inner.browsing).is_some() {
            return Ok(());
        }
        let mdns = inner.mdns()?;
        match mdns.health().await {
            NetworkHealth::Ready { .. } => {}
            NetworkHealth::NoNetwork => inner.warn("NO_NETWORK", "not connected to a network"),
            NetworkHealth::MulticastUnavailable { detail } => {
                inner.warn("MULTICAST_UNAVAILABLE", &detail);
            }
        }
        let mut browser = mdns.browse(Some(&inner.local.device_id)).map_err(|e| {
            CoreError::new(CoreErrorCode::UnsupportedPlatformFeature, e.to_string())
        })?;
        let weak = Arc::downgrade(inner);
        let task = tokio::spawn(async move {
            while let Some(event) = browser.next().await {
                let Some(inner) = weak.upgrade() else { return };
                match event {
                    DiscoveryEvent::Found(d) => inner.on_found(d),
                    DiscoveryEvent::Lost { device_id } => inner.on_lost(&device_id),
                    DiscoveryEvent::Ignored { .. } | DiscoveryEvent::NetworkChanged => {}
                }
            }
        });
        let mut browsing = lock(&inner.browsing);
        if browsing.is_some() {
            task.abort();
            return Ok(());
        }
        *browsing = Some(task);
        drop(browsing);
        inner.emit(CoreEvent::DiscoveryStarted);
        Ok(())
    }

    /// Stops browsing. Known devices stay listed. Idempotent.
    pub async fn stop_discovery(&self) -> Result<(), CoreError> {
        if let Some(task) = lock(&self.inner.browsing).take() {
            task.abort();
            self.inner.emit(CoreEvent::DiscoveryStopped);
        }
        Ok(())
    }

    /// Feeds a record found by the platform's own discovery service (Android
    /// NSD, iOS Bonjour; ADR-005) through the same validation as the core's
    /// mDNS. Returns the claimed device ID, or `None` for this device's own
    /// announcement. Like all discovery, it is a hint: TLS verifies the key.
    pub fn report_discovered(
        &self,
        record: ExternalServiceRecord,
    ) -> Result<Option<DeviceId>, CoreError> {
        let txt: Vec<(String, Option<Vec<u8>>)> = record.txt;
        let device = xshare_discovery::record::parse(
            &record.instance_name,
            record.port,
            record.addresses,
            txt.iter().map(|(k, v)| (k.as_str(), v.as_deref())),
        )
        .map_err(|e| CoreError::invalid(format!("ignored announcement: {e}")))?;
        if device.device_id == self.inner.local.device_id {
            return Ok(None);
        }
        let id = DeviceId(device.device_id.clone());
        self.inner.on_found(device);
        Ok(Some(id))
    }

    /// A device reported by [`Self::report_discovered`] withdrew its
    /// announcement. Paired and manually added devices stay listed.
    pub fn report_lost(&self, device_id: &DeviceId) {
        self.inner.on_lost(&device_id.0);
    }

    /// The DNS-SD record to publish through a platform discovery service while
    /// receiving on `port` (the core's own mDNS does this itself).
    pub fn announcement(&self, port: u16) -> ServiceAnnouncement {
        let local = &self.inner.local;
        let ann = Announcement {
            device_id: local.device_id.clone(),
            display_name: local.display_name.clone(),
            platform: local.platform,
            port,
        };
        ServiceAnnouncement {
            service_type: xshare_discovery::SERVICE_TYPE
                .trim_end_matches(".local.")
                .to_owned(),
            instance_name: ann.instance_name(),
            port,
            txt: ann.txt(),
        }
    }

    /// Devices found by discovery, entered manually, or paired.
    pub async fn list_devices(&self) -> Result<Vec<DeviceSummary>, CoreError> {
        let inner = &self.inner;
        let mut ids: Vec<String> = lock(&inner.devices).keys().cloned().collect();
        for rec in lock(&inner.trust).list() {
            if !ids.iter().any(|i| i == rec.device_id.as_str()) {
                ids.push(rec.device_id.as_str().to_owned());
            }
        }
        ids.sort();
        Ok(ids.iter().filter_map(|id| inner.summary(id)).collect())
    }

    /// Connects to `endpoint` to learn which device answers (its key-derived
    /// ID). The device can then be paired with or sent to. Its name is
    /// unknown until it announces itself, pairs, or transfers.
    pub async fn connect_manual(
        &self,
        endpoint: ManualEndpoint,
    ) -> Result<DeviceSummary, CoreError> {
        let addr: SocketAddr = endpoint
            .address
            .trim()
            .parse()
            .map_err(|_| CoreError::invalid("expected ip:port, e.g. 192.168.1.20:47800"))?;
        let id = self.probe_key(addr).await?;
        self.remember_manual(id.as_str(), addr, None)
    }

    /// Adds the device in a scanned add code (`xshare://add?…`): connects to
    /// its addresses in order and requires the key the code names. It never
    /// pairs; trust still needs the verification code.
    pub async fn connect_from_code(&self, code: &str) -> Result<DeviceSummary, CoreError> {
        let code = xshare_protocol::AddCode::parse(code.trim())
            .map_err(|_| CoreError::invalid("This isn't an XShare code."))?;
        // Only this network: connecting elsewhere would show our certificate
        // (and so our device ID) to whoever runs that host.
        let local: Vec<SocketAddr> = code
            .addresses
            .iter()
            .copied()
            .filter(|a| on_local_network(a.ip()))
            .collect();
        if local.is_empty() {
            return Err(CoreError::invalid(
                "This code points outside your network. Nothing was added.",
            ));
        }
        let mut last = None;
        for addr in &local {
            match self.probe_key(*addr).await {
                Ok(id) if id.as_str() == code.device_id => {
                    return self.remember_manual(id.as_str(), *addr, code.name.as_deref());
                }
                Ok(_) => {
                    return Err(CoreError::new(
                        CoreErrorCode::AuthenticationFailed,
                        "This isn't the device in the code. Nothing was added.",
                    ));
                }
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| CoreError::invalid("This isn't an XShare code.")))
    }

    /// Addresses others can reach this device on while it is receiving:
    /// the bound address, or for a wildcard bind each LAN interface address
    /// (no loopback or link-local), IPv4 first. Empty when not receiving.
    pub fn local_addresses(&self) -> Vec<String> {
        let Some(bound) = lock(&self.inner.receiving).as_ref().map(|r| r.bound) else {
            return Vec::new();
        };
        if !bound.ip().is_unspecified() {
            return vec![bound.to_string()];
        }
        let mut ips: Vec<std::net::IpAddr> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .map(|i| i.ip())
            .filter(|ip| reachable_lan_ip(ip) && (bound.is_ipv6() || ip.is_ipv4()))
            .collect();
        ips.sort_by_key(|ip| (ip.is_ipv6(), *ip));
        ips.dedup();
        ips.into_iter()
            .map(|ip| SocketAddr::new(ip, bound.port()).to_string())
            .collect()
    }

    /// The add code to show as a QR code while receiving.
    pub fn my_add_code(&self) -> Result<String, CoreError> {
        if lock(&self.inner.receiving).is_none() {
            return Err(CoreError::invalid("Turn on visibility to show your code."));
        }
        let addresses: Vec<SocketAddr> = self
            .local_addresses()
            .iter()
            .filter_map(|a| a.parse().ok())
            .take(xshare_protocol::add_code::MAX_ADD_CODE_ADDRESSES)
            .collect();
        if addresses.is_empty() {
            return Err(CoreError::new(
                CoreErrorCode::ConnectionFailed,
                "No network connection. Join Wi-Fi to show your code.",
            ));
        }
        let name = &self.inner.local.display_name;
        Ok(xshare_protocol::AddCode {
            device_id: self.inner.local.device_id.clone(),
            addresses,
            name: (!name.is_empty()).then(|| name.clone()),
        }
        .to_uri())
    }

    /// Connects only to learn the peer's key, then closes.
    async fn probe_key(&self, addr: SocketAddr) -> Result<KeyId, CoreError> {
        let mut conn = connect_any(&self.inner.tls, &[addr], CONNECT_TIMEOUT)
            .await
            .map_err(|e| CoreError::new(CoreErrorCode::ConnectionFailed, e.to_string()))?;
        let id = peer_key_id(&conn);
        // Only the peer's key was needed. Close with a TLS close_notify, so
        // the peer sees a deliberate close rather than a lost connection.
        let _ = conn.writer.shutdown().await;
        drop(conn);
        let id = id?;
        if id.as_str() == self.inner.local.device_id {
            return Err(CoreError::invalid("that address is this device"));
        }
        Ok(id)
    }

    /// Records a manually reached device and announces it to the UI.
    /// `name` (unauthenticated, from an add code) is used only while the
    /// device has none.
    fn remember_manual(
        &self,
        id: &str,
        addr: SocketAddr,
        name: Option<&str>,
    ) -> Result<DeviceSummary, CoreError> {
        let id = id.to_owned();
        let inner = &self.inner;
        let is_new;
        {
            let mut devices = lock(&inner.devices);
            is_new = !devices.contains_key(&id);
            let entry = devices.entry(id.clone()).or_insert_with(|| KnownDevice {
                display_name: String::new(),
                platform: Platform::Unknown,
                protocol_versions: Vec::new(),
                addresses: Vec::new(),
                source: EndpointSource::Manual,
                last_seen_ms: 0,
            });
            entry.addresses.retain(|a| *a != addr);
            entry.addresses.insert(0, addr);
            entry.source = EndpointSource::Manual;
            entry.last_seen_ms = now_ms();
            if let Some(n) = name.filter(|_| entry.display_name.is_empty()) {
                entry.display_name = n.to_owned();
            }
        }
        let summary = inner
            .summary(&id)
            .ok_or_else(|| CoreError::internal("device vanished"))?;
        inner.emit(if is_new {
            CoreEvent::DeviceDiscovered(summary.clone())
        } else {
            CoreEvent::DeviceUpdated(summary.clone())
        });
        Ok(summary)
    }

    // ------------------------------------------------------------------
    // Receiving (listener + announcement)
    // ------------------------------------------------------------------

    /// Listens for pairing and transfer requests; announces the device while
    /// listening when requested (ADR-005: announce only while receiving).
    pub async fn start_receiving(
        &self,
        options: ReceiveOptions,
    ) -> Result<ReceivingInfo, CoreError> {
        let inner = &self.inner;
        if lock(&inner.receiving).is_some() {
            return Err(CoreError::invalid("already receiving; stop first"));
        }
        let listen = match options.listen {
            Some(a) => a,
            None => DEFAULT_LISTEN.parse().map_err(CoreError::internal)?,
        };
        let listener = TlsListener::bind(listen, &inner.tls).await.map_err(|e| {
            CoreError::new(
                CoreErrorCode::ConnectionFailed,
                format!("cannot listen on {listen}: {e}"),
            )
        })?;
        let bound = listener.local_addr().map_err(CoreError::internal)?;
        let advertisement = if options.announce && inner.config.discovery_enabled {
            let ann = Announcement {
                device_id: inner.local.device_id.clone(),
                display_name: inner.local.display_name.clone(),
                platform: inner.local.platform,
                port: bound.port(),
            };
            match inner.mdns().and_then(|m| {
                m.advertise(&ann).map_err(|e| {
                    CoreError::new(CoreErrorCode::UnsupportedPlatformFeature, e.to_string())
                })
            }) {
                Ok(ad) => Some(ad),
                Err(e) => {
                    inner.warn("ANNOUNCE_FAILED", &e.message);
                    None
                }
            }
        } else {
            None
        };
        let cancel = inner.shutdown.child_token();
        let task = tokio::spawn(accept_loop(Arc::downgrade(inner), listener, cancel.clone()));
        let info = ReceivingInfo {
            address: bound.to_string(),
            port: bound.port(),
            announced: advertisement.is_some(),
        };
        let mut receiving = lock(&inner.receiving);
        if receiving.is_some() {
            cancel.cancel();
            task.abort();
            return Err(CoreError::invalid("already receiving; stop first"));
        }
        *receiving = Some(Receiving {
            bound,
            cancel,
            task,
            advertisement,
        });
        drop(receiving);
        inner.emit(CoreEvent::ReceivingStarted(info.clone()));
        Ok(info)
    }

    /// Stops listening and withdraws the announcement. Transfers already in
    /// progress continue. Idempotent.
    pub async fn stop_receiving(&self) -> Result<(), CoreError> {
        let Some(r) = lock(&self.inner.receiving).take() else {
            return Ok(());
        };
        r.cancel.cancel();
        // Wait for the accept loop to drop the socket, so the port is free
        // when this returns.
        let _ = r.task.await;
        if let Some(ad) = r.advertisement {
            ad.withdraw().await;
        }
        self.inner.emit(CoreEvent::ReceivingStopped);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Pairing
    // ------------------------------------------------------------------

    /// Connects to `device_id` and starts numeric-comparison pairing. Show the
    /// returned code; then call [`Self::confirm_pairing`].
    pub async fn begin_pairing(&self, device_id: DeviceId) -> Result<PairingChallenge, CoreError> {
        let inner = &self.inner;
        if inner.trust_of(&device_id.0) == TrustState::Blocked {
            return Err(CoreError::invalid("device is blocked; forget it first"));
        }
        if lock(&inner.pairings).contains_key(&device_id.0) {
            return Err(CoreError::invalid(
                "a pairing with this device is already in progress",
            ));
        }
        let conn = inner.connect_verified(&device_id).await?;
        let spki = spki_from_cert(&conn.peer_certificate)?;
        let code = pairing::code_from_secret(&conn.pairing_secret);
        let config = inner.session_config(&device_id.0);
        let (prompt_tx, prompt_rx) = oneshot::channel();
        let (decide_tx, decide_rx) = oneshot::channel();
        let (outcome_tx, outcome_rx) = oneshot::channel();
        let cancel = inner.shutdown.child_token();
        inner.insert_pairing(
            &device_id.0,
            PendingPairing {
                challenge: None,
                decide: Some(decide_tx),
                // Held here until the code is shown, so an early failure's
                // reason reaches this caller.
                outcome: None,
                cancel: cancel.clone(),
            },
        )?;
        let task_inner = Arc::clone(inner);
        let task_code = code.clone();
        let id = device_id.0.clone();
        tokio::spawn(async move {
            let result = pair_initiate(
                conn.reader,
                conn.writer,
                &task_inner.local,
                &config,
                &task_code,
                |prompt| async move {
                    let _ = prompt_tx.send(prompt.peer);
                    decide_rx.await.unwrap_or(false)
                },
                cancel,
            )
            .await;
            task_inner.finish_pairing(&id, &spki, result, outcome_tx);
        });
        match prompt_rx.await {
            Ok(peer) => {
                let challenge = PairingChallenge {
                    fingerprint: fingerprint_of(&device_id.0),
                    device_id: device_id.clone(),
                    display_name: peer.display_name,
                    code,
                    incoming: false,
                };
                if let Some(p) = lock(&inner.pairings).get_mut(&device_id.0) {
                    p.challenge = Some(challenge.clone());
                    p.outcome = Some(outcome_rx);
                }
                // If it already ended (e.g. the other side declined at once),
                // `PairingCompleted` reported it.
                Ok(challenge)
            }
            // The session ended before the handshake finished.
            Err(_) => Err(match outcome_rx.await {
                Ok(Err(e)) => e,
                _ => CoreError::new(CoreErrorCode::PairingFailed, "pairing ended early"),
            }),
        }
    }

    /// Answers a pairing in progress (started here or by the other device)
    /// and waits for both sides' answers. `Paired` only if both confirmed.
    pub async fn confirm_pairing(
        &self,
        device_id: DeviceId,
        confirmation: PairingConfirmation,
    ) -> Result<PairingResult, CoreError> {
        let (decide, outcome) = {
            let mut pairings = lock(&self.inner.pairings);
            let p = pairings
                .get_mut(&device_id.0)
                .ok_or_else(|| CoreError::invalid("no pairing in progress with this device"))?;
            (p.decide.take(), p.outcome.take())
        };
        let (Some(decide), Some(outcome)) = (decide, outcome) else {
            return Err(CoreError::invalid("this pairing was already answered"));
        };
        let _ = decide.send(confirmation == PairingConfirmation::Confirm);
        outcome.await.unwrap_or_else(|_| {
            Err(CoreError::new(
                CoreErrorCode::PairingFailed,
                "pairing ended",
            ))
        })
    }

    /// Pairings awaiting the local user's answer.
    pub fn pending_pairings(&self) -> Vec<PairingChallenge> {
        lock(&self.inner.pairings)
            .values()
            .filter(|p| p.decide.is_some())
            .filter_map(|p| p.challenge.clone())
            .collect()
    }

    /// Removes all local trust (paired or blocked) for a device.
    pub async fn forget_device(&self, device_id: DeviceId) -> Result<(), CoreError> {
        let key = KeyId::parse(&device_id.0).ok_or_else(|| CoreError::invalid("bad device id"))?;
        lock(&self.inner.trust).forget(&key)?;
        self.inner.device_updated(&device_id.0);
        Ok(())
    }

    /// Blocks a device: its connections are dropped and it cannot pair.
    pub async fn block_device(&self, device_id: DeviceId) -> Result<(), CoreError> {
        let key = KeyId::parse(&device_id.0).ok_or_else(|| CoreError::invalid("bad device id"))?;
        {
            let mut trust = lock(&self.inner.trust);
            if !trust.block(&key)? {
                // Blocking pins a key; only paired devices have one stored.
                return Err(CoreError::invalid(
                    "only paired devices can be blocked so far",
                ));
            }
        }
        self.inner.device_updated(&device_id.0);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Transfers
    // ------------------------------------------------------------------

    /// Starts sending files. Returns immediately; follow progress through
    /// events or [`Self::get_transfer`].
    pub async fn create_transfer(
        &self,
        request: OutgoingTransferRequest,
    ) -> Result<TransferId, CoreError> {
        if request.entries.is_empty() {
            return Err(CoreError::invalid("nothing to send"));
        }
        let mut paths = Vec::with_capacity(request.entries.len());
        for entry in &request.entries {
            match entry {
                SourceEntry::File {
                    source: SourceHandle::DesktopPath { path },
                } => paths.push(LocalSource::File(path.clone())),
                SourceEntry::Directory {
                    source: SourceHandle::DesktopPath { path },
                } => paths.push(LocalSource::Folder(path.clone())),
                SourceEntry::File {
                    source: SourceHandle::Mobile { .. },
                }
                | SourceEntry::Directory {
                    source: SourceHandle::Mobile { .. },
                } => {
                    return Err(CoreError::new(
                        CoreErrorCode::UnsupportedPlatformFeature,
                        "mobile sources go through create_transfer_from_opened",
                    ));
                }
            }
        }
        self.start_send(
            request.receiver_id,
            request.allow_unpaired,
            Pending::Paths(paths),
        )
    }

    /// Starts sending files the platform adapter has already opened (Rust API
    /// only; e.g. Android content URIs). Same rules and events as
    /// [`Self::create_transfer`].
    pub async fn create_transfer_from_opened(
        &self,
        receiver_id: DeviceId,
        files: Vec<OpenedSource>,
        allow_unpaired: bool,
    ) -> Result<TransferId, CoreError> {
        if files.is_empty() {
            return Err(CoreError::invalid("nothing to send"));
        }
        self.start_send(receiver_id, allow_unpaired, Pending::Opened(files))
    }

    fn start_send(
        &self,
        receiver_id: DeviceId,
        allow_unpaired: bool,
        pending: Pending,
    ) -> Result<TransferId, CoreError> {
        let inner = &self.inner;
        match inner.trust_of(&receiver_id.0) {
            TrustState::Blocked => return Err(CoreError::invalid("device is blocked")),
            TrustState::Trusted => {}
            TrustState::Unknown | TrustState::Pairing if !allow_unpaired => {
                return Err(CoreError::new(
                    CoreErrorCode::PairingRequired,
                    "receiver is not paired; pair first or set allowUnpaired",
                ));
            }
            TrustState::Unknown | TrustState::Pairing => {}
        }
        if inner.addresses(&receiver_id.0).is_empty() {
            return Err(CoreError::new(
                CoreErrorCode::DeviceUnavailable,
                "no known address for this device; discover it or connect manually",
            ));
        }
        let tracker = inner.registry.outgoing().map_err(registry_error)?;
        let id = tracker
            .id()
            .ok_or_else(|| CoreError::internal("outgoing transfer without id"))?;
        if let Some(target) = inner.summary(&receiver_id.0) {
            tracker.set_target(&PeerInfo {
                device_id: receiver_id.0.clone(),
                display_name: target.display_name,
                platform: target.platform,
                app_version: String::new(),
            });
        }
        let task_inner = Arc::clone(inner);
        let receiver = receiver_id;
        tokio::spawn(async move {
            let inner = task_inner;
            let fail = |code: ErrorCode, detail: String| {
                tracker.fail(&TransferError {
                    code,
                    origin: Origin::Local,
                    detail,
                });
            };
            if tracker.mark_preparing().is_err() {
                return;
            }
            let prepared = match pending {
                Pending::Paths(paths) => prepare_local(&paths).await,
                Pending::Opened(files) => prepare_opened_all(files),
            };
            let sources = match prepared {
                Ok((s, skipped)) => {
                    if skipped > 0 {
                        inner.warn(
                            "FOLDER_ITEMS_SKIPPED",
                            &format!(
                                "{skipped} item(s) in the folder were left out: their names can't be sent"
                            ),
                        );
                    }
                    s
                }
                Err(e) => return tracker.fail(&e),
            };
            tracker.describe_sources(&sources);
            let paths: Vec<FileLocation> = sources
                .iter()
                .filter_map(|s| match &s.location {
                    SourceLocation::Path(p) => Some(FileLocation {
                        name: s.relative_path.clone(),
                        location: p.display().to_string(),
                    }),
                    SourceLocation::Opened(_) => None,
                })
                .collect();
            if !paths.is_empty() {
                let _ = lock(&inner.history).set_locations(&id.to_string(), &paths);
            }
            if tracker.mark_connecting().is_err() {
                return;
            }
            let cancel = tracker.cancel_token();
            let conn = tokio::select! {
                () = cancel.cancelled() => {
                    return fail(ErrorCode::Cancelled, "cancelled locally".into());
                }
                c = inner.connect_verified(&receiver) => c,
            };
            let conn = match conn {
                Ok(c) => c,
                Err(e) => {
                    let code = if e.code == CoreErrorCode::AuthenticationFailed {
                        ErrorCode::AuthenticationFailed
                    } else {
                        ErrorCode::ConnectionLost
                    };
                    return fail(code, e.message);
                }
            };
            let config = inner.session_config(&receiver.0);
            let result = send(
                conn.reader,
                conn.writer,
                &inner.local,
                sources,
                config,
                &tracker,
            )
            .await;
            if result.is_ok() {
                inner.touch(&receiver.0);
            }
        });
        Ok(TransferId(id.to_string()))
    }

    /// Accepts an incoming transfer into `destination`.
    pub async fn accept_transfer(
        &self,
        transfer_id: TransferId,
        destination: ReceiveDestination,
    ) -> Result<(), CoreError> {
        let path = match destination {
            ReceiveDestination::DesktopDirectory { path } => path,
            ReceiveDestination::AppManagedStorage => {
                self.inner.services.app_storage_dir.clone().ok_or_else(|| {
                    CoreError::new(
                        CoreErrorCode::UnsupportedPlatformFeature,
                        "this platform has no app-managed storage directory",
                    )
                })?
            }
            ReceiveDestination::MobileDocumentTree { .. } => {
                return Err(CoreError::new(
                    CoreErrorCode::UnsupportedPlatformFeature,
                    "mobile document trees are not supported yet",
                ));
            }
        };
        // Check before answering so the user can pick another folder while the
        // request is still pending.
        match tokio::fs::metadata(&path).await {
            Ok(m) if m.is_dir() => {}
            _ => {
                return Err(CoreError::new(
                    CoreErrorCode::StorageUnavailable,
                    "destination is not an existing directory",
                ));
            }
        }
        self.respond(&transfer_id, Decision::AcceptInto(path))
    }

    /// Rejects an incoming transfer.
    pub async fn reject_transfer(
        &self,
        transfer_id: TransferId,
        reason: Option<RejectReason>,
    ) -> Result<(), CoreError> {
        self.respond(
            &transfer_id,
            Decision::Reject(reason.unwrap_or(RejectReason::Declined)),
        )
    }

    fn respond(&self, transfer_id: &TransferId, decision: Decision) -> Result<(), CoreError> {
        let id = parse_transfer_id(transfer_id)?;
        self.inner
            .registry
            .respond(id, decision)
            .map_err(registry_error)
    }

    /// Cancels a transfer in any non-terminal state. Idempotent: cancelling a
    /// finished or already-cancelled transfer succeeds and changes nothing.
    pub async fn cancel_transfer(&self, transfer_id: TransferId) -> Result<(), CoreError> {
        let id = parse_transfer_id(&transfer_id)?;
        self.inner
            .registry
            .cancel(id)
            .map(|_| ())
            .map_err(registry_error)
    }

    /// Snapshot of one transfer (`None` if unknown or aged out of history).
    pub async fn get_transfer(
        &self,
        transfer_id: TransferId,
    ) -> Result<Option<TransferSnapshot>, CoreError> {
        let id = parse_transfer_id(&transfer_id)?;
        let live = self
            .inner
            .registry
            .snapshot(id)
            .map(|s| self.inner.snapshot(s));
        let history = lock(&self.inner.history);
        if history.was_removed(&transfer_id.0) {
            return Ok(None);
        }
        Ok(match live {
            Some(s) => Some(self.inner.with_history(s, &history)),
            None => history
                .get(&transfer_id.0)
                .cloned()
                .map(|s| self.inner.refresh_peer(s)),
        })
    }

    /// Snapshots of known transfers.
    pub async fn list_transfers(
        &self,
        filter: TransferFilter,
    ) -> Result<Vec<TransferSnapshot>, CoreError> {
        let inner = &self.inner;
        inner.reconcile_finished();
        let live: Vec<TransferSnapshot> = inner
            .registry
            .list()
            .into_iter()
            .map(|s| inner.snapshot(s))
            .collect();
        let mut all: Vec<TransferSnapshot> = {
            let history = lock(&inner.history);
            let mut all: Vec<TransferSnapshot> = live
                .iter()
                .filter(|s| !history.was_removed(&s.id.0))
                .map(|s| inner.with_history(s.clone(), &history))
                .collect();
            all.extend(
                history
                    .list()
                    .iter()
                    .filter(|h| !live.iter().any(|l| l.id == h.id))
                    .cloned(),
            );
            all
        };
        all.retain(|s| match filter {
            TransferFilter::All => true,
            TransferFilter::Active => !s.state.is_terminal(),
            TransferFilter::Finished => s.state.is_terminal(),
        });
        // Active first, then the most recently ended.
        all.sort_by_key(|s| {
            (
                s.state.is_terminal(),
                std::cmp::Reverse(s.ended_at_ms.unwrap_or(u64::MAX)),
            )
        });
        Ok(all.into_iter().map(|s| inner.refresh_peer(s)).collect())
    }

    /// Records where files of a transfer are on this device (the adapter
    /// moved them, e.g. into Android's MediaStore). Unknown names are ignored.
    pub async fn record_file_locations(
        &self,
        transfer_id: TransferId,
        locations: Vec<FileLocation>,
    ) -> Result<(), CoreError> {
        parse_transfer_id(&transfer_id)?;
        lock(&self.inner.history)
            .set_locations(&transfer_id.0, &locations)
            .map_err(history_error)
    }

    /// Forgets all transfer history. Files are not touched.
    pub async fn clear_history(&self) -> Result<(), CoreError> {
        let inner = &self.inner;
        let mut history = lock(&inner.history);
        for s in inner.registry.list() {
            if s.state.is_terminal() {
                history.mark_removed(&s.transfer_id.to_string());
            }
        }
        history.clear().map_err(history_error)
    }

    /// Forgets the transfers with one device. Files are not touched.
    pub async fn forget_history(&self, device_id: DeviceId) -> Result<(), CoreError> {
        let inner = &self.inner;
        let mut history = lock(&inner.history);
        for s in inner.registry.list() {
            if s.state.is_terminal() && s.peer.as_ref().is_some_and(|p| p.device_id == device_id.0)
            {
                history.mark_removed(&s.transfer_id.to_string());
            }
        }
        history.forget(&device_id.0).map_err(history_error)
    }
}

/// A unicast address another LAN device could reach.
fn reachable_lan_ip(ip: &std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            !(v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() || v4.is_multicast())
        }
        std::net::IpAddr::V6(v6) => {
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

fn history_error(e: std::io::Error) -> CoreError {
    CoreError::new(
        CoreErrorCode::StorageUnavailable,
        format!("transfer history: {e}"),
    )
}

fn parse_transfer_id(id: &TransferId) -> Result<xshare_protocol::TransferId, CoreError> {
    xshare_protocol::TransferId::parse(&id.0).map_err(|_| CoreError::invalid("bad transfer id"))
}

fn registry_error(e: RegistryError) -> CoreError {
    match e {
        RegistryError::NotFound => CoreError::invalid("unknown transfer"),
        RegistryError::NotAwaitingDecision => {
            CoreError::invalid("transfer is not waiting for a decision")
        }
        RegistryError::Busy => {
            CoreError::new(CoreErrorCode::ResourceLimit, "too many active transfers")
        }
    }
}

fn peer_key_id(conn: &SecureConnection) -> Result<KeyId, CoreError> {
    let spki = spki_from_cert(&conn.peer_certificate)
        .map_err(|e| CoreError::new(CoreErrorCode::AuthenticationFailed, e.to_string()))?;
    Ok(KeyId::from_spki(&spki))
}

impl Inner {
    fn emit(&self, event: CoreEvent) {
        let _ = self.events.send(event);
    }

    fn warn(&self, code: &str, message: &str) {
        self.emit(CoreEvent::CoreWarning {
            code: code.into(),
            message: message.into(),
        });
    }

    fn mdns(&self) -> Result<Arc<Discovery>, CoreError> {
        let mut mdns = lock(&self.mdns);
        if let Some(m) = mdns.as_ref() {
            return Ok(Arc::clone(m));
        }
        let m = Arc::new(Discovery::start().map_err(|e| {
            CoreError::new(CoreErrorCode::UnsupportedPlatformFeature, e.to_string())
        })?);
        *mdns = Some(Arc::clone(&m));
        Ok(m)
    }

    /// Stores a transfer that just ended in the history.
    /// Catches up with transfers that ended without their final event being
    /// seen (the event stream can drop events when it lags): records them in
    /// history and drops their speed meters. Cheap; idempotent.
    fn reconcile_finished(&self) {
        let ended: Vec<_> = self
            .registry
            .list()
            .into_iter()
            .filter(|s| s.state.is_terminal())
            .map(|s| s.transfer_id)
            .collect();
        {
            let mut rates = lock(&self.rates);
            for id in &ended {
                rates.remove(&id.to_string());
            }
        }
        let missing: Vec<_> = {
            let history = lock(&self.history);
            ended
                .into_iter()
                .filter(|id| {
                    let id = id.to_string();
                    history.get(&id).is_none() && !history.was_removed(&id)
                })
                .collect()
        };
        for id in missing {
            self.remember_finished(id);
        }
    }

    fn remember_finished(&self, id: xshare_protocol::TransferId) {
        let Some(s) = self.registry.snapshot(id) else {
            return;
        };
        let mut snapshot = self.snapshot(s);
        snapshot.ended_at_ms = Some(now_ms());
        if let Err(e) = lock(&self.history).record(snapshot) {
            self.warn("HISTORY_WRITE_FAILED", &format!("transfer history: {e}"));
        }
    }

    /// A live snapshot with what history knows (end time, file locations).
    fn with_history(&self, mut s: TransferSnapshot, history: &HistoryStore) -> TransferSnapshot {
        if let Some(h) = history.get(&s.id.0) {
            s.ended_at_ms = h.ended_at_ms;
            for f in &mut s.files {
                if let Some(hf) = h.files.iter().find(|hf| hf.name == f.name) {
                    f.location.clone_from(&hf.location);
                }
            }
        }
        s
    }

    /// The peer as known now (name, trust), falling back to the stored one.
    fn refresh_peer(&self, mut s: TransferSnapshot) -> TransferSnapshot {
        if let Some(p) = s.peer.as_mut() {
            match self.summary(&p.id.0) {
                Some(now) => *p = now,
                None => p.trust = self.trust_of(&p.id.0),
            }
        }
        s
    }

    fn trust_of(&self, device_id: &str) -> TrustState {
        KeyId::parse(device_id).map_or(TrustState::Unknown, |k| lock(&self.trust).trust_of(&k))
    }

    fn touch(&self, device_id: &str) {
        if let Some(k) = KeyId::parse(device_id) {
            let _ = lock(&self.trust).touch(&k);
        }
        if let Some(d) = lock(&self.devices).get_mut(device_id) {
            d.last_seen_ms = now_ms();
        }
    }

    fn addresses(&self, device_id: &str) -> Vec<SocketAddr> {
        lock(&self.devices)
            .get(device_id)
            .map(|d| d.addresses.clone())
            .unwrap_or_default()
    }

    fn session_config(&self, peer_device_id: &str) -> TransferConfig {
        TransferConfig {
            decision_timeout: self.config.request_timeout(),
            peer_device_id: Some(peer_device_id.to_owned()),
            ..TransferConfig::default()
        }
    }

    /// Connects to a known device and checks that the TLS key is the one its
    /// ID claims (discovery metadata is never identity, guardrail 8).
    async fn connect_verified(&self, device_id: &DeviceId) -> Result<SecureConnection, CoreError> {
        let addrs = self.addresses(&device_id.0);
        if addrs.is_empty() {
            return Err(CoreError::new(
                CoreErrorCode::DeviceUnavailable,
                "no known address for this device",
            ));
        }
        let conn = connect_any(&self.tls, &addrs, CONNECT_TIMEOUT)
            .await
            .map_err(|e| CoreError::new(CoreErrorCode::ConnectionFailed, e.to_string()))?;
        let actual = peer_key_id(&conn)?;
        if actual.as_str() != device_id.0 {
            return Err(CoreError::new(
                CoreErrorCode::AuthenticationFailed,
                "the device at that address has a different key than announced",
            ));
        }
        Ok(conn)
    }

    fn summary(&self, device_id: &str) -> Option<DeviceSummary> {
        let key = KeyId::parse(device_id);
        let (trust, record_name, record_seen) = match &key {
            Some(k) => {
                let store = lock(&self.trust);
                let rec = store.list().find(|r| &r.device_id == k).cloned();
                (
                    store.trust_of(k),
                    rec.as_ref().map(|r| r.display_name.clone()),
                    rec.map(|r| r.last_seen.saturating_mul(1000)),
                )
            }
            None => (TrustState::Unknown, None, None),
        };
        let devices = lock(&self.devices);
        let known = devices.get(device_id);
        if known.is_none() && record_name.is_none() {
            return None;
        }
        let display_name = match (known, &record_name) {
            // A paired device keeps the name saved at pairing.
            (_, Some(n)) if trust == TrustState::Trusted => n.clone(),
            (Some(k), _) if !k.display_name.is_empty() => k.display_name.clone(),
            (_, Some(n)) => n.clone(),
            _ => "Unknown device".into(),
        };
        Some(DeviceSummary {
            id: DeviceId(device_id.to_owned()),
            fingerprint: fingerprint_of(device_id),
            display_name,
            platform: known.map_or(Platform::Unknown, |k| k.platform),
            endpoint: known
                .filter(|k| !k.addresses.is_empty())
                .map(|k| EndpointSummary {
                    addresses: k.addresses.iter().map(ToString::to_string).collect(),
                    source: k.source,
                }),
            protocol_versions: known
                .map(|k| k.protocol_versions.clone())
                .unwrap_or_default(),
            trust,
            last_seen_ms: known.map(|k| k.last_seen_ms).max(record_seen).unwrap_or(0),
        })
    }

    fn device_updated(&self, device_id: &str) {
        if let Some(s) = self.summary(device_id) {
            self.emit(CoreEvent::DeviceUpdated(s));
        }
    }

    /// Records what a peer said about itself in an authenticated session.
    fn note_peer(&self, peer: &PeerInfo, addr: Option<SocketAddr>) {
        let mut devices = lock(&self.devices);
        let entry = devices
            .entry(peer.device_id.clone())
            .or_insert_with(|| KnownDevice {
                display_name: String::new(),
                platform: Platform::Unknown,
                protocol_versions: Vec::new(),
                addresses: Vec::new(),
                source: EndpointSource::Manual,
                last_seen_ms: 0,
            });
        entry.display_name.clone_from(&peer.display_name);
        entry.platform = peer.platform;
        entry.last_seen_ms = now_ms();
        let _ = addr; // inbound source ports are ephemeral: never stored as endpoints
    }

    fn on_found(&self, d: DiscoveredDevice) {
        let is_new;
        {
            let mut devices = lock(&self.devices);
            is_new = !devices.contains_key(&d.device_id);
            let entry = devices
                .entry(d.device_id.clone())
                .or_insert_with(|| KnownDevice {
                    display_name: String::new(),
                    platform: Platform::Unknown,
                    protocol_versions: Vec::new(),
                    addresses: Vec::new(),
                    source: EndpointSource::Discovered,
                    last_seen_ms: 0,
                });
            entry.display_name = d.display_name;
            entry.platform = d.platform;
            entry.protocol_versions = d.protocol_majors;
            entry.addresses = d.addresses;
            entry.source = EndpointSource::Discovered;
            entry.last_seen_ms = now_ms();
        }
        if let Some(s) = self.summary(&d.device_id) {
            self.emit(if is_new {
                CoreEvent::DeviceDiscovered(s)
            } else {
                CoreEvent::DeviceUpdated(s)
            });
        }
    }

    fn on_lost(&self, device_id: &str) {
        let removed = {
            let mut devices = lock(&self.devices);
            match devices.get(device_id) {
                Some(d) if d.source == EndpointSource::Discovered => {
                    devices.remove(device_id);
                    true
                }
                _ => false,
            }
        };
        if removed {
            self.emit(CoreEvent::DeviceLost {
                device_id: DeviceId(device_id.to_owned()),
            });
        }
    }

    fn insert_pairing(&self, device_id: &str, p: PendingPairing) -> Result<(), CoreError> {
        let mut pairings = lock(&self.pairings);
        if pairings.contains_key(device_id) {
            return Err(CoreError::invalid(
                "a pairing with this device is already in progress",
            ));
        }
        pairings.insert(device_id.to_owned(), p);
        Ok(())
    }

    /// Pins the key if both sides confirmed, publishes the outcome, and
    /// answers a waiting `confirm_pairing`.
    fn finish_pairing(
        &self,
        device_id: &str,
        spki: &[u8],
        result: Result<PairingOutcome, TransferError>,
        outcome_tx: oneshot::Sender<Result<PairingResult, CoreError>>,
    ) {
        let result: Result<PairingResult, CoreError> = match result {
            Ok(PairingOutcome::Paired(peer)) => lock(&self.trust)
                .trust(spki, &peer.display_name)
                .map(|id| {
                    PairingResult::Paired(TrustedDevice {
                        fingerprint: id.short_fingerprint(),
                        id: DeviceId(id.as_str().to_owned()),
                        display_name: peer.display_name.clone(),
                    })
                })
                .map_err(CoreError::from),
            Ok(PairingOutcome::Declined { by }) => Ok(PairingResult::Declined {
                by_peer: by == Origin::Peer,
            }),
            Err(e) => Err(CoreError::new(
                match category(e.code) {
                    CoreErrorCode::AuthenticationFailed => CoreErrorCode::AuthenticationFailed,
                    _ => CoreErrorCode::PairingFailed,
                },
                e.to_string(),
            )),
        };
        lock(&self.pairings).remove(device_id);
        self.emit(CoreEvent::PairingCompleted {
            device_id: DeviceId(device_id.to_owned()),
            result: result.as_ref().ok().cloned(),
            error: result.as_ref().err().map(|e| e.message.clone()),
        });
        self.device_updated(device_id);
        let _ = outcome_tx.send(result);
    }

    fn snapshot(&self, s: xshare_transfer::TransferSnapshot) -> TransferSnapshot {
        let peer = s.peer.as_ref().and_then(|p| {
            self.summary(&p.device_id).or_else(|| {
                Some(DeviceSummary {
                    id: DeviceId(p.device_id.clone()),
                    fingerprint: fingerprint_of(&p.device_id),
                    display_name: p.display_name.clone(),
                    platform: p.platform,
                    endpoint: None,
                    protocol_versions: Vec::new(),
                    trust: self.trust_of(&p.device_id),
                    last_seen_ms: 0,
                })
            })
        });
        TransferSnapshot {
            id: TransferId(s.transfer_id.to_string()),
            direction: s.direction,
            peer,
            state: s.state,
            files: s
                .files
                .iter()
                .map(|f| FileSummary {
                    name: f.relative_path.clone(),
                    size: f.size,
                    location: None,
                })
                .collect(),
            total_bytes: s.progress.bytes_total,
            completed_bytes: s.progress.bytes_done,
            files_total: s.progress.files_total,
            files_completed: s.progress.files_done,
            bytes_per_second: if s.state.is_terminal() {
                None
            } else {
                lock(&self.rates)
                    .get(&s.transfer_id.to_string())
                    .and_then(RateMeter::bytes_per_second)
            },
            error: s.error.as_ref().map(transfer_error_info),
            ended_at_ms: None,
        }
    }
}

/// Maps engine events to API events.
async fn forward_transfer_events(weak: std::sync::Weak<Inner>) {
    let mut rx = match weak.upgrade() {
        Some(inner) => inner.registry.subscribe(),
        None => return,
    };
    loop {
        let event = match rx.recv().await {
            Ok(e) => e,
            Err(broadcast::error::RecvError::Lagged(n)) => {
                if let Some(inner) = weak.upgrade() {
                    // A dropped "ended" event must not lose the history record.
                    inner.reconcile_finished();
                    inner.warn(
                        "EVENTS_DROPPED",
                        &format!("{n} transfer events dropped; re-read snapshots"),
                    );
                }
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => return,
        };
        let Some(inner) = weak.upgrade() else { return };
        let mapped = match event {
            TransferEvent::Created(s) => {
                if s.direction == Direction::Receive {
                    // Announced to the UI when it needs a decision.
                    continue;
                }
                CoreEvent::TransferCreated(inner.snapshot(s))
            }
            TransferEvent::IncomingRequest(offer) => {
                match inner.registry.snapshot(offer.transfer_id) {
                    Some(s) => CoreEvent::IncomingTransferRequested(inner.snapshot(s)),
                    None => continue,
                }
            }
            TransferEvent::StateChanged {
                transfer_id,
                from,
                to,
                error,
            } => {
                if to.is_terminal() {
                    lock(&inner.rates).remove(&transfer_id.to_string());
                    inner.remember_finished(transfer_id);
                }
                CoreEvent::TransferStateChanged {
                    transfer_id: TransferId(transfer_id.to_string()),
                    from,
                    to,
                    error: error.as_ref().map(transfer_error_info),
                }
            }
            TransferEvent::Progress {
                transfer_id,
                progress,
            } => {
                let id = transfer_id.to_string();
                let bytes_per_second = {
                    let mut rates = lock(&inner.rates);
                    let meter = rates.entry(id.clone()).or_default();
                    meter.record(std::time::Instant::now(), progress.bytes_done);
                    meter.bytes_per_second()
                };
                CoreEvent::TransferProgress {
                    transfer_id: TransferId(id),
                    completed_bytes: progress.bytes_done,
                    total_bytes: progress.bytes_total,
                    files_completed: progress.files_done,
                    files_total: progress.files_total,
                    bytes_per_second,
                }
            }
        };
        inner.emit(mapped);
    }
}

/// Accepts connections until cancelled; each runs in its own task.
async fn accept_loop(
    weak: std::sync::Weak<Inner>,
    listener: TlsListener,
    cancel: CancellationToken,
) {
    let handshakes = Arc::new(Semaphore::new(MAX_INBOUND_HANDSHAKES));
    loop {
        let conn = tokio::select! {
            () = cancel.cancelled() => return,
            c = listener.accept() => c,
        };
        let Ok(conn) = conn else { continue };
        let Ok(permit) = Arc::clone(&handshakes).try_acquire_owned() else {
            continue; // overloaded: drop the connection
        };
        let Some(inner) = weak.upgrade() else { return };
        tokio::spawn(async move {
            handle_inbound(inner, conn, permit).await;
        });
    }
}

async fn handle_inbound(
    inner: Arc<Inner>,
    conn: SecureConnection,
    permit: tokio::sync::OwnedSemaphorePermit,
) {
    let Ok(key) = peer_key_id(&conn) else { return };
    let peer_id = key.as_str().to_owned();
    if inner.trust_of(&peer_id) == TrustState::Blocked {
        return; // blocked devices are dropped silently
    }
    let SecureConnection {
        reader,
        writer,
        peer_certificate,
        pairing_secret,
        peer_addr,
    } = conn;
    let config = inner.session_config(&peer_id);
    let cancel = inner.shutdown.child_token();
    let Ok(inbound) = accept_inbound(reader, writer, &inner.local, &config, &cancel).await else {
        return;
    };
    drop(permit);
    inner.note_peer(inbound.peer(), Some(peer_addr));
    match inbound.kind() {
        InboundKind::Pairing => {
            let Ok(spki) = spki_from_cert(&peer_certificate) else {
                return;
            };
            let code = pairing::code_from_secret(&pairing_secret);
            let (decide_tx, decide_rx) = oneshot::channel();
            let (outcome_tx, outcome_rx) = oneshot::channel();
            let challenge = PairingChallenge {
                device_id: DeviceId(peer_id.clone()),
                fingerprint: fingerprint_of(&peer_id),
                display_name: inbound.peer().display_name.clone(),
                code: code.clone(),
                incoming: true,
            };
            if inner
                .insert_pairing(
                    &peer_id,
                    PendingPairing {
                        challenge: Some(challenge.clone()),
                        decide: Some(decide_tx),
                        outcome: Some(outcome_rx),
                        cancel: cancel.clone(),
                    },
                )
                .is_err()
            {
                return;
            }
            let events = inner.events.clone();
            let result = inbound
                .pair(
                    &inner.local,
                    &config,
                    &code,
                    |_| async move {
                        let _ = events.send(CoreEvent::PairingRequested(challenge));
                        decide_rx.await.unwrap_or(false)
                    },
                    cancel,
                )
                .await;
            inner.finish_pairing(&peer_id, &spki, result, outcome_tx);
        }
        InboundKind::Transfer => {
            let tracker = inner.registry.incoming();
            let paired_only = inner.config.incoming_policy == IncomingPolicy::PairedOnly;
            let trusted = inner.trust_of(&peer_id) == TrustState::Trusted;
            let t2 = tracker.clone();
            // `Decision::Accept` (without a path) is never produced here, so
            // this fallback destination is unused.
            let fallback = inner.services.app_storage_dir.clone().unwrap_or_default();
            let result = inbound
                .receive(
                    &inner.local,
                    &fallback,
                    config,
                    move |_| async move {
                        if paired_only && !trusted {
                            Decision::RequirePairing
                        } else {
                            t2.user_decision().await
                        }
                    },
                    &tracker,
                )
                .await;
            if let Ok(outcome) = &result {
                inner.touch(&peer_id);
                let saved: Vec<FileLocation> = outcome
                    .files
                    .iter()
                    .map(|f| FileLocation {
                        name: f.relative_path.clone(),
                        location: f.path.display().to_string(),
                    })
                    .collect();
                let _ =
                    lock(&inner.history).set_locations(&outcome.transfer_id.to_string(), &saved);
            }
            debug_assert!(
                tracker.state().is_terminal() || tracker.state() == TransferState::RequestReceived
            );
        }
    }
}

/// Files waiting for their send task.
/// Loopback, private (RFC 1918, IPv6 unique-local) or link-local: an address
/// a device on the same network can have.
fn on_local_network(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return on_local_network(std::net::IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// A file or folder on this device's disk, to send.
enum LocalSource {
    File(PathBuf),
    Folder(PathBuf),
}

/// Files and folders, in the order chosen, ready to send.
/// Also returns how many items inside folders were left out.
async fn prepare_local(sources: &[LocalSource]) -> Result<(Vec<SourceFile>, usize), TransferError> {
    let mut out = Vec::new();
    let mut skipped = 0;
    for s in sources {
        match s {
            LocalSource::File(p) => out.extend(prepare_sources(std::slice::from_ref(p)).await?),
            LocalSource::Folder(p) => {
                let folder = prepare_folder(p).await?;
                skipped += folder.skipped;
                out.extend(folder.files);
            }
        }
    }
    Ok((out, skipped))
}

/// Files the platform opened. One inside a folder (name has a `/`) whose name
/// can't be sent is left out and counted; a file picked on its own, or a
/// folder with nothing sendable left, fails.
fn prepare_opened_all(files: Vec<OpenedSource>) -> Result<(Vec<SourceFile>, usize), TransferError> {
    let mut out = Vec::new();
    let mut skipped = 0;
    let mut first_bad = None;
    for f in files {
        let in_folder = f.display_name.contains('/');
        match prepare_opened(f.file, &f.display_name) {
            Ok(s) => out.push(s),
            Err(e) if in_folder && e.code == ErrorCode::PathUnsafe => {
                skipped += 1;
                first_bad.get_or_insert(e);
            }
            Err(e) => return Err(e),
        }
    }
    match first_bad {
        Some(e) if out.is_empty() => Err(e),
        _ => Ok((out, skipped)),
    }
}

enum Pending {
    Paths(Vec<LocalSource>),
    Opened(Vec<OpenedSource>),
}
