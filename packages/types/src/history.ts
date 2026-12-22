import { isTerminal, type DeviceSummary, type TransferSnapshot } from "./core";

/** Active transfers first, then the most recently ended. */
export function newestFirst(transfers: TransferSnapshot[]): TransferSnapshot[] {
  return transfers
    .map((t, i) => ({ t, i }))
    .sort((a, b) => {
      const ae = isTerminal(a.t.state) ? (a.t.endedAtMs ?? 0) : Infinity;
      const be = isTerminal(b.t.state) ? (b.t.endedAtMs ?? 0) : Infinity;
      return be - ae || b.i - a.i;
    })
    .map(({ t }) => t);
}

export interface PeerGroup {
  key: string;
  peer: DeviceSummary | null;
  transfers: TransferSnapshot[];
}

/** Groups transfers by device, keeping the order of `newestFirst`. */
export function groupByPeer(transfers: TransferSnapshot[]): PeerGroup[] {
  const groups = new Map<string, PeerGroup>();
  for (const t of newestFirst(transfers)) {
    const key = t.peer?.id ?? "unknown";
    const group = groups.get(key) ?? { key, peer: t.peer, transfers: [] };
    group.transfers.push(t);
    groups.set(key, group);
  }
  return [...groups.values()];
}
