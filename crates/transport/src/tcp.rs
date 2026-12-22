//! Plain TCP helpers, **loopback only** (tests and local benchmarks).
//!
//! Traffic is neither encrypted nor authenticated. Real peers always use
//! [`crate::tls`]. The T-003 `InsecureAllowLan` opt-in was removed in T-004.

use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

use crate::{FrameReader, FrameWriter, TransportError, framed};

/// Which peers an unencrypted connection may involve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaintextPolicy {
    /// Only loopback addresses (127.0.0.0/8, ::1). The only option.
    #[default]
    LoopbackOnly,
}

impl PlaintextPolicy {
    /// Fails unless `addr` is permitted by this policy.
    pub fn check(self, addr: &SocketAddr) -> Result<(), TransportError> {
        match self {
            Self::LoopbackOnly if addr.ip().is_loopback() => Ok(()),
            Self::LoopbackOnly => Err(TransportError::PlaintextNotAllowed),
        }
    }
}

/// A framed TCP connection.
pub type TcpFramed = (
    FrameReader<tokio::io::ReadHalf<TcpStream>>,
    FrameWriter<tokio::io::WriteHalf<TcpStream>>,
);

/// Connects to `addr` if the policy allows it.
pub async fn connect(
    addr: SocketAddr,
    policy: PlaintextPolicy,
    connect_timeout: Duration,
) -> Result<TcpFramed, TransportError> {
    policy.check(&addr)?;
    let stream = timeout(connect_timeout, TcpStream::connect(addr))
        .await
        .map_err(|_| TransportError::Timeout(connect_timeout))??;
    Ok(framed(stream))
}

/// A listener that only hands out connections the policy allows.
#[derive(Debug)]
pub struct Listener {
    inner: TcpListener,
    policy: PlaintextPolicy,
}

impl Listener {
    /// Binds to `addr` if the policy allows it.
    pub async fn bind(addr: SocketAddr, policy: PlaintextPolicy) -> Result<Self, TransportError> {
        policy.check(&addr)?;
        Ok(Self {
            inner: TcpListener::bind(addr).await?,
            policy,
        })
    }

    /// The bound local address (useful when binding port 0).
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.inner.local_addr()?)
    }

    /// Accepts the next permitted connection; connections from disallowed
    /// addresses are closed immediately and skipped.
    pub async fn accept(&self) -> Result<(TcpFramed, SocketAddr), TransportError> {
        loop {
            let (stream, peer) = self.inner.accept().await?;
            if self.policy.check(&peer).is_ok() {
                return Ok((framed(stream), peer));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_only_by_default() {
        let policy = PlaintextPolicy::default();
        assert!(policy.check(&"127.0.0.1:1".parse().unwrap()).is_ok());
        assert!(policy.check(&"[::1]:1".parse().unwrap()).is_ok());
        assert!(policy.check(&"192.168.1.20:1".parse().unwrap()).is_err());
        assert!(policy.check(&"0.0.0.0:1".parse().unwrap()).is_err());
    }
}
