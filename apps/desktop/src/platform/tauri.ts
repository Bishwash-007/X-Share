/**
 * The Tauri implementation of `XShareBridge`. This folder is the only place in
 * the desktop frontend allowed to import `@tauri-apps/*` (ESLint-enforced).
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { CoreEvent } from "@xshare/types";
import { toCoreError, type XShareBridge } from "./bridge";

const EVENT_CORE = "xshare://event";
const EVENT_RESYNC = "xshare://resync";

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (e) {
    throw toCoreError(e);
  }
}

export const tauriBridge: XShareBridge = {
  getSnapshot: () => call("get_snapshot"),
  setVisible: (visible) => call("set_visible", { visible }),
  refreshDiscovery: () => call("refresh_discovery"),
  updateSettings: (settings) => call("update_settings", { settings }),
  describeFiles: (paths) => call("describe_files", { paths }),
  sendFiles: (deviceId, paths, allowUnpaired) =>
    call("send_files", { deviceId, paths, allowUnpaired }),
  retryTransfer: (transferId) => call("retry_transfer", { transferId }),
  acceptTransfer: (transferId, folder) => call("accept_transfer", { transferId, folder }),
  rejectTransfer: (transferId) => call("reject_transfer", { transferId }),
  cancelTransfer: (transferId) => call("cancel_transfer", { transferId }),
  connectManual: (address) => call("connect_manual", { address }),
  beginPairing: (deviceId) => call("begin_pairing", { deviceId }),
  confirmPairing: (deviceId, confirm) => call("confirm_pairing", { deviceId, confirm }),
  forgetDevice: (deviceId) => call("forget_device", { deviceId }),
  blockDevice: (deviceId) => call("block_device", { deviceId }),
  myAddCode: () => call("my_add_code"),
  connectFromCode: (code) => call("connect_from_code", { code }),
  clearHistory: () => call("clear_history"),
  forgetHistory: (deviceId) => call("forget_history", { deviceId }),
  openTransferFile: (transferId, name) => call("open_transfer_file", { transferId, name }),
  showTransferFile: (transferId, name) => call("show_transfer_file", { transferId, name }),

  async pickFiles() {
    const picked = await open({ multiple: true, directory: false, title: "Choose files to send" });
    if (picked === null) return [];
    return Array.isArray(picked) ? picked : [picked];
  },
  async pickFolder(defaultPath) {
    const picked = await open({
      directory: true,
      multiple: false,
      title: "Choose where to save files",
      ...(defaultPath ? { defaultPath } : {}),
    });
    return typeof picked === "string" ? picked : null;
  },
  async pickFolderToSend() {
    const picked = await open({
      directory: true,
      multiple: false,
      title: "Choose a folder to send",
    });
    return typeof picked === "string" ? picked : null;
  },
  showFolder: (path) => revealItemInDir(path),

  onCoreEvent: (handler) => listen<CoreEvent>(EVENT_CORE, (e) => handler(e.payload)),
  onResync: (handler) => listen(EVENT_RESYNC, () => handler()),
  onFileDrop: (handler) =>
    getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter" || p.type === "over") handler({ kind: "over" });
      else if (p.type === "leave") handler({ kind: "leave" });
      else handler({ kind: "drop", paths: p.paths });
    }),
};
