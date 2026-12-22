import type { DeviceSummary, PairingChallenge, TransferSnapshot } from "@xshare/types";
import { isTerminal } from "@xshare/types";
import { activateKeepAwakeAsync, deactivateKeepAwake } from "expo-keep-awake";
import { AppState } from "react-native";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  type BridgeEvent,
  type MobileSettings,
  type MobileSnapshot,
  type PickedFile,
  type SavedFile,
  toCoreError,
  XShareCore,
} from "../modules/xshare-core";

export interface Notice {
  id: number;
  tone: "info" | "success" | "error";
  text: string;
}

export interface PairingDialog {
  challenge: PairingChallenge;
  phase: "compare" | "waiting";
}

interface XShareContextValue {
  snap: MobileSnapshot | null;
  startError: string | null;
  settings: MobileSettings;
  pairing: PairingDialog | null;
  notices: Notice[];
  /** Where each received transfer's files were saved. */
  saved: Record<string, SavedFile[]>;
  /** Files shared into XShare from another app, waiting for a destination. */
  shared: PickedFile[];
  /**
   * The last known entry of every device seen this session, so its page stays
   * open when it stops announcing (e.g. mid-pairing). Prefer `snap.devices`.
   */
  seen: Readonly<Record<string, DeviceSummary>>;
  /** Transfers that were running when the app went to the background. */
  backgrounded: Readonly<Record<string, true>>;
  notify(tone: Notice["tone"], text: string): void;
  dismiss(id: number): void;
  /** Runs an action; errors become a notice. Returns `undefined` on error. */
  attempt<T>(f: () => Promise<T>): Promise<T | undefined>;
  refresh(): Promise<void>;
  setSnap(snap: MobileSnapshot): void;
  setSettings(settings: MobileSettings): void;
  beginPairing(deviceId: string): Promise<void>;
  answerPairing(codesMatch: boolean): Promise<void>;
  clearShared(): void;
  retryStart(): void;
}

const Ctx = createContext<XShareContextValue | null>(null);

export function useXShare(): XShareContextValue {
  const v = useContext(Ctx);
  if (!v) throw new Error("useXShare outside XShareProvider");
  return v;
}

const KEEP_AWAKE_TAG = "xshare-transfer";
let noticeId = 0;

/** Keeps a pairing dialog on a code that is still live (see desktop `livePairing`). */
function livePairing(current: PairingDialog | null, snap: MobileSnapshot): PairingDialog | null {
  if (current?.phase === "waiting") return current;
  const pending = snap.pendingPairings;
  if (current) {
    const same = pending.find(
      (p) => p.deviceId === current.challenge.deviceId && p.code === current.challenge.code,
    );
    if (same) return current;
    const newer = pending.find((p) => p.deviceId === current.challenge.deviceId);
    if (newer) return { challenge: newer, phase: "compare" };
    // Outgoing challenges are not listed until the peer answers; keep ours.
    if (!current.challenge.incoming) return current;
  }
  const next = pending[0];
  return next ? { challenge: next, phase: "compare" } : null;
}

function patchProgress(
  snap: MobileSnapshot,
  e: Extract<BridgeEvent, { type: "transferProgress" }>,
): MobileSnapshot | null {
  let found = false;
  const transfers = snap.transfers.map((t): TransferSnapshot => {
    if (t.id !== e.transferId) return t;
    found = true;
    return {
      ...t,
      completedBytes: e.completedBytes,
      totalBytes: e.totalBytes,
      filesCompleted: e.filesCompleted,
      filesTotal: e.filesTotal,
      bytesPerSecond: e.bytesPerSecond ?? t.bytesPerSecond,
    };
  });
  return found ? { ...snap, transfers } : null;
}

export function XShareProvider({ children }: { children: ReactNode }) {
  const [snap, setSnapState] = useState<MobileSnapshot | null>(null);
  const [startError, setStartError] = useState<string | null>(null);
  const [settings, setSettings] = useState<MobileSettings>(() => XShareCore.getSettings());
  const [pairing, setPairing] = useState<PairingDialog | null>(null);
  const [notices, setNotices] = useState<Notice[]>([]);
  const [saved, setSaved] = useState<Record<string, SavedFile[]>>({});
  const [shared, setShared] = useState<PickedFile[]>([]);
  const [seen, setSeen] = useState<Record<string, DeviceSummary>>({});
  const [backgrounded, setBackgrounded] = useState<Record<string, true>>({});
  const [startAttempt, setStartAttempt] = useState(0);
  const refreshTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const snapRef = useRef<MobileSnapshot | null>(null);
  useEffect(() => {
    snapRef.current = snap;
  }, [snap]);

  const notify = useCallback((tone: Notice["tone"], text: string) => {
    const id = ++noticeId;
    setNotices((n) => [...n.slice(-2), { id, tone, text }]);
    setTimeout(() => setNotices((n) => n.filter((x) => x.id !== id)), 6000);
  }, []);

  const dismiss = useCallback((id: number) => setNotices((n) => n.filter((x) => x.id !== id)), []);

  const setSnap = useCallback((next: MobileSnapshot) => {
    setSnapState(next);
    if (next.devices.length > 0) {
      setSeen((m) => {
        const merged = { ...m };
        for (const d of next.devices) merged[d.id] = d;
        return merged;
      });
    }
    setPairing((p) => livePairing(p, next));
  }, []);

  const refresh = useCallback(async () => {
    try {
      setSnap(await XShareCore.snapshot());
    } catch {
      // The core is stopping or restarting; the next event or start refreshes.
    }
  }, [setSnap]);

  const scheduleRefresh = useCallback(() => {
    if (refreshTimer.current) return;
    refreshTimer.current = setTimeout(() => {
      refreshTimer.current = null;
      void refresh();
    }, 80);
  }, [refresh]);

  const attempt = useCallback(
    async <T,>(f: () => Promise<T>): Promise<T | undefined> => {
      try {
        return await f();
      } catch (e) {
        notify("error", toCoreError(e).message);
        return undefined;
      }
    },
    [notify],
  );

  // Events: progress is patched in place; anything else re-reads the snapshot.
  useEffect(() => {
    const subs = [
      XShareCore.onEvent((e) => {
        if (e.type === "transferProgress") {
          const known = snapRef.current?.transfers.some((t) => t.id === e.transferId);
          if (!known) {
            scheduleRefresh();
            return;
          }
          setSnapState((s) => (s && patchProgress(s, e)) ?? s);
          return;
        }
        if (e.type === "pairingCompleted") {
          setPairing((p) => (p?.challenge.deviceId === e.deviceId ? null : p));
          if (e.result?.type === "paired")
            notify("success", `Paired with ${e.result.displayName}.`);
          else if (e.result?.type === "declined")
            notify("info", e.result.byPeer ? "They declined pairing." : "Pairing cancelled.");
          else if (e.error) notify("error", `Pairing failed: ${e.error}`);
        }
        if (e.type === "coreWarning") notify("info", e.message);
        scheduleRefresh();
      }),
      XShareCore.onFilesSaved((s) => {
        // History now knows where the files went: re-read it.
        scheduleRefresh();
        if (s.transferId) {
          const id = s.transferId;
          setSaved((m) => ({ ...m, [id]: s.files }));
        }
        const now = XShareCore.getSettings();
        setSettings(now);
        if (s.error) notify("error", s.error);
        else if (s.fellBack)
          notify(
            "error",
            "Couldn't use your chosen folder, so this was saved to Downloads/XShare.",
          );
        else if (s.files.length > 0)
          notify(
            "success",
            `Saved ${s.files.length === 1 ? s.files[0]?.name : `${s.files.length} files`} to ${now.saveFolder.label}.`,
          );
      }),
      XShareCore.onShareReceived((files) => setShared((cur) => [...cur, ...files])),
    ];
    return () => subs.forEach((s) => s.remove());
  }, [notify, scheduleRefresh]);

  // Start the core once (and again on "Try again").
  useEffect(() => {
    let cancelled = false;
    XShareCore.start().then(
      (s) => {
        if (cancelled) return;
        setStartError(null);
        setSnap(s);
        setSettings(XShareCore.getSettings());
        const pending = XShareCore.takeSharedFiles();
        if (pending.length > 0) setShared((cur) => [...cur, ...pending]);
      },
      (e: unknown) => {
        if (!cancelled) setStartError(toCoreError(e).message);
      },
    );
    return () => {
      cancelled = true;
    };
  }, [setSnap, startAttempt]);

  // Keep the screen on while a transfer runs. Background transfer is not
  // supported (docs/PLATFORM_SUPPORT.md, "Android app status").
  // Transfers running when the app leaves the foreground are remembered, so a
  // resulting failure can name the real cause instead of "the connection".
  useEffect(() => {
    const sub = AppState.addEventListener("change", (next) => {
      if (next !== "background") return;
      const running = snapRef.current?.transfers.filter((t) => !isTerminal(t.state)) ?? [];
      if (running.length === 0) return;
      setBackgrounded((m) => {
        const marked = { ...m };
        for (const t of running) marked[t.id] = true;
        return marked;
      });
    });
    return () => sub.remove();
  }, []);

  const active = snap?.transfers.some((t) => !isTerminal(t.state) && t.state !== "awaitingUser");
  useEffect(() => {
    if (!active) return;
    void activateKeepAwakeAsync(KEEP_AWAKE_TAG);
    return () => {
      void deactivateKeepAwake(KEEP_AWAKE_TAG);
    };
  }, [active]);

  const beginPairing = useCallback(
    async (deviceId: string) => {
      const challenge = await attempt(() => XShareCore.beginPairing(deviceId));
      if (challenge) setPairing({ challenge, phase: "compare" });
    },
    [attempt],
  );

  const answerPairing = useCallback(
    async (codesMatch: boolean) => {
      const current = pairing;
      if (!current) return;
      if (!codesMatch) setPairing(null);
      else setPairing({ ...current, phase: "waiting" });
      await attempt(() => XShareCore.confirmPairing(current.challenge.deviceId, codesMatch));
      setPairing((p) => (p?.challenge.deviceId === current.challenge.deviceId ? null : p));
      void refresh();
    },
    [attempt, pairing, refresh],
  );

  const value = useMemo<XShareContextValue>(
    () => ({
      snap,
      startError,
      settings,
      pairing,
      notices,
      saved,
      shared,
      seen,
      backgrounded,
      notify,
      dismiss,
      attempt,
      refresh,
      setSnap,
      setSettings,
      beginPairing,
      answerPairing,
      clearShared: () => setShared([]),
      retryStart: () => setStartAttempt((n) => n + 1),
    }),
    [
      snap,
      startError,
      settings,
      pairing,
      notices,
      saved,
      shared,
      seen,
      backgrounded,
      notify,
      dismiss,
      attempt,
      refresh,
      setSnap,
      beginPairing,
      answerPairing,
    ],
  );

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}
