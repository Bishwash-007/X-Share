//! # xshare-discovery
//!
//! Local-network peer discovery over mDNS/DNS-SD (ADR-005,
//! `docs/PROTOCOL.md` §3.1).
//!
//! ## Provides (T-005)
//! - [`record`]: the announcement format and **strict validation of untrusted
//!   announcements** (pure, platform-independent; mobile native NSD/Bonjour
//!   adapters will feed raw records into the same parser).
//! - [`Discovery`]: a desktop mDNS daemon (pure-Rust `mdns-sd`) that
//!   advertises this device while it is ready to receive, browses for peers,
//!   reports network changes, and diagnoses multicast problems
//!   ([`NetworkHealth`]).
//!
//! ## Boundaries
//! - Everything learned from discovery is **untrusted**. It only locates a
//!   candidate. After connecting, the TLS-derived device ID must equal the
//!   announced one, or the connection must be abandoned (§3.1).
//! - Announcements contain no secrets: device ID (a public-key hash), display
//!   name, platform, protocol majors, and port.

mod mdns;
pub mod record;

pub use mdns::{Advertisement, Browser, Discovery, DiscoveryError, DiscoveryEvent, NetworkHealth};
pub use record::{Announcement, DiscoveredDevice, RecordError};

/// DNS-SD service type (ADR-005). Not yet registered with IANA.
pub const SERVICE_TYPE: &str = "_xshare._tcp.local.";
