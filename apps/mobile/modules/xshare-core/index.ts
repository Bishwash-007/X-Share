/**
 * The XShare core on mobile (Android for now). A thin typed wrapper over the
 * native module: results and events are the core's JSON, the same contract the
 * desktop bridge uses, typed by `@xshare/types`.
 */
import type {
  CoreError,
  CoreEvent,
  DeviceSummary,
  LocalDevice,
  PairingChallenge,
  PairingResult,
  ReceivingInfo,
  TransferSnapshot,
} from "@xshare/types";
import { requireNativeModule, type EventSubscription } from "expo";
import type { ThemeChoice } from "@xshare/design-system";

/** Everything the app shows, in one read. */
export interface MobileSnapshot {
  local: LocalDevice;
  receiving: ReceivingInfo | null;
  devices: DeviceSummary[];
  transfers: TransferSnapshot[];
  pendingPairings: PairingChallenge[];
}

export interface MobileSettings {
  displayName: string;
  /** Listening for pairing and transfers, and announced on the network. */
  visible: boolean;
  /** A ThemeChoice id from @xshare/design-system; parse before use. */
  theme: string;
  saveFolder: SaveFolderSettings;
}

/** Where received files go. */
export interface SaveFolderSettings {
  /** "Downloads/XShare", or the chosen folder's name. */
  label: string;
  /** A folder was chosen (rather than the default). */
  custom: boolean;
  /** The chosen folder can still be written; if not, files go to Downloads/XShare. */
  available: boolean;
}

/** A picked or shared file as the platform describes it (not yet trusted). */
export interface PickedFile {
  uri: string;
  name: string;
  size: number | null;
}

/** A received file, after it was moved to Downloads/XShare. */
export interface SavedFile {
  name: string;
  uri: string;
}

export interface FilesSaved {
  /** `null` for files rescued from an earlier session. */
  transferId: string | null;
  files: SavedFile[];
  error: string | null;
  /** The chosen folder could not be used, so the files went to Downloads/XShare. */
  fellBack: boolean;
}

/** Result of `showFolder`: whether the Files app opened, and the folder to name if not. */
export interface ShowFolderResult {
  opened: boolean;
  /** Readable folder path, e.g. "Download/XShare". */
  folder: string;
}

interface NativeXShareCore {
  start(): Promise<string>;
  snapshot(): Promise<string>;
  getSettings(): MobileSettings;
  setDisplayName(name: string): Promise<string>;
  setVisible(on: boolean): Promise<string>;
  setTheme(choice: string): Promise<void>;
  pickSaveFolder(): Promise<boolean>;
  resetSaveFolder(): Promise<void>;
  connectManual(address: string): Promise<string>;
  beginPairing(deviceId: string): Promise<string>;
  confirmPairing(deviceId: string, codesMatch: boolean): Promise<string>;
  forgetDevice(deviceId: string): Promise<void>;
  connectFromCode(code: string): Promise<string>;
  myAddCode(): Promise<string>;
  localAddresses(): Promise<string[]>;
  clearHistory(): Promise<void>;
  forgetHistory(deviceId: string): Promise<void>;
  fileExists(uri: string): Promise<boolean>;
  refreshDiscovery(): Promise<void>;
  shareFile(uri: string): void;
  showFolder(uri: string): ShowFolderResult;
  describeFiles(uris: string[]): Promise<PickedFile[]>;
  sendFiles(
    receiverId: string,
    uris: string[],
    allowUnpaired: boolean,
    names: string[] | null,
  ): Promise<string>;
  pickMedia(): Promise<PickedFile[]>;
  pickFolderToSend(): Promise<PickedFile[]>;
  acceptTransfer(transferId: string): Promise<void>;
  rejectTransfer(transferId: string): Promise<void>;
  cancelTransfer(transferId: string): Promise<void>;
  takeSharedFiles(): PickedFile[];
  openFile(uri: string): void;
  shutdown(): Promise<void>;
  addListener(name: "onCoreEvent", listener: (e: { json: string }) => void): EventSubscription;
  addListener(name: "onFilesSaved", listener: (e: FilesSaved) => void): EventSubscription;
  addListener(
    name: "onShareReceived",
    listener: (e: { files: PickedFile[] }) => void,
  ): EventSubscription;
}

const native = requireNativeModule<NativeXShareCore>("XShareCore");

/** A missed-events marker from the bridge: re-read the snapshot. */
export type BridgeEvent = CoreEvent | { type: "resync" };

/** Expo wraps native errors as "Call to function … rejected. → Caused by: <message>". */
function nativeMessage(message: string): string {
  const cause = message.lastIndexOf("Caused by: ");
  return cause >= 0 ? message.slice(cause + "Caused by: ".length).trim() : message;
}

/** Native errors carry the core's code (`CONNECTION_FAILED`, ...). */
export function toCoreError(e: unknown): CoreError {
  const err = e as { code?: unknown; message?: unknown };
  return {
    code: (typeof err.code === "string" ? err.code : "INTERNAL") as CoreError["code"],
    message: typeof err.message === "string" ? nativeMessage(err.message) : String(e),
  };
}

async function call<T>(f: () => Promise<string>): Promise<T> {
  try {
    return JSON.parse(await f()) as T;
  } catch (e) {
    throw toCoreError(e);
  }
}

async function run<T>(f: () => Promise<T>): Promise<T> {
  try {
    return await f();
  } catch (e) {
    throw toCoreError(e);
  }
}

export const XShareCore = {
  start: () => call<MobileSnapshot>(() => native.start()),
  snapshot: () => call<MobileSnapshot>(() => native.snapshot()),
  getSettings: (): MobileSettings => native.getSettings(),
  setDisplayName: (name: string) => call<MobileSnapshot>(() => native.setDisplayName(name)),
  setVisible: (on: boolean) => call<MobileSnapshot>(() => native.setVisible(on)),
  setTheme: (choice: ThemeChoice) => run(() => native.setTheme(choice)),
  /** Opens the folder picker. False if the user backed out. */
  pickSaveFolder: () => run(() => native.pickSaveFolder()),
  resetSaveFolder: () => run(() => native.resetSaveFolder()),
  connectManual: (address: string) => call<DeviceSummary>(() => native.connectManual(address)),
  beginPairing: (deviceId: string) => call<PairingChallenge>(() => native.beginPairing(deviceId)),
  confirmPairing: (deviceId: string, codesMatch: boolean) =>
    call<PairingResult>(() => native.confirmPairing(deviceId, codesMatch)),
  forgetDevice: (deviceId: string) => run(() => native.forgetDevice(deviceId)),
  /** Adds the device in a scanned QR code; never pairs. */
  connectFromCode: (code: string) => call<DeviceSummary>(() => native.connectFromCode(code)),
  /** This device's add code for its QR code; fails while not visible. */
  myAddCode: () => run(() => native.myAddCode()),
  localAddresses: () => run(() => native.localAddresses()),
  /** Forgets all transfer history; files are kept. */
  clearHistory: () => run(() => native.clearHistory()),
  /** Forgets the transfer history with one device; files are kept. */
  forgetHistory: (deviceId: string) => run(() => native.forgetHistory(deviceId)),
  fileExists: (uri: string) => run(() => native.fileExists(uri)),
  /** Restarts the search for nearby devices. */
  refreshDiscovery: () => run(() => native.refreshDiscovery()),
  shareFile: (uri: string) => native.shareFile(uri),
  showFolder: (uri: string): ShowFolderResult => native.showFolder(uri),
  describeFiles: (uris: string[]) => run(() => native.describeFiles(uris)),
  /** `names` (same order): what to call each file, e.g. "Trip/a.jpg" inside a folder. */
  sendFiles: (receiverId: string, uris: string[], allowUnpaired: boolean, names?: string[]) =>
    run(() => native.sendFiles(receiverId, uris, allowUnpaired, names ?? null)),
  /** Photos and videos from the gallery; empty if the user backs out. */
  pickMedia: () => run(() => native.pickMedia()),
  /** Every file in a folder, named "<folder>/<path inside>"; empty if the user backs out. */
  pickFolderToSend: () => run(() => native.pickFolderToSend()),
  acceptTransfer: (id: string) => run(() => native.acceptTransfer(id)),
  rejectTransfer: (id: string) => run(() => native.rejectTransfer(id)),
  cancelTransfer: (id: string) => run(() => native.cancelTransfer(id)),
  takeSharedFiles: (): PickedFile[] => native.takeSharedFiles(),
  openFile: (uri: string) => native.openFile(uri),
  shutdown: () => run(() => native.shutdown()),
  onEvent(handler: (event: BridgeEvent) => void): EventSubscription {
    return native.addListener("onCoreEvent", ({ json }) =>
      handler(JSON.parse(json) as BridgeEvent),
    );
  },
  onFilesSaved(handler: (saved: FilesSaved) => void): EventSubscription {
    return native.addListener("onFilesSaved", handler);
  },
  onShareReceived(handler: (files: PickedFile[]) => void): EventSubscription {
    return native.addListener("onShareReceived", ({ files }) => handler(files));
  },
};
