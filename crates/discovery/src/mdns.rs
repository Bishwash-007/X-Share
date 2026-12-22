//! Desktop mDNS/DNS-SD via the pure-Rust `mdns-sd` daemon.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::Duration;

use mdns_sd::{
    DaemonEvent, DaemonStatus, Receiver, ServiceDaemon, ServiceEvent, ServiceInfo, UnregisterStatus,
};

use crate::SERVICE_TYPE;
use crate::record::{self, Announcement, DiscoveredDevice, RecordError};

/// How long [`Advertisement::withdraw`] waits for the goodbye to be sent.
const WITHDRAW_TIMEOUT: Duration = Duration::from_secs(2);

/// Discovery failure.
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// The mDNS daemon failed.
    #[error("mdns: {0}")]
    Mdns(String),
}

fn mdns_err(e: impl std::fmt::Display) -> DiscoveryError {
    DiscoveryError::Mdns(e.to_string())
}

/// Whether multicast discovery can work on this machine right now, with an
/// actionable explanation when it cannot. It describes only the local side:
/// a network that silently drops multicast (guest Wi-Fi, client isolation,
/// VPN) still reports [`NetworkHealth::Ready`]; callers detect that by
/// finding no peers and must offer manual connection (§3.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkHealth {
    /// Multicast is joined on these non-loopback interfaces.
    Ready {
        /// Interface names.
        interfaces: Vec<String>,
        /// Their routable addresses (no loopback / IPv6 link-local), for
        /// showing a manual-connection endpoint.
        addresses: Vec<IpAddr>,
    },
    /// No non-loopback interface has an address: not connected to a network.
    NoNetwork,
    /// Interfaces exist but multicast could not be set up (firewall, OS
    /// policy, missing permission, or port 5353 unavailable).
    MulticastUnavailable {
        /// Diagnostic detail from the OS.
        detail: String,
    },
}

/// Something learned from the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryEvent {
    /// A valid announcement appeared or changed. **Untrusted.**
    Found(DiscoveredDevice),
    /// A previously found device withdrew or expired.
    Lost {
        /// Its claimed device ID.
        device_id: String,
    },
    /// An announcement for our service type was malformed and ignored.
    Ignored {
        /// Instance name as received.
        instance: String,
        /// Why.
        reason: RecordError,
    },
    /// Local IP addresses changed (interface up/down, Wi-Fi switch).
    /// Results may be stale; the daemon re-queries automatically.
    NetworkChanged,
}

/// A running mDNS daemon.
pub struct Discovery {
    daemon: ServiceDaemon,
}

impl Discovery {
    /// Starts the daemon (one background thread).
    pub fn start() -> Result<Self, DiscoveryError> {
        Ok(Self {
            daemon: ServiceDaemon::new().map_err(mdns_err)?,
        })
    }

    /// Reports the local multicast setup.
    pub async fn health(&self) -> NetworkHealth {
        let status = match self.daemon.status() {
            Ok(rx) => rx.recv_async().await,
            Err(e) => {
                return NetworkHealth::MulticastUnavailable {
                    detail: e.to_string(),
                };
            }
        };
        let state = match status {
            Ok(DaemonStatus::Running(state)) => state,
            Ok(_) | Err(_) => {
                return NetworkHealth::MulticastUnavailable {
                    detail: "mDNS daemon is not running".into(),
                };
            }
        };
        let (v4, v6) = (state.ipv4_socket(), state.ipv6_socket());
        if !v4.is_bound() && !v6.is_bound() {
            let detail = [v4.bind_error(), v6.bind_error()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("; ");
            return NetworkHealth::MulticastUnavailable {
                detail: format!("cannot open the mDNS socket (UDP 5353): {detail}"),
            };
        }
        let mut joined = Vec::new();
        let mut addresses = Vec::new();
        let mut errors = Vec::new();
        let mut any_interface = false;
        for intf in state.enabled_intfs() {
            for m in [intf.ipv4(), intf.ipv6()].into_iter().flatten() {
                if m.addrs().iter().any(IpAddr::is_loopback) {
                    continue;
                }
                any_interface = true;
                if m.is_joined() {
                    if !joined.iter().any(|n| n == intf.name()) {
                        joined.push(intf.name().to_owned());
                    }
                    addresses.extend(m.addrs().iter().filter(|ip| match ip {
                        IpAddr::V4(_) => true,
                        IpAddr::V6(v6) => !v6.is_unicast_link_local(),
                    }));
                } else if let Some(e) = m.join_error() {
                    errors.push(format!("{}: {e}", intf.name()));
                }
            }
        }
        if !joined.is_empty() {
            addresses.sort();
            addresses.dedup();
            NetworkHealth::Ready {
                interfaces: joined,
                addresses,
            }
        } else if !any_interface {
            NetworkHealth::NoNetwork
        } else {
            NetworkHealth::MulticastUnavailable {
                detail: if errors.is_empty() {
                    "no interface joined the mDNS multicast group".into()
                } else {
                    errors.join("; ")
                },
            }
        }
    }

    /// Test hook: stop using every interface, as on a machine with no usable
    /// network, so [`Self::health`] and fallback paths can be exercised.
    #[doc(hidden)]
    pub fn disable_all_interfaces_for_tests(&self) -> Result<(), DiscoveryError> {
        self.daemon
            .disable_interface(mdns_sd::IfKind::All)
            .map_err(mdns_err)
    }

    /// Announces this device until the returned handle is withdrawn or dropped.
    /// Call only while ready to receive (ADR-005).
    pub fn advertise(&self, announcement: &Announcement) -> Result<Advertisement, DiscoveryError> {
        let instance = announcement.instance_name();
        let host = format!("{instance}.local.");
        let txt: HashMap<String, String> = announcement.txt().into_iter().collect();
        let info = ServiceInfo::new(SERVICE_TYPE, &instance, &host, "", announcement.port, txt)
            .map_err(mdns_err)?
            .enable_addr_auto();
        let fullname = info.get_fullname().to_owned();
        self.daemon.register(info).map_err(mdns_err)?;
        Ok(Advertisement {
            daemon: self.daemon.clone(),
            fullname: Some(fullname),
        })
    }

    /// Browses for peers. Announcements carrying `own_device_id` are skipped.
    pub fn browse(&self, own_device_id: Option<&str>) -> Result<Browser, DiscoveryError> {
        Ok(Browser {
            events: self.daemon.browse(SERVICE_TYPE).map_err(mdns_err)?,
            monitor: self.daemon.monitor().ok(),
            daemon: self.daemon.clone(),
            own: own_device_id.map(str::to_owned),
            known: HashMap::new(),
        })
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// An active announcement.
pub struct Advertisement {
    daemon: ServiceDaemon,
    fullname: Option<String>,
}

impl Advertisement {
    /// Stops announcing and waits (briefly) for the goodbye to go out, so
    /// peers drop the entry immediately instead of after the TTL.
    pub async fn withdraw(mut self) {
        if let Some(name) = self.fullname.take()
            && let Ok(rx) = self.daemon.unregister(&name)
        {
            let _: Result<Result<UnregisterStatus, _>, _> =
                tokio::time::timeout(WITHDRAW_TIMEOUT, rx.recv_async()).await;
        }
    }
}

impl Drop for Advertisement {
    fn drop(&mut self) {
        if let Some(name) = self.fullname.take() {
            let _ = self.daemon.unregister(&name);
        }
    }
}

/// A stream of [`DiscoveryEvent`]s.
pub struct Browser {
    events: Receiver<ServiceEvent>,
    monitor: Option<Receiver<DaemonEvent>>,
    daemon: ServiceDaemon,
    own: Option<String>,
    /// fullname → device id, for `Lost` events.
    known: HashMap<String, String>,
}

impl Browser {
    /// Next event, or `None` when the daemon has stopped.
    pub async fn next(&mut self) -> Option<DiscoveryEvent> {
        loop {
            let Some(monitor) = self.monitor.clone() else {
                let ev = self.events.recv_async().await.ok()?;
                if let Some(out) = self.on_service(ev) {
                    return Some(out);
                }
                continue;
            };
            tokio::select! {
                ev = self.events.recv_async() => {
                    if let Some(out) = self.on_service(ev.ok()?) {
                        return Some(out);
                    }
                }
                ev = monitor.recv_async() => match ev {
                    Ok(DaemonEvent::IpAdd(_) | DaemonEvent::IpDel(_)) => {
                        return Some(DiscoveryEvent::NetworkChanged);
                    }
                    Ok(_) => {}
                    // Monitor closed: keep serving browse events.
                    Err(_) => self.monitor = None,
                },
            }
        }
    }

    fn on_service(&mut self, event: ServiceEvent) -> Option<DiscoveryEvent> {
        match event {
            ServiceEvent::ServiceResolved(svc) => {
                let instance = mdns_sd::instance_name_unescaped(&svc.fullname);
                let addresses = svc.get_addresses().iter().map(|a| a.to_ip_addr());
                let txt = svc
                    .get_properties()
                    .iter()
                    .map(|p| (p.key(), p.val()))
                    .collect::<Vec<_>>();
                match record::parse(&instance, svc.get_port(), addresses, txt) {
                    Ok(device) if self.own.as_deref() == Some(device.device_id.as_str()) => None,
                    Ok(device) => {
                        self.known
                            .insert(svc.fullname.clone(), device.device_id.clone());
                        Some(DiscoveryEvent::Found(device))
                    }
                    Err(reason) => Some(DiscoveryEvent::Ignored { instance, reason }),
                }
            }
            ServiceEvent::ServiceRemoved(_, fullname) => self
                .known
                .remove(&fullname)
                .map(|device_id| DiscoveryEvent::Lost { device_id }),
            _ => None,
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.daemon.stop_browse(SERVICE_TYPE);
    }
}

impl std::fmt::Debug for Discovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Discovery").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Advertisement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Advertisement").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Browser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browser").finish_non_exhaustive()
    }
}
