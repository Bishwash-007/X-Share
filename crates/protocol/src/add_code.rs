//! The "add a device" code a device shows as a QR code (`docs/PROTOCOL.md`).
//!
//! `xshare://add?v=1&id=<64 lowercase hex>&a=<ip:port>[&a=…]&n=<name>`
//!
//! It tells a scanner where to connect and which key to expect. It is not
//! pairing: the peer's key is checked on connect and trust still needs the
//! verification code (`docs/IDENTITY_AND_PAIRING.md`). Nothing in it is secret.

use std::fmt::Write as _;
use std::net::SocketAddr;

use crate::message::validate_display_name;

const PREFIX: &str = "xshare://add?";
/// Longest code accepted (a QR code holds far more; this bounds parsing work).
pub const MAX_ADD_CODE_BYTES: usize = 1024;
/// Most addresses a code may list.
pub const MAX_ADD_CODE_ADDRESSES: usize = 4;

/// A parsed add code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddCode {
    /// The device ID (64 lowercase hex characters) the connection must reach.
    pub device_id: String,
    /// Where to connect, best first.
    pub addresses: Vec<SocketAddr>,
    /// Display name, shown while connecting (not authenticated).
    pub name: Option<String>,
}

/// Why a string is not an add code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not an XShare code: {0}")]
pub struct AddCodeError(&'static str);

impl AddCode {
    /// Parses a scanned string strictly; unknown parameters are ignored.
    pub fn parse(s: &str) -> Result<Self, AddCodeError> {
        if s.len() > MAX_ADD_CODE_BYTES {
            return Err(AddCodeError("too long"));
        }
        let query = s
            .strip_prefix(PREFIX)
            .ok_or(AddCodeError("not an xshare://add link"))?;
        let (mut version, mut id, mut name) = (None, None, None);
        let mut addresses = Vec::new();
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (key, raw) = pair
                .split_once('=')
                .ok_or(AddCodeError("parameter without value"))?;
            let value = decode(raw).ok_or(AddCodeError("bad percent-encoding"))?;
            match key {
                "v" => set_once(&mut version, value)?,
                "id" => set_once(&mut id, value)?,
                "n" => set_once(&mut name, value)?,
                "a" => {
                    if addresses.len() == MAX_ADD_CODE_ADDRESSES {
                        return Err(AddCodeError("too many addresses"));
                    }
                    addresses.push(value.parse().map_err(|_| AddCodeError("bad address"))?);
                }
                _ => {}
            }
        }
        if version.as_deref() != Some("1") {
            return Err(AddCodeError("unsupported version"));
        }
        let device_id = id.ok_or(AddCodeError("missing id"))?;
        if device_id.len() != 64
            || !device_id
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(AddCodeError("bad id"));
        }
        if addresses.is_empty() {
            return Err(AddCodeError("no address"));
        }
        if let Some(n) = &name {
            validate_display_name(n).map_err(|_| AddCodeError("bad name"))?;
        }
        Ok(Self {
            device_id,
            addresses,
            name,
        })
    }

    /// The string to put in the QR code.
    pub fn to_uri(&self) -> String {
        let mut s = format!("{PREFIX}v=1&id={}", self.device_id);
        for a in &self.addresses {
            let _ = write!(s, "&a={}", encode(&a.to_string()));
        }
        if let Some(n) = &self.name {
            let _ = write!(s, "&n={}", encode(n));
        }
        s
    }
}

fn set_once(slot: &mut Option<String>, value: String) -> Result<(), AddCodeError> {
    if slot.replace(value).is_some() {
        return Err(AddCodeError("repeated parameter"));
    }
    Ok(())
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b':' | b'[' | b']')
        {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12";

    fn code(name: Option<&str>, addrs: &[&str]) -> AddCode {
        AddCode {
            device_id: ID.into(),
            addresses: addrs.iter().map(|a| a.parse().unwrap()).collect(),
            name: name.map(Into::into),
        }
    }

    #[test]
    fn round_trips() {
        for c in [
            code(None, &["192.168.1.65:47800"]),
            code(
                Some("Bishwash's A15"),
                &["192.168.1.66:47800", "[fe80::1]:47800"],
            ),
            code(Some("a&b=c%d 😀"), &["[::1]:47800"]),
        ] {
            assert_eq!(AddCode::parse(&c.to_uri()), Ok(c.clone()), "{}", c.to_uri());
        }
    }

    #[test]
    fn ignores_unknown_parameters() {
        let uri = format!("{PREFIX}v=1&future=yes&id={ID}&a=10.0.0.2:1&x=");
        assert_eq!(AddCode::parse(&uri).unwrap().addresses.len(), 1);
    }

    #[test]
    fn rejects_bad_codes() {
        let ok = |q: &str| format!("{PREFIX}{q}");
        let a = "a=10.0.0.2:47800";
        for bad in [
            format!("https://add?v=1&id={ID}&{a}"),
            ok(&format!("v=2&id={ID}&{a}")),
            ok(&format!("id={ID}&{a}")),
            ok(&format!("v=1&id={}&{a}", &ID[..63])),
            ok(&format!("v=1&id={}&{a}", ID.to_uppercase())),
            ok(&format!("v=1&id={ID}")),
            ok(&format!("v=1&id={ID}&{a}&{a}&{a}&{a}&{a}")),
            ok(&format!("v=1&id={ID}&a=10.0.0.2")),
            ok(&format!("v=1&v=1&id={ID}&{a}")),
            ok(&format!("v=1&id={ID}&{a}&n=%ZZ")),
            ok(&format!("v=1&id={ID}&{a}&n=%FF")),
            ok(&format!(
                "v=1&id={ID}&{a}&n={}",
                "x".repeat(MAX_ADD_CODE_BYTES)
            )),
            ok(&format!("v=1&id={ID}&{a}&novalue")),
        ] {
            assert!(AddCode::parse(&bad).is_err(), "accepted {bad}");
        }
    }

    /// Deterministic mutations of valid codes: parsing never panics.
    #[test]
    fn never_panics_on_mutations() {
        let base = code(Some("Mac ✓ & co"), &["192.168.1.65:47800", "[::1]:9"]).to_uri();
        let alphabet = b"%&=?:[]0123456789abcdefxyz\xff /";
        let mut seed: u64 = 0x5eed;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize
        };
        for _ in 0..20_000 {
            let mut bytes = base.as_bytes().to_vec();
            for _ in 0..1 + next() % 4 {
                let i = next() % bytes.len();
                match next() % 3 {
                    0 => bytes[i] = alphabet[next() % alphabet.len()],
                    1 => {
                        bytes.remove(i);
                    }
                    _ => bytes.insert(i, alphabet[next() % alphabet.len()]),
                }
            }
            let _ = AddCode::parse(&String::from_utf8_lossy(&bytes));
        }
    }
}
