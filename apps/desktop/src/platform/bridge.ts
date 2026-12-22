import type {
  CoreError,
  CoreEvent,
  DeviceId,
  DeviceSummary,
  PairingChallenge,
  PairingResult,
  ReceivingInfo,
  TransferId,
} from "@xshare/types";
import type { AppSnapshot, FileInfo, Settings } from "./types";

/** Everything the UI may ask of the desktop platform. */
export interface XShareBridge {
  getSnapshot(): Promise<AppSnapshot>;
  setVisible(visible: boolean): Promise<ReceivingInfo | null>;
  refreshDiscovery(): Promise<void>;
  updateSettings(settings: Settings): Promise<AppSnapshot>;
  describeFiles(paths: string[]): Promise<FileInfo[]>;
  sendFiles(deviceId: DeviceId, paths: string[], allowUnpaired: boolean): Promise<TransferId>;
  retryTransfer(transferId: TransferId): Promise<TransferId>;
  acceptTransfer(transferId: TransferId, folder: string | null): Promise<void>;
  rejectTransfer(transferId: TransferId): Promise<void>;
  cancelTransfer(transferId: TransferId): Promise<void>;
  connectManual(address: string): Promise<DeviceSummary>;
  beginPairing(deviceId: DeviceId): Promise<PairingChallenge>;
  confirmPairing(deviceId: DeviceId, confirm: boolean): Promise<PairingResult>;
  forgetDevice(deviceId: DeviceId): Promise<void>;
  blockDevice(deviceId: DeviceId): Promise<void>;
  /** This device's QR add code (`xshare://add?…`); fails while not visible. */
  myAddCode(): Promise<string>;
  /** Adds the device in an add code; refuses a device whose key differs. Never pairs. */
  connectFromCode(code: string): Promise<DeviceSummary>;
  /** Forgets all transfer history; files are kept. */
  clearHistory(): Promise<void>;
  /** Forgets the transfer history with one device; files are kept. */
  forgetHistory(deviceId: DeviceId): Promise<void>;
  /** Opens a file of a recorded transfer (fails with "Moved or deleted"). */
  openTransferFile(transferId: TransferId, name: string): Promise<void>;
  /** Reveals a file of a recorded transfer in the file manager. */
  showTransferFile(transferId: TransferId, name: string): Promise<void>;
  /** Native file dialog; empty when cancelled. */
  pickFiles(): Promise<string[]>;
  /** Native folder dialog; `null` when cancelled. */
  pickFolder(defaultPath: string | null): Promise<string | null>;
  /** A folder to send, or null when cancelled. */
  pickFolderToSend(): Promise<string | null>;
  /** Opens the folder in Finder / Explorer / the file manager. */
  showFolder(path: string): Promise<void>;
  onCoreEvent(handler: (event: CoreEvent) => void): Promise<() => void>;
  /** The UI must re-read `getSnapshot()` (event stream lagged or core restarted). */
  onResync(handler: () => void): Promise<() => void>;
  /** Files dragged over / dropped on the window. */
  onFileDrop(handler: (drop: FileDrop) => void): Promise<() => void>;
}

export type FileDrop = { kind: "over" } | { kind: "leave" } | { kind: "drop"; paths: string[] };

/** Normalizes anything thrown by a bridge call into a `CoreError`. */
export function toCoreError(e: unknown): CoreError {
  if (typeof e === "object" && e !== null && "code" in e && "message" in e) {
    const { code, message } = e as { code: unknown; message: unknown };
    if (typeof code === "string" && typeof message === "string") {
      return { code: code as CoreError["code"], message };
    }
  }
  return { code: "INTERNAL", message: e instanceof Error ? e.message : String(e) };
}
