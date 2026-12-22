//! Numeric-comparison pairing codes (`docs/IDENTITY_AND_PAIRING.md` §3, ADR-006).
//!
//! Both peers take the 32-byte secret exported from their TLS 1.3 session
//! (`xshare_transport::tls::PAIRING_EXPORTER_LABEL`, RFC 8446 §7.5). The
//! exporter depends on the whole handshake transcript, including both
//! certificates, so a man-in-the-middle running two separate TLS sessions
//! cannot make both sides show the same code except by chance (1 in 10^6
//! per attempt).

/// Length of the exported secret.
pub const SECRET_LEN: usize = 32;

/// The 6-digit code users compare, derived from the exported secret.
pub fn code_from_secret(secret: &[u8; SECRET_LEN]) -> String {
    let mut first = [0u8; 8];
    first.copy_from_slice(&secret[..8]);
    // Modulo bias over a 64-bit value is < 1e-13: negligible.
    format!("{:06}", u64::from_be_bytes(first) % 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_six_digits() {
        assert_eq!(code_from_secret(&[0; 32]), "000000");
        let code = code_from_secret(&[0xff; 32]);
        assert_eq!(code.len(), 6);
        assert!(code.bytes().all(|c| c.is_ascii_digit()));
    }
}
