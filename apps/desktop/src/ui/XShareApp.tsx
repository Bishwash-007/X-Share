import { useCallback, useEffect, useReducer, useRef } from "react";
import { toCoreError, type XShareBridge } from "../platform";
import { ActivityView } from "./ActivityView";
import { AppContext, type AppContextValue } from "./context";
import { DevicePanel } from "./DevicePanel";
import { errorText } from "./format";
import { IncomingDialog } from "./IncomingDialog";
import { Notices } from "./Notices";
import { PairingDialog } from "./PairingDialog";
import { SettingsView } from "./SettingsView";
import { Sidebar } from "./Sidebar";
import { initialState, needsResync, reducer } from "./store";

export function XShareApp({ bridge }: { bridge: XShareBridge }) {
  const [state, dispatch] = useReducer(reducer, initialState);
  const stateRef = useRef(state);
  useEffect(() => {
    stateRef.current = state;
  }, [state]);

  const resync = useCallback(async () => {
    try {
      dispatch({ type: "snapshot", snap: await bridge.getSnapshot() });
    } catch (e) {
      dispatch({ type: "loadError", message: toCoreError(e).message });
    }
  }, [bridge]);

  const run = useCallback(async <T,>(f: () => Promise<T>): Promise<T | undefined> => {
    try {
      return await f();
    } catch (e) {
      dispatch({ type: "notice", tone: "error", text: errorText(toCoreError(e)) });
      return undefined;
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    const unlisteners: (() => void)[] = [];
    const keep = (u: () => void) => (cancelled ? u() : unlisteners.push(u));
    void bridge
      .onCoreEvent((event) => {
        const snap = stateRef.current.snap;
        dispatch({ type: "event", event });
        if (event.type === "pairingRequested") {
          dispatch({ type: "pairing", pairing: { challenge: event, phase: "compare" } });
        } else if (event.type === "pairingCompleted") {
          const open = stateRef.current.pairing;
          if (open?.challenge.deviceId === event.deviceId)
            dispatch({ type: "pairing", pairing: null });
          const name =
            snap?.devices.find((d) => d.id === event.deviceId)?.displayName ?? "the device";
          if (event.result?.type === "paired") {
            dispatch({
              type: "notice",
              tone: "success",
              text: `Paired with ${event.result.displayName}.`,
            });
          } else if (event.result?.type === "declined") {
            dispatch({
              type: "notice",
              tone: "info",
              text: event.result.byPeer
                ? `${name} didn't confirm the code. Nothing was saved.`
                : "Pairing cancelled. Nothing was saved.",
            });
          } else if (event.error) {
            dispatch({
              type: "notice",
              tone: "error",
              text: `Pairing with ${name} didn't finish: ${event.error}`,
            });
          }
        } else if (event.type === "coreWarning") {
          dispatch({ type: "notice", tone: "info", text: event.message });
        }
        if (!snap || needsResync(snap, event)) void resync();
      })
      .then(keep);
    void bridge.onResync(() => void resync()).then(keep);
    void bridge
      .onFileDrop((drop) => {
        if (drop.kind === "over") dispatch({ type: "dragging", dragging: true });
        else if (drop.kind === "leave") dispatch({ type: "dragging", dragging: false });
        else {
          dispatch({ type: "dragging", dragging: false });
          const view = stateRef.current.view;
          if (view.kind !== "device") {
            dispatch({
              type: "notice",
              tone: "info",
              text: "Choose a device on the left, then drop files on it.",
            });
            return;
          }
          void bridge.describeFiles(drop.paths).then((files) => {
            const current = stateRef.current.drafts[view.deviceId] ?? [];
            const known = new Set(current.map((f) => f.path));
            dispatch({
              type: "draft",
              deviceId: view.deviceId,
              files: [...current, ...files.filter((f) => !known.has(f.path))],
            });
          });
        }
      })
      .then(keep);
    void resync();
    return () => {
      cancelled = true;
      unlisteners.forEach((u) => u());
    };
  }, [bridge, resync]);

  if (!state.snap) {
    return (
      <main className="boot">
        {state.loadError ? (
          <>
            <h1>XShare couldn't start</h1>
            <p>{state.loadError}</p>
            <button className="button primary" onClick={() => void resync()}>
              Try again
            </button>
          </>
        ) : (
          <p className="muted">Starting…</p>
        )}
      </main>
    );
  }

  const ctx: AppContextValue = { bridge, state, snap: state.snap, dispatch, resync, run };
  const view = state.view;
  return (
    <AppContext.Provider value={ctx}>
      <div className={`shell${state.dragging ? " is-dragging" : ""}`}>
        <Sidebar />
        <main className="main">
          {view.kind === "device" ? (
            <DevicePanel key={view.deviceId} deviceId={view.deviceId} />
          ) : view.kind === "settings" ? (
            <SettingsView />
          ) : (
            <ActivityView />
          )}
        </main>
      </div>
      <IncomingDialog />
      <PairingDialog />
      <Notices />
    </AppContext.Provider>
  );
}
