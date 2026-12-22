/**
 * Desktop-adapter types (apps/desktop/src-tauri/src/state.rs, settings.rs).
 * Validated against Rust output by `desktop-fixtures.check.ts`.
 */
import type {
  DeviceSummary,
  IncomingPolicy,
  LocalDevice,
  PairingChallenge,
  ReceivingInfo,
  TransferSnapshot,
} from "@xshare/types";

export interface Settings {
  displayName: string;
  receiveDir: string;
  visible: boolean;
  incomingPolicy: IncomingPolicy;
}

export interface AppSnapshot {
  profile: string;
  local: LocalDevice;
  settings: Settings;
  receiving: ReceivingInfo | null;
  discovering: boolean;
  devices: DeviceSummary[];
  transfers: TransferSnapshot[];
  pendingPairings: PairingChallenge[];
}

export interface FileInfo {
  path: string;
  name: string;
  size: number;
  isDir: boolean;
}
