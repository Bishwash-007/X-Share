import type {
  CoreEvent,
  DeviceId,
  DeviceSummary,
  PairingChallenge,
  TransferId,
  TransferSnapshot,
} from "@xshare/types";
import { isTerminal } from "@xshare/types";
import type { AppSnapshot, FileInfo } from "../platform";

export type View =
  { kind: "device"; deviceId: DeviceId } | { kind: "activity" } | { kind: "settings" };

export interface Notice {
  id: number;
  tone: "info" | "success" | "error";
  text: string;
}

export interface PairingDialogState {
  challenge: PairingChallenge;
  phase: "compare" | "waiting";
}

export interface State {
  snap: AppSnapshot | null;
  loadError: string | null;
  view: View;
  pairing: PairingDialogState | null;
  notices: Notice[];
  dragging: boolean;
  /** Files chosen for sending, per device. */
  drafts: Record<DeviceId, FileInfo[]>;
  /** Folder each received transfer was accepted into (for "Show in folder"). */
  savedTo: Record<TransferId, string>;
}

export type Action =
  | { type: "snapshot"; snap: AppSnapshot }
  | { type: "loadError"; message: string }
  | { type: "event"; event: CoreEvent }
  | { type: "view"; view: View }
  | { type: "pairing"; pairing: PairingDialogState | null }
  | { type: "notice"; tone: Notice["tone"]; text: string }
  | { type: "dismiss"; id: number }
  | { type: "dragging"; dragging: boolean }
  | { type: "draft"; deviceId: DeviceId; files: FileInfo[] }
  | { type: "savedTo"; transferId: TransferId; folder: string };

export const initialState: State = {
  snap: null,
  loadError: null,
  view: { kind: "activity" },
  pairing: null,
  notices: [],
  dragging: false,
  drafts: {},
  savedTo: {},
};

let noticeId = 0;

function upsert<T extends { id: string }>(list: T[], item: T): T[] {
  const i = list.findIndex((x) => x.id === item.id);
  if (i < 0) return [...list, item];
  const next = list.slice();
  next[i] = item;
  return next;
}

function withoutType<T extends { type: string }>(e: T): Omit<T, "type"> {
  const rest: Partial<T> = { ...e };
  delete rest.type;
  return rest as Omit<T, "type">;
}

function patchTransfer(
  snap: AppSnapshot,
  id: TransferId,
  patch: (t: TransferSnapshot) => TransferSnapshot,
): AppSnapshot {
  return {
    ...snap,
    transfers: snap.transfers.map((t) => (t.id === id ? patch(t) : t)),
  };
}

/** Applies a core event to the snapshot (pure). */
export function applyEvent(snap: AppSnapshot, event: CoreEvent): AppSnapshot {
  switch (event.type) {
    case "deviceDiscovered":
    case "deviceUpdated":
      return { ...snap, devices: upsert<DeviceSummary>(snap.devices, withoutType(event)) };
    case "deviceLost":
      return {
        ...snap,
        devices: snap.devices
          .map((d) => (d.id === event.deviceId ? { ...d, endpoint: null } : d))
          .filter((d) => d.id !== event.deviceId || d.trust !== "unknown"),
      };
    case "transferCreated":
    case "incomingTransferRequested":
      return { ...snap, transfers: upsert<TransferSnapshot>(snap.transfers, withoutType(event)) };
    case "transferStateChanged":
      return patchTransfer(snap, event.transferId, (t) => ({
        ...t,
        state: event.to,
        error: event.error ?? t.error,
      }));
    case "transferProgress":
      return patchTransfer(snap, event.transferId, (t) => ({
        ...t,
        completedBytes: event.completedBytes,
        totalBytes: event.totalBytes,
        filesCompleted: event.filesCompleted,
        filesTotal: event.filesTotal,
        bytesPerSecond: event.bytesPerSecond ?? t.bytesPerSecond,
      }));
    case "receivingStarted":
      return { ...snap, receiving: withoutType(event) };
    case "receivingStopped":
      return { ...snap, receiving: null };
    case "discoveryStarted":
      return { ...snap, discovering: true };
    case "discoveryStopped":
      return { ...snap, discovering: false };
    case "pairingRequested":
      return withPending(snap, withoutType(event));
    case "pairingCompleted":
      return {
        ...snap,
        pendingPairings: snap.pendingPairings.filter((p) => p.deviceId !== event.deviceId),
      };
    case "coreWarning":
      return snap;
  }
}

/** Whether an event refers to something the snapshot doesn't know yet. */
export function needsResync(snap: AppSnapshot, event: CoreEvent): boolean {
  switch (event.type) {
    case "transferStateChanged": {
      // The sender learns who the peer is (TLS-verified) during the
      // handshake, after the transfer exists; no event carries that.
      // A transfer that ended has an end time and file locations to read.
      const known = snap.transfers.find((t) => t.id === event.transferId);
      return !known || known.peer === null || isTerminal(event.to);
    }
    case "transferProgress":
      return !snap.transfers.some((t) => t.id === event.transferId);
    case "pairingCompleted":
      return true; // trust changed
    default:
      return false;
  }
}

export function reducer(state: State, action: Action): State {
  switch (action.type) {
    case "snapshot": {
      const view =
        state.view.kind === "device" &&
        !action.snap.devices.some((d) => d.id === (state.view as { deviceId: string }).deviceId)
          ? ({ kind: "activity" } as const)
          : state.view;
      return {
        ...state,
        snap: action.snap,
        loadError: null,
        view,
        pairing: livePairing(state.pairing, action.snap),
      };
    }
    case "loadError":
      return { ...state, loadError: action.message };
    case "event":
      return state.snap ? { ...state, snap: applyEvent(state.snap, action.event) } : state;
    case "view":
      return { ...state, view: action.view };
    case "pairing":
      return {
        ...state,
        pairing: action.pairing,
        snap:
          state.snap && action.pairing?.phase === "compare"
            ? withPending(state.snap, action.pairing.challenge)
            : state.snap,
      };
    case "notice":
      noticeId += 1;
      return {
        ...state,
        notices: [
          ...state.notices.slice(-3),
          { id: noticeId, tone: action.tone, text: action.text },
        ],
      };
    case "dismiss":
      return { ...state, notices: state.notices.filter((n) => n.id !== action.id) };
    case "dragging":
      return { ...state, dragging: action.dragging };
    case "draft":
      return { ...state, drafts: { ...state.drafts, [action.deviceId]: action.files } };
    case "savedTo":
      return { ...state, savedTo: { ...state.savedTo, [action.transferId]: action.folder } };
  }
}

/**
 * Keeps the pairing dialog in step with the core: a code is shown only while
 * the core still has that exact pairing waiting for this user's answer. A
 * stale code (an attempt that already ended) is never left on screen, and a
 * pairing whose event was missed still gets its dialog.
 */
export function livePairing(
  current: PairingDialogState | null,
  snap: AppSnapshot,
): PairingDialogState | null {
  // After answering, the core no longer lists it; the confirm call closes it.
  if (current?.phase === "waiting") return current;
  const pending = snap.pendingPairings;
  if (current) {
    const same = pending.find(
      (p) => p.deviceId === current.challenge.deviceId && p.code === current.challenge.code,
    );
    if (same) return current;
  }
  const next =
    (current && pending.find((p) => p.deviceId === current.challenge.deviceId)) ?? pending[0];
  return next ? { challenge: next, phase: "compare" } : null;
}

/** One live pairing per device: a new attempt replaces the old one. */
function withPending(snap: AppSnapshot, challenge: PairingChallenge): AppSnapshot {
  return {
    ...snap,
    pendingPairings: [
      ...snap.pendingPairings.filter((p) => p.deviceId !== challenge.deviceId),
      challenge,
    ],
  };
}
