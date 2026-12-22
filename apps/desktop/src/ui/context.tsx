import { createContext, useContext, type Dispatch } from "react";
import type { AppSnapshot, XShareBridge } from "../platform";
import type { Action, State } from "./store";

export interface AppContextValue {
  bridge: XShareBridge;
  state: State;
  /** The current snapshot (the app renders only once one is loaded). */
  snap: AppSnapshot;
  dispatch: Dispatch<Action>;
  /** Re-reads the authoritative snapshot. */
  resync: () => Promise<void>;
  /** Runs a bridge call, turning failures into an error notice. */
  run: <T>(f: () => Promise<T>) => Promise<T | undefined>;
}

export const AppContext = createContext<AppContextValue | null>(null);

export function useApp(): AppContextValue {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error("useApp outside AppContext");
  return ctx;
}
