//! Announcement format (`docs/PROTOCOL.md` §3.1) and validation.
//!
//! ```text
//! instance: xshare-<first 16 hex chars of device id>
//! SRV:      port of the TLS listener
//! TXT:      txtvers=1  id=<64 hex>  name=<display name>  pf=<platform>  pv=<majors, comma-separated>
//! ```
//!
//! Records come from anyone on the network, so parsing is strict: missing or
//! malformed required keys reject the record; unknown keys are ignored.

use std::net::{IpAddr, SocketAddr};

use xshare_protocol::message::{Platform, validate_display_name};
use xshare_protocol::version::PROTOCOL_MAJOR;

/// TXT format version.
pub const TXT_VERSION: &str = "1";
/// Instance-name prefix.
pub const INSTANCE_PREFIX: &str = "xshare-";
/// Max bytes of the `name` value (a TXT string holds 255 bytes incl. `name=`).
pub const MAX_NAME_BYTES: usize = 249;
/// Max protocol majors listed in `pv`.
pub const MAX_MAJORS: usize = 16;
/// Max addresses kept per device.
pub const MAX_ADDRESSES: usize = 16;

/// What this device announces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    /// Key-derived device ID (64 lowercase hex).
    pub device_id: String,
    /// Display name (truncated to fit a TXT string if needed).
    pub display_name: String,
    /// Platform label.
    pub platform: Platform,
    /// TCP port of the TLS listener.
    pub port: u16,
}

impl Announcement {
    /// DNS-SD instance name.
    pub fn instance_name(&self) -> String {
        format!(
            "{INSTANCE_PREFIX}{}",
            &self.device_id[..16.min(self.device_id.len())]
        )
    }

    /// TXT key/value pairs.
    pub fn txt(&self) -> Vec<(String, String)> {
        vec![
            ("txtvers".into(), TXT_VERSION.into()),
            ("id".into(), self.device_id.clone()),
            (
                "name".into(),
                truncate_utf8(&self.display_name, MAX_NAME_BYTES).into(),
            ),
            ("pf".into(), self.platform.as_str().into()),
            ("pv".into(), PROTOCOL_MAJOR.to_string()),
        ]
    }
}

fn truncate_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// A validated, **untrusted** peer announcement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredDevice {
    /// Claimed device ID. Must be confirmed by TLS after connecting.
    pub device_id: String,
    /// Claimed display name.
    pub display_name: String,
    /// Claimed platform.
    pub platform: Platform,
    /// Protocol majors the peer says it supports.
    pub protocol_majors: Vec<u16>,
    /// Whether we share a protocol major with it.
    pub compatible: bool,
    /// Candidate endpoints, best first (private IPv4, global IPv6, then loopback).
    pub addresses: Vec<SocketAddr>,
}

/// Why an announcement was ignored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecordError {
    /// A required TXT key is missing.
    #[error("missing TXT key {0:?}")]
    Missing(&'static str),
    /// A TXT value is malformed.
    #[error("invalid TXT value for {0:?}")]
    Invalid(&'static str),
    /// Unsupported `txtvers`.
    #[error("unsupported txtvers")]
    UnsupportedTxtVersion,
    /// The instance name does not match the announced device ID.
    #[error("instance name does not match device id")]
    InstanceMismatch,
    /// No usable address or port.
    #[error("no usable address")]
    NoAddress,
}

fn is_device_id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Address preference: lower sorts first; `None` means unusable.
fn rank(ip: &IpAddr) -> Option<u8> {
    match ip {
        IpAddr::V4(v4) if v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast() => None,
        IpAddr::V4(v4) if v4.is_loopback() => Some(3),
        IpAddr::V4(v4) if v4.is_link_local() => Some(1),
        IpAddr::V4(_) => Some(0),
        IpAddr::V6(v6) if v6.is_unspecified() || v6.is_multicast() => None,
        // Link-local IPv6 needs a scope id we do not carry: skip.
        IpAddr::V6(v6) if v6.is_unicast_link_local() => None,
        IpAddr::V6(v6) if v6.is_loopback() => Some(3),
        IpAddr::V6(_) => Some(2),
    }
}

/// Validates a raw DNS-SD record. `txt` yields (key, value) pairs as
/// received; `instance` is the unescaped instance name.
pub fn parse<'a>(
    instance: &str,
    port: u16,
    addresses: impl IntoIterator<Item = IpAddr>,
    txt: impl IntoIterator<Item = (&'a str, Option<&'a [u8]>)>,
) -> Result<DiscoveredDevice, RecordError> {
    let (mut txtvers, mut id, mut name, mut pf, mut pv) = (None, None, None, None, None);
    for (key, value) in txt {
        // DNS-SD keys are case-insensitive; the first occurrence wins (RFC 6763 §6.4).
        let slot = match key.to_ascii_lowercase().as_str() {
            "txtvers" => &mut txtvers,
            "id" => &mut id,
            "name" => &mut name,
            "pf" => &mut pf,
            "pv" => &mut pv,
            _ => continue,
        };
        if slot.is_none() {
            *slot = Some(value.unwrap_or_default());
        }
    }
    let text = |v: Option<&[u8]>, key: &'static str| -> Result<String, RecordError> {
        let v = v.ok_or(RecordError::Missing(key))?;
        std::str::from_utf8(v)
            .map(str::to_owned)
            .map_err(|_| RecordError::Invalid(key))
    };
    if text(txtvers, "txtvers")? != TXT_VERSION {
        return Err(RecordError::UnsupportedTxtVersion);
    }
    let device_id = text(id, "id")?;
    if !is_device_id(&device_id) {
        return Err(RecordError::Invalid("id"));
    }
    if instance != format!("{INSTANCE_PREFIX}{}", &device_id[..16]) {
        return Err(RecordError::InstanceMismatch);
    }
    let display_name = text(name, "name")?;
    if display_name.len() > MAX_NAME_BYTES || validate_display_name(&display_name).is_err() {
        return Err(RecordError::Invalid("name"));
    }
    let platform = match pf {
        Some(v) => Platform::from_wire(&text(Some(v), "pf")?),
        None => Platform::Unknown,
    };
    let pv = text(pv, "pv")?;
    let mut protocol_majors = Vec::new();
    for part in pv.split(',') {
        let major: u16 = part
            .trim()
            .parse()
            .map_err(|_| RecordError::Invalid("pv"))?;
        if !protocol_majors.contains(&major) {
            protocol_majors.push(major);
        }
    }
    if protocol_majors.is_empty() || protocol_majors.len() > MAX_MAJORS {
        return Err(RecordError::Invalid("pv"));
    }
    if port == 0 {
        return Err(RecordError::NoAddress);
    }
    let mut ranked: Vec<(u8, IpAddr)> = addresses
        .into_iter()
        .filter_map(|ip| rank(&ip).map(|r| (r, ip)))
        .collect();
    ranked.sort();
    ranked.dedup();
    let addresses: Vec<SocketAddr> = ranked
        .into_iter()
        .take(MAX_ADDRESSES)
        .map(|(_, ip)| SocketAddr::new(ip, port))
        .collect();
    if addresses.is_empty() {
        return Err(RecordError::NoAddress);
    }
    Ok(DiscoveredDevice {
        compatible: protocol_majors.contains(&PROTOCOL_MAJOR),
        device_id,
        display_name,
        platform,
        protocol_majors,
        addresses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "969140d116039b5a4acc91fc89a272628664ca615bad8763f19b298330cc12f9";

    fn ann() -> Announcement {
        Announcement {
            device_id: ID.into(),
            display_name: "Alice's Mac".into(),
            platform: Platform::MacOs,
            port: 47800,
        }
    }

    fn parse_ann(
        a: &Announcement,
        extra: &[(&str, &str)],
    ) -> Result<DiscoveredDevice, RecordError> {
        let txt = a.txt();
        let mut pairs: Vec<(&str, Option<&[u8]>)> = extra
            .iter()
            .map(|(k, v)| (*k, Some(v.as_bytes())))
            .collect();
        pairs.extend(txt.iter().map(|(k, v)| (k.as_str(), Some(v.as_bytes()))));
        parse(
            &a.instance_name(),
            a.port,
            [
                "192.168.1.20".parse().unwrap(),
                "127.0.0.1".parse().unwrap(),
            ],
            pairs,
        )
    }

    #[test]
    fn round_trip() {
        let d = parse_ann(&ann(), &[]).unwrap();
        assert_eq!(d.device_id, ID);
        assert_eq!(d.display_name, "Alice's Mac");
        assert_eq!(d.platform, Platform::MacOs);
        assert!(d.compatible);
        assert_eq!(d.addresses[0], "192.168.1.20:47800".parse().unwrap());
        assert_eq!(d.addresses[1], "127.0.0.1:47800".parse().unwrap());
        for (k, v) in ann().txt() {
            assert!(k.len() + 1 + v.len() <= 255, "{k} fits a TXT string");
        }
    }

    #[test]
    fn long_names_are_truncated_on_char_boundaries() {
        let mut a = ann();
        a.display_name = "é".repeat(200); // 400 bytes
        let d = parse_ann(&a, &[]).unwrap();
        assert!(d.display_name.len() <= MAX_NAME_BYTES);
        assert!(d.display_name.chars().all(|c| c == 'é'));
    }

    #[test]
    fn hostile_records_are_rejected() {
        let a = ann();
        let bad = |instance: &str, port: u16, ips: Vec<IpAddr>, txt: Vec<(&str, &str)>| {
            parse(
                instance,
                port,
                ips,
                txt.into_iter().map(|(k, v)| (k, Some(v.as_bytes()))),
            )
        };
        let lan = || vec!["10.0.0.2".parse().unwrap()];
        let base = |skip: &str| -> Vec<(&'static str, &'static str)> {
            [
                ("txtvers", "1"),
                ("id", ID),
                ("name", "A"),
                ("pf", "macos"),
                ("pv", "1"),
            ]
            .into_iter()
            .filter(|(k, _)| *k != skip)
            .collect()
        };
        let inst = a.instance_name();
        assert_eq!(
            bad(&inst, 1, lan(), base("id")),
            Err(RecordError::Missing("id"))
        );
        assert_eq!(
            bad(&inst, 1, lan(), base("name")),
            Err(RecordError::Missing("name"))
        );
        assert_eq!(
            bad(&inst, 1, lan(), base("pv")),
            Err(RecordError::Missing("pv"))
        );
        assert_eq!(
            bad(&inst, 1, lan(), base("txtvers")),
            Err(RecordError::Missing("txtvers"))
        );
        // Instance not derived from the id (e.g. copying another device's id).
        assert_eq!(
            bad("xshare-0000000000000000", 1, lan(), base("")),
            Err(RecordError::InstanceMismatch)
        );
        let with = |k: &'static str, v: &'static str| {
            let mut t = vec![(k, v)];
            t.extend(base(k));
            t
        };
        assert_eq!(
            bad(&inst, 1, lan(), with("id", "ABC")),
            Err(RecordError::Invalid("id"))
        );
        assert_eq!(
            bad(&inst, 1, lan(), with("name", "evil\u{202e}gpj.exe")),
            Err(RecordError::Invalid("name"))
        );
        assert_eq!(
            bad(&inst, 1, lan(), with("name", "")),
            Err(RecordError::Invalid("name"))
        );
        assert_eq!(
            bad(&inst, 1, lan(), with("pv", "one")),
            Err(RecordError::Invalid("pv"))
        );
        assert_eq!(
            bad(&inst, 1, lan(), with("txtvers", "2")),
            Err(RecordError::UnsupportedTxtVersion)
        );
        assert_eq!(bad(&inst, 0, lan(), base("")), Err(RecordError::NoAddress));
        assert_eq!(
            bad(
                &inst,
                1,
                vec![
                    "0.0.0.0".parse().unwrap(),
                    "224.0.0.251".parse().unwrap(),
                    "fe80::1".parse().unwrap()
                ],
                base("")
            ),
            Err(RecordError::NoAddress)
        );
        // Invalid UTF-8.
        let raw: Vec<(&str, Option<&[u8]>)> = vec![
            ("txtvers", Some(b"1")),
            ("id", Some(ID.as_bytes())),
            ("name", Some(&[0xff, 0xfe])),
            ("pv", Some(b"1")),
        ];
        assert_eq!(
            parse(&inst, 1, lan(), raw),
            Err(RecordError::Invalid("name"))
        );
    }

    #[test]
    fn lenient_where_safe() {
        let a = ann();
        let inst = a.instance_name();
        let txt = [
            ("ID", ID),        // case-insensitive keys
            ("id", "ignored"), // first occurrence wins
            ("txtvers", "1"),
            ("name", "B"),
            ("pv", "2, 1, 2"), // duplicates folded
            ("pf", "beos"),    // unknown platform
            ("future", "x"),   // unknown key ignored
        ];
        let d = parse(
            &inst,
            9,
            ["10.0.0.3".parse().unwrap()],
            txt.iter().map(|(k, v)| (*k, Some(v.as_bytes()))),
        )
        .unwrap();
        assert_eq!(d.platform, Platform::Unknown);
        assert_eq!(d.protocol_majors, vec![2, 1]);
        assert!(d.compatible);
        let only_v2 = [("txtvers", "1"), ("id", ID), ("name", "B"), ("pv", "2")];
        let d = parse(
            &inst,
            9,
            ["10.0.0.3".parse().unwrap()],
            only_v2.iter().map(|(k, v)| (*k, Some(v.as_bytes()))),
        )
        .unwrap();
        assert!(!d.compatible, "listed, but marked incompatible");
    }
}
