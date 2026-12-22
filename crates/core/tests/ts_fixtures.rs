//! Keeps the TypeScript mirror of the API (`packages/types/src/core.ts`)
//! validated against these Rust types: this test serializes one value of
//! every API shape into `core-fixtures.generated.ts`, which `pnpm typecheck`
//! checks against the TS types (`core-fixtures.check.ts`).
//!
//! The file is checked in. After changing an API type, regenerate with
//! `XSHARE_UPDATE_FIXTURES=1 cargo test -p xshare-core --test ts_fixtures`.

use std::path::PathBuf;

use serde_json::{Value, json};
use xshare_core::*;

fn device(trust: TrustState) -> DeviceSummary {
    DeviceSummary {
        id: DeviceId("a".repeat(64)),
        fingerprint: "aaaa-aaaa-aaaa-aaaa".into(),
        display_name: "Bob's laptop".into(),
        platform: Platform::Windows,
        endpoint: Some(EndpointSummary {
            addresses: vec!["192.168.1.20:47800".into()],
            source: EndpointSource::Discovered,
        }),
        protocol_versions: vec![1],
        trust,
        last_seen_ms: 1_766_300_000_000,
    }
}

fn error_info() -> TransferErrorInfo {
    TransferErrorInfo {
        code: "REJECTED_BY_RECEIVER".into(),
        from_peer: true,
        retryable: false,
        message: "rejected by the user".into(),
    }
}

fn transfer(state: TransferState, error: Option<TransferErrorInfo>) -> TransferSnapshot {
    TransferSnapshot {
        id: TransferId("6f1c3c1e-8a4b-4c2d-9e7f-000000000001".into()),
        direction: TransferDirection::Send,
        peer: Some(device(TrustState::Trusted)),
        state,
        files: vec![FileSummary {
            name: "photo.jpg".into(),
            size: 700_000,
            location: None,
        }],
        total_bytes: 700_000,
        completed_bytes: 350_000,
        files_total: 1,
        files_completed: 0,
        bytes_per_second: None,
        error,
        ended_at_ms: None,
    }
}

fn challenge() -> PairingChallenge {
    PairingChallenge {
        device_id: DeviceId("b".repeat(64)),
        fingerprint: "bbbb-bbbb-bbbb-bbbb".into(),
        display_name: "Alice".into(),
        code: "694230".into(),
        incoming: true,
    }
}

fn v<T: serde::Serialize>(t: T) -> Value {
    serde_json::to_value(t).unwrap()
}

fn fixtures() -> Value {
    let trusted = TrustedDevice {
        id: DeviceId("b".repeat(64)),
        fingerprint: "bbbb-bbbb-bbbb-bbbb".into(),
        display_name: "Alice".into(),
    };
    let id = TransferId("6f1c3c1e-8a4b-4c2d-9e7f-000000000001".into());
    json!({
        "localDevice": v(LocalDevice {
            id: DeviceId("c".repeat(64)),
            fingerprint: "cccc-cccc-cccc-cccc".into(),
            display_name: "Studio Mac".into(),
            platform: Platform::MacOs,
        }),
        "devices": [
            v(device(TrustState::Unknown)),
            v(device(TrustState::Pairing)),
            v(device(TrustState::Trusted)),
            v(device(TrustState::Blocked)),
            v(DeviceSummary { endpoint: None, platform: Platform::Unknown, ..device(TrustState::Unknown) }),
        ],
        "transfers": [
            v(transfer(TransferState::AwaitingUser, None)),
            v(transfer(TransferState::Transferring, None)),
            v(transfer(TransferState::Rejected, Some(error_info()))),
            v(TransferSnapshot { direction: TransferDirection::Receive, peer: None, ..transfer(TransferState::Completed, None) }),
        ],
        "receiving": v(ReceivingInfo { address: "0.0.0.0:47800".into(), port: 47800, announced: true }),
        "pairingChallenge": v(challenge()),
        "pairingResults": [
            v(PairingResult::Paired(trusted.clone())),
            v(PairingResult::Declined { by_peer: true }),
        ],
        "error": v(CoreError::new(CoreErrorCode::PairingRequired, "receiver is not paired")),
        "events": [
            v(CoreEvent::DiscoveryStarted),
            v(CoreEvent::DiscoveryStopped),
            v(CoreEvent::ReceivingStarted(ReceivingInfo { address: "0.0.0.0:47800".into(), port: 47800, announced: false })),
            v(CoreEvent::ReceivingStopped),
            v(CoreEvent::DeviceDiscovered(device(TrustState::Unknown))),
            v(CoreEvent::DeviceUpdated(device(TrustState::Trusted))),
            v(CoreEvent::DeviceLost { device_id: DeviceId("a".repeat(64)) }),
            v(CoreEvent::PairingRequested(challenge())),
            v(CoreEvent::PairingCompleted { device_id: DeviceId("b".repeat(64)), result: Some(PairingResult::Paired(trusted)), error: None }),
            v(CoreEvent::PairingCompleted { device_id: DeviceId("b".repeat(64)), result: None, error: Some("timed out".into()) }),
            v(CoreEvent::TransferCreated(transfer(TransferState::Draft, None))),
            v(CoreEvent::IncomingTransferRequested(transfer(TransferState::AwaitingUser, None))),
            v(CoreEvent::TransferStateChanged { transfer_id: id.clone(), from: TransferState::AwaitingReceiver, to: TransferState::Rejected, error: Some(error_info()) }),
            v(CoreEvent::TransferProgress { transfer_id: id, completed_bytes: 1, total_bytes: 2, files_completed: 0, files_total: 1, bytes_per_second: Some(1_048_576) }),
            v(CoreEvent::CoreWarning { code: "NO_NETWORK".into(), message: "not connected to a network".into() }),
        ],
        "inputs": {
            "sourceEntries": [
                v(SourceEntry::File { source: SourceHandle::DesktopPath { path: "/Users/me/photo.jpg".into() } }),
                v(SourceEntry::Directory { source: SourceHandle::Mobile { token: "content://x".into() } }),
            ],
            "destinations": [
                v(ReceiveDestination::DesktopDirectory { path: "/Users/me/Downloads".into() }),
                v(ReceiveDestination::MobileDocumentTree { opaque_token: "tree".into() }),
                v(ReceiveDestination::AppManagedStorage),
            ],
            "rejectReasons": [v(RejectReason::Declined), v(RejectReason::Busy)],
            "incomingPolicies": [v(IncomingPolicy::AskEveryone), v(IncomingPolicy::PairedOnly)],
            "transferFilters": [v(TransferFilter::All), v(TransferFilter::Active), v(TransferFilter::Finished)],
        },
    })
}

#[test]
fn typescript_fixtures_are_current() {
    let body = serde_json::to_string_pretty(&fixtures()).unwrap();
    let content = format!(
        "// Generated by crates/core/tests/ts_fixtures.rs — do not edit.\n\
         // Regenerate: XSHARE_UPDATE_FIXTURES=1 cargo test -p xshare-core --test ts_fixtures\n\
         export const coreFixtures = {body} as const;\n"
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/types/src/core-fixtures.generated.ts");
    if std::env::var_os("XSHARE_UPDATE_FIXTURES").is_some() {
        std::fs::write(&path, &content).unwrap();
        return;
    }
    let current = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        current == content,
        "{} is stale: the Rust API changed. Regenerate with XSHARE_UPDATE_FIXTURES=1 cargo test -p xshare-core --test ts_fixtures, then fix packages/types/src/core.ts until `pnpm typecheck` passes.",
        path.display()
    );
}
