//! Shared helpers for transfer integration tests (included via `mod common;`).
#![allow(dead_code, unreachable_pub, missing_docs)]

use std::future::Future;
use std::path::{Path, PathBuf};

use xshare_transfer::{
    CancellationToken, Decision, Direction, IncomingOffer, LocalPeer, Platform, Progress,
    ReceiveOutcome, SendOutcome, Tracker, TransferConfig, TransferError, TransferState,
    prepare_sources, receive, send,
};
use xshare_transport::tcp::{Listener, TcpFramed, connect};
use xshare_transport::{DEFAULT_CONNECT_TIMEOUT, PlaintextPolicy};

pub fn peer(name: &str) -> LocalPeer {
    LocalPeer {
        device_id: format!("test-{name}"),
        display_name: name.to_owned(),
        platform: Platform::Unknown,
        app_version: "0.0.0-test".into(),
    }
}

/// A connected loopback pair: (sender side, receiver side).
pub async fn tcp_pair() -> (TcpFramed, TcpFramed) {
    let listener = Listener::bind(
        "127.0.0.1:0".parse().unwrap(),
        PlaintextPolicy::LoopbackOnly,
    )
    .await
    .unwrap();
    let addr = listener.local_addr().unwrap();
    let (accepted, connected) = tokio::join!(listener.accept(), async {
        connect(addr, PlaintextPolicy::LoopbackOnly, DEFAULT_CONNECT_TIMEOUT)
            .await
            .unwrap()
    });
    (connected, accepted.unwrap().0)
}

pub fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

/// Deterministic pseudo-random content (xorshift) without extra dependencies.
pub fn pattern(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// Sorted list of every entry under `dir`, relative, `/`-separated.
pub fn tree(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            out.push(
                p.strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
            if p.is_dir() {
                walk(base, &p, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

pub struct Run {
    pub sent: Result<SendOutcome, TransferError>,
    pub received: Result<ReceiveOutcome, TransferError>,
    /// Final tracker states (sender, receiver).
    pub states: (TransferState, TransferState),
}

/// Runs a real sender and receiver against each other over loopback TCP.
pub async fn transfer<D, Fut>(
    files: &[PathBuf],
    dest: &Path,
    config: TransferConfig,
    decide: D,
    sender_cancel: CancellationToken,
    receiver_cancel: CancellationToken,
    on_progress: impl Fn(&Progress) + Send + 'static,
) -> Run
where
    D: FnOnce(IncomingOffer) -> Fut,
    Fut: Future<Output = Decision>,
{
    let ((sr, sw), (rr, rw)) = tcp_pair().await;
    let sources = prepare_sources(files).await.unwrap();
    let st = Tracker::detached_with_cancel(Direction::Send, sender_cancel);
    let rt = Tracker::detached_with_cancel(Direction::Receive, receiver_cancel);
    let mut srx = st.subscribe_progress();
    let watcher = tokio::spawn(async move {
        while srx.changed().await.is_ok() {
            let p = *srx.borrow_and_update();
            on_progress(&p);
        }
    });
    let alice = peer("alice");
    let bob = peer("bob");
    let (sent, received) = tokio::join!(
        send(sr, sw, &alice, sources, config.clone(), &st),
        receive(rr, rw, &bob, dest, config, decide, &rt),
    );
    let states = (st.state(), rt.state());
    drop(st);
    let _ = watcher.await;
    Run {
        sent,
        received,
        states,
    }
}

pub async fn accept(_: IncomingOffer) -> Decision {
    Decision::Accept
}
