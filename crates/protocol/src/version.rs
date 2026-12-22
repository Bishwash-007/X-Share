//! Protocol versions and negotiation (`docs/PROTOCOL.md` §8, §10.4).

use serde::{Deserialize, Serialize};

/// Protocol major version implemented by this crate. Carried in every envelope.
pub const PROTOCOL_MAJOR: u16 = 1;

/// Protocol minor version implemented by this crate.
pub const PROTOCOL_MINOR: u16 = 0;

/// A protocol `major.minor` version.
///
/// Majors may break compatibility; minors only add optional fields/features.
/// Ordering is by `major`, then `minor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProtocolVersion {
    /// Major version.
    pub major: u16,
    /// Minor version.
    pub minor: u16,
}

impl ProtocolVersion {
    /// The version implemented by this crate.
    pub const CURRENT: Self = Self {
        major: PROTOCOL_MAJOR,
        minor: PROTOCOL_MINOR,
    };

    /// Creates a version.
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }
}

/// Selects the highest mutually supported version.
///
/// Picks the highest major present in both lists; for that major the minor is
/// the lower of the two peers' highest supported minors. Returns `None` when
/// the peers share no major version (respond with `UNSUPPORTED_VERSION`).
pub fn negotiate(local: &[ProtocolVersion], remote: &[ProtocolVersion]) -> Option<ProtocolVersion> {
    let max_minor = |list: &[ProtocolVersion], major: u16| {
        list.iter()
            .filter(|v| v.major == major)
            .map(|v| v.minor)
            .max()
    };
    let mut majors: Vec<u16> = local.iter().map(|v| v.major).collect();
    majors.sort_unstable_by(|a, b| b.cmp(a));
    majors.dedup();
    majors.into_iter().find_map(|major| {
        let l = max_minor(local, major)?;
        let r = max_minor(remote, major)?;
        Some(ProtocolVersion::new(major, l.min(r)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn v(major: u16, minor: u16) -> ProtocolVersion {
        ProtocolVersion::new(major, minor)
    }

    #[test]
    fn picks_highest_common_major_and_lower_minor() {
        assert_eq!(
            negotiate(&[v(1, 3), v(2, 0)], &[v(1, 1), v(2, 4)]),
            Some(v(2, 0))
        );
        assert_eq!(negotiate(&[v(1, 3)], &[v(1, 1), v(2, 4)]), Some(v(1, 1)));
    }

    #[test]
    fn no_common_major_is_none() {
        assert_eq!(negotiate(&[v(1, 0)], &[v(2, 0)]), None);
        assert_eq!(negotiate(&[], &[v(1, 0)]), None);
    }
}
