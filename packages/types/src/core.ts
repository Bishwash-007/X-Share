/**
 * TypeScript mirror of the `xshare-core` API (docs/RUST_CORE_API.md §10).
 *
 * Hand-written, and validated against the Rust types: `core-fixtures.check.ts`
 * requires every value serialized by `crates/core/tests/ts_fixtures.rs` to fit
 * these types, and that Rust test fails when its output changes. Options are
 * `T | null` because the core serializes `None` as `null`.
 */

export type DeviceId = string;
export type TransferId = string;

export type Platform = "macos" | "windows" | "linux" | "android" | "ios" | "unknown";
export type TrustState = "unknown" | "pairing" | "trusted" | "blocked";
export type TransferDirection = "send" | "receive";
export type TransferState =
  | "draft"
  | "preparing"
  | "connecting"
  | "negotiating"
  | "awaitingReceiver"
  | "accepted"
  | "transferring"
  | "verifying"
  | "requestReceived"
  | "awaitingUser"
  | "preparingStorage"
  | "receiving"
  | "finalizing"
  | "interrupted"
  | "completed"
  | "rejected"
  | "expired"
  | "cancelled"
  | "failed";

export const TERMINAL_STATES: readonly TransferState[] = [
  "completed",
  "rejected",
  "expired",
  "cancelled",
  "failed",
];

export function isTerminal(state: TransferState): boolean {
  return TERMINAL_STATES.includes(state);
}

export type IncomingPolicy = "askEveryone" | "pairedOnly";
export type RejectReason = "DECLINED" | "BUSY" | "INSUFFICIENT_SPACE" | "POLICY" | "UNSPECIFIED";
export type TransferFilter = "all" | "active" | "finished";

export type CoreErrorCode =
  | "INVALID_INPUT"
  | "PERMISSION_DENIED"
  | "DEVICE_UNAVAILABLE"
  | "PROTOCOL_MISMATCH"
  | "AUTHENTICATION_FAILED"
  | "PAIRING_REQUIRED"
  | "PAIRING_FAILED"
  | "CONNECTION_FAILED"
  | "TRANSFER_REJECTED"
  | "TRANSFER_CANCELLED"
  | "STORAGE_UNAVAILABLE"
  | "INSUFFICIENT_SPACE"
  | "INTEGRITY_FAILURE"
  | "RESOURCE_LIMIT"
  | "UNSUPPORTED_PLATFORM_FEATURE"
  | "INTERNAL";

export interface CoreError {
  code: CoreErrorCode;
  message: string;
}

export interface LocalDevice {
  id: DeviceId;
  fingerprint: string;
  displayName: string;
  platform: Platform;
}

export interface EndpointSummary {
  addresses: string[];
  source: "discovered" | "manual";
}

export interface DeviceSummary {
  id: DeviceId;
  fingerprint: string;
  displayName: string;
  platform: Platform;
  endpoint: EndpointSummary | null;
  protocolVersions: number[];
  trust: TrustState;
  lastSeenMs: number;
}

export interface ReceivingInfo {
  address: string;
  port: number;
  announced: boolean;
}

export interface PairingChallenge {
  deviceId: DeviceId;
  fingerprint: string;
  displayName: string;
  code: string;
  incoming: boolean;
}

export interface TrustedDevice {
  id: DeviceId;
  fingerprint: string;
  displayName: string;
}

export type PairingResult =
  ({ type: "paired" } & TrustedDevice) | { type: "declined"; byPeer: boolean };

export interface FileSummary {
  name: string;
  size: number;
  /**
   * Where the file is on this device, once known: a path on desktop, a content URI on Android.
   * Local only; never sent to peers.
   */
  location?: string;
}

/** Where one file of a transfer ended up (`recordFileLocations`). */
export interface FileLocation {
  name: string;
  location: string;
}

export interface TransferErrorInfo {
  /** Wire code, e.g. `REJECTED_BY_RECEIVER` (docs/PROTOCOL.md §12). */
  code: string;
  fromPeer: boolean;
  retryable: boolean;
  message: string;
}

export interface TransferSnapshot {
  id: TransferId;
  direction: TransferDirection;
  peer: DeviceSummary | null;
  state: TransferState;
  files: FileSummary[];
  totalBytes: number;
  completedBytes: number;
  filesTotal: number;
  filesCompleted: number;
  bytesPerSecond: number | null;
  error: TransferErrorInfo | null;
  /** When it ended (Unix ms); absent while active. */
  endedAtMs?: number;
}

export type SourceHandle =
  { kind: "desktopPath"; path: string } | { kind: "mobile"; token: string };

export type SourceEntry =
  { kind: "file"; source: SourceHandle } | { kind: "directory"; source: SourceHandle };

export type ReceiveDestination =
  | { kind: "desktopDirectory"; path: string }
  | { kind: "mobileDocumentTree"; opaqueToken: string }
  | { kind: "appManagedStorage" };

export type CoreEvent =
  | { type: "discoveryStarted" }
  | { type: "discoveryStopped" }
  | ({ type: "receivingStarted" } & ReceivingInfo)
  | { type: "receivingStopped" }
  | ({ type: "deviceDiscovered" } & DeviceSummary)
  | ({ type: "deviceUpdated" } & DeviceSummary)
  | { type: "deviceLost"; deviceId: DeviceId }
  | ({ type: "pairingRequested" } & PairingChallenge)
  | {
      type: "pairingCompleted";
      deviceId: DeviceId;
      result: PairingResult | null;
      error: string | null;
    }
  | ({ type: "transferCreated" } & TransferSnapshot)
  | ({ type: "incomingTransferRequested" } & TransferSnapshot)
  | {
      type: "transferStateChanged";
      transferId: TransferId;
      from: TransferState;
      to: TransferState;
      error: TransferErrorInfo | null;
    }
  | {
      type: "transferProgress";
      transferId: TransferId;
      completedBytes: number;
      totalBytes: number;
      filesCompleted: number;
      filesTotal: number;
      /** Current speed, once known (a few seconds' average). */
      bytesPerSecond?: number;
    }
  | { type: "coreWarning"; code: string; message: string };
